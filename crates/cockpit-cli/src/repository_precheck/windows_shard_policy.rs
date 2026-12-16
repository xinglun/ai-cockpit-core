use super::{require_before, workflow_step};
use anyhow::{Result, ensure};
use cockpit_verification::workflow_structure::{
    WINDOWS_REPOSITORY_LIBRARY_SHARDS,
    windows_native_checks::{CHECKS, WindowsRole},
};

pub(super) fn check_windows_toolchain_components(suites: &str) -> Result<()> {
    ensure!(
        suites
            .lines()
            .any(|line| line.trim() == "components: clippy, rustfmt"),
        "Windows suite must install the Clippy and Rustfmt components before local parallelism"
    );
    Ok(())
}

pub(crate) fn check_windows_repository_library_registration(suites: &str) -> Result<()> {
    const RUN: &str = "Run exact Windows suites using local runner slots";
    let run = workflow_step(suites, RUN)?;
    ensure!(
        run.contains(r#"run: '& "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-windows-suite-aggregate.exe" --run-local-suites'"#)
            && !run.contains("continue-on-error:")
            && !run.contains("        if:")
            && !suites.contains("    strategy:")
            && !suites.contains("matrix.suite")
            && !suites.contains("    continue-on-error:"),
        "Windows native suites must use a single unskippable local runner"
    );
    check_windows_toolchain_components(suites)?;
    let expected_roles = [
        WindowsRole::RepositoryLifecycle,
        WindowsRole::RepositoryRemaining,
    ];
    let mut checked = CHECKS
        .iter()
        .filter(|check| check.role != WindowsRole::Boundaries);
    for ((name, command), role) in WINDOWS_REPOSITORY_LIBRARY_SHARDS
        .into_iter()
        .zip(expected_roles)
    {
        let check = checked.next();
        ensure!(
            check.is_some_and(|check| check.name == name
                && command.strip_prefix("cargo ") == Some(check.arguments)
                && check.role == role
                && check.isolate_git
                && check.require_test_result),
            "Windows repository-library exact command or Git isolation changed: {name}"
        );
    }
    ensure!(
        checked.next().is_none(),
        "duplicate Windows repository library native role"
    );
    for role in [
        "boundaries",
        "repository-library-lifecycle",
        "repository-library-remaining",
    ] {
        let name = format!("Upload current Windows {role} receipt");
        let step = workflow_step(suites, &name)?;
        require_before(suites, RUN, &name, "upload only after exact Windows run")?;
        for marker in [
            format!("if: success() && contains(fromJSON(env.WINDOWS_SELECTED_SUITES), '{role}')"),
            format!("name: ci-revision-binding-windows-{role}-${{{{ github.run_attempt }}}}"),
            format!("target/windows-local-role-receipts/{role}/ci-revision-binding.json"),
            format!("target/windows-local-role-receipts/{role}/windows-suite-result.json"),
            "if-no-files-found: error".into(),
        ] {
            ensure!(
                step.contains(&marker),
                "Windows receipt transport differs: {role}"
            );
        }
    }
    Ok(())
}

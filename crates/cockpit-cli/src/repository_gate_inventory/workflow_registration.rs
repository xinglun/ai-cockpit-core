use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

fn requires(text: &str, markers: &[&str]) -> Result<()> {
    for marker in markers {
        ensure!(text.contains(marker), "missing source marker: {marker}");
    }
    Ok(())
}

fn read_workflow(path: &Path) -> Result<String> {
    let source = fs::read_to_string(path).context("read CI workflow source")?;
    Ok(cockpit_verification::text_normalization::normalize_text_line_endings(&source))
}

pub(super) fn check(repo: &Path) -> Result<()> {
    let workflow = read_workflow(&repo.join(".github/workflows/ci.yml"))?;
    let acceptance = repo.join("crates/cockpit-cli/examples/coordination_worktree_processes");
    let interface = fs::read_to_string(acceptance.join("current_interface_report.rs"))
        .context("read coordination interface report source")?;
    let report = fs::read_to_string(acceptance.join("acceptance.rs"))
        .context("read coordination acceptance report source")?;
    requires(
        &interface,
        &[r#""mcpToolNames""#, r#""mcpCoordinationSchema""#],
    )?;
    requires(&report, &[r#""mcpCoordinationSchemaDigest""#])?;
    requires(
        &workflow,
        &[
            "name: upload repository gate diagnostics",
            "name: repository-gate-diagnostics",
            "target/repository-gate-diagnostics/*.log",
        ],
    )?;
    cockpit_verification::workflow_structure::validate_acceptance_job_wiring(&workflow)
        .map_err(anyhow::Error::msg)?;
    ensure!(
        !workflow.contains("run_development_impact.py"),
        "the development impact workflow must use the Rust dispatcher"
    );
    let quality = crate::repository_precheck::job_block(&workflow, "quality")?;
    ensure!(
        quality.contains("fetch-depth: 0"),
        "the quality job must retain complete current-repository route history"
    );
    ensure!(
        !quality.contains("Build legacy Runtime for coordination compatibility")
            && !quality
                .contains("Build pinned predecessor Runtime for evidence-stage compatibility"),
        "the quality job must not build historical runtimes"
    );
    let windows = crate::repository_precheck::job_block(&workflow, "windows-runtime-suites")?;
    crate::repository_precheck::check_windows_repository_library_registration(windows)?;
    {
        use cockpit_verification::workflow_structure::windows_native_checks::{
            CHECKS, PROCESS_COMPOSITION_ARGUMENTS, WindowsRole,
        };
        ensure!(
            CHECKS.iter().any(|check| {
                check.arguments == PROCESS_COMPOSITION_ARGUMENTS
                    && check.role == WindowsRole::Boundaries
                    && check.require_test_result
            }),
            "Windows native process and composition coverage must be registered"
        );
    }
    let dispatcher = fs::read_to_string(repo.join("tests/ci/development-check/src/main.rs"))
        .context("read development dispatcher source")?;
    ensure!(
        dispatcher.contains(r#"coverage: "development_partial""#)
            && dispatcher.contains("complete: false"),
        "development checks must not claim complete CI"
    );

    crate::repository_precheck::check_current_fixed_runtime_comparisons_absent(&workflow)
}

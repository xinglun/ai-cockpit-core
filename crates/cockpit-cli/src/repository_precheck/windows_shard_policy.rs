use super::{require_before, workflow_step};
use anyhow::{Result, ensure};
use cockpit_verification::workflow_structure::WINDOWS_REPOSITORY_LIBRARY_SHARDS;

pub(crate) fn check_windows_repository_library_registration(suites: &str) -> Result<()> {
    const SUCCESS: &str = "Record successful Windows suite";
    const SHARD_STEPS: [(&str, &str); 2] = [
        (
            "repository_library_first",
            "WINDOWS_REPOSITORY_LIBRARY_FIRST",
        ),
        (
            "repository_library_second",
            "WINDOWS_REPOSITORY_LIBRARY_SECOND",
        ),
    ];
    for (index, ((name, command), (id, _))) in WINDOWS_REPOSITORY_LIBRARY_SHARDS
        .into_iter()
        .zip(SHARD_STEPS)
        .enumerate()
    {
        let expected = format!(
            concat!(
                "      - name: {0}\n",
                "        id: {2}\n",
                "        if: matrix.suite == 'repository-library-{3}'\n",
                "        env:\n",
                "          GIT_CONFIG_NOSYSTEM: \"1\"\n",
                "          GIT_CONFIG_GLOBAL: NUL\n",
                r#"        run: '& "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-ci-build-warning-runner.exe" check-command --require-test-result -- {1}'"#,
                "\n        timeout-minutes: 35",
            ),
            name,
            command,
            id,
            ["lifecycle", "remaining"][index]
        );
        let step = workflow_step(suites, name)?;
        ensure!(
            step.trim_end() == expected,
            "Windows repository-library test Git configuration isolation or exact shard command changed: {name}"
        );
        require_before(
            suites,
            name,
            SUCCESS,
            "both Windows repository-library shards must precede the success receipt",
        )?;
    }
    let success = workflow_step(suites, SUCCESS)?;
    for (id, env_name) in SHARD_STEPS {
        let expected = format!("          {env_name}: ${{{{ steps.{id}.outcome }}}}");
        ensure!(
            success
                .lines()
                .filter(|line| line.trim_start().starts_with(env_name))
                .eq([expected.as_str()]),
            "Windows repository-library receipt must read each native shard outcome"
        );
    }
    ensure!(
        success
            .lines()
            .filter(|line| line.trim_start().starts_with("if:"))
            .eq(["        if: success()"])
            && !success.contains("continue-on-error:"),
        "Windows suite receipt requires success of its assigned native shard"
    );
    ensure!(
        !suites
            .lines()
            .any(|line| line.starts_with("    continue-on-error:")),
        "Windows suite failures must not be ignored"
    );
    Ok(())
}

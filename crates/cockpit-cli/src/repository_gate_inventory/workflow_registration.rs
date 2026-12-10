use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

fn following<'a>(text: &'a str, marker: &str) -> Result<&'a str> {
    text.split_once(marker)
        .map(|(_, after)| after)
        .with_context(|| format!("missing source marker: {marker}"))
}

fn before<'a>(text: &'a str, marker: &str) -> &'a str {
    text.split_once(marker).map_or(text, |(before, _)| before)
}

fn requires(text: &str, markers: &[&str]) -> Result<()> {
    for marker in markers {
        ensure!(text.contains(marker), "missing source marker: {marker}");
    }
    Ok(())
}

fn read_workflow(path: &Path) -> Result<String> {
    let source = fs::read_to_string(path).context("read CI workflow source")?;
    Ok(source.replace("\r\n", "\n").replace('\r', "\n"))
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
            r#""$DEVELOPMENT_DISPATCHER" --verify-workflow-source"#,
            "  route:\n    if: github.event_name != 'workflow_dispatch' && (github.event_name != 'pull_request' || !github.event.pull_request.draft || github.event.pull_request.base.ref != 'main')",
            "if: always() && github.event_name != 'workflow_dispatch' && (github.event_name != 'pull_request' || !github.event.pull_request.draft || github.event.pull_request.base.ref != 'main') && (needs.route.result",
        ],
    )?;
    let impact = before(
        following(
            &workflow,
            "- name: Execute bounded development check (not full CI)\n",
        )?,
        "\n      - name:",
    );
    requires(
        impact,
        &[
            r#"exec "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact"#,
            r#"--base "$DEVELOPMENT_BASE""#,
            r#"--binary "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" --expected-head "$EXPECTED_SHA""#,
            "DEVELOPMENT_BASE: ${{ github.event_name == 'pull_request' && github.event.pull_request.base.sha || 'origin/main' }}",
        ],
    )?;
    ensure!(
        !workflow.contains("run_development_impact.py"),
        "the development impact workflow must use the Rust dispatcher"
    );
    let quality = before(
        following(&workflow, "  quality:\n")?,
        "\n  windows-runtime-suites:\n",
    );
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
    let windows = before(
        following(&workflow, "  windows-runtime-suites:\n")?,
        "\n  v1-behavioral-oracle:\n",
    );
    crate::repository_precheck::check_windows_repository_library_registration(windows)?;
    requires(
        windows,
        &[concat!(
            "- name: verify Windows process and composition lifecycle boundaries\n",
            "        if: matrix.suite == 'boundaries'\n",
            r#"        run: '& "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-ci-build-warning-runner.exe" check-command -- cargo test --locked -p cockpit-verification --lib --test execution --test composition"#
        )],
    )?;
    let dispatcher = fs::read_to_string(repo.join("tests/ci/development-check/src/main.rs"))
        .context("read development dispatcher source")?;
    ensure!(
        dispatcher.contains(r#"coverage: "development_partial""#)
            && dispatcher.contains("complete: false"),
        "development checks must not claim complete CI"
    );

    crate::repository_precheck::check_current_fixed_runtime_comparisons_absent(&workflow)
}

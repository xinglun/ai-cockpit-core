use super::*;

pub(super) fn check_mac_suite_configuration(ci: &str) -> Result<()> {
    cockpit_verification::workflow_structure::check_mac_suite_configuration(ci)
        .map_err(anyhow::Error::msg)
}

fn require_hosted_runner(job: &str, expected: &str, label: &str) -> Result<()> {
    let mut runners = job
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("runs-on:"));
    if runners.next() != Some(expected) || runners.next().is_some() {
        bail!("{label} must select only the declared GitHub-hosted runner");
    }
    Ok(())
}

pub(super) fn require_development_runner(job: &str) -> Result<()> {
    require_hosted_runner(
        job,
        r#"runs-on: ${{ fromJSON(github.event_name == 'pull_request' && '["ubuntu-24.04"]' || inputs.development_platform == 'macos' && '["macos-15"]' || inputs.development_platform == 'windows' && '["windows-2025"]' || '["ubuntu-24.04"]') }}"#,
        "Development check",
    )
}

pub(super) fn check_macos_workspace_policy(ci: &str) -> Result<()> {
    check_mac_suite_configuration(ci)?;
    let mac = job_block(ci, "macos-workspace")?;
    require_hosted_runner(mac, "runs-on: macos-15", "Mac workspace")?;
    let tested_checkout = section(
        mac,
        "    steps:",
        "      - name: Checkout immutable Mac workflow tools",
    )?;
    require_contains(
        tested_checkout,
        "persist-credentials: false",
        "Mac nonpersistent tested checkout credentials",
    )?;
    for (expected, label) in [
        (
            "github.event_name == 'pull_request' && needs.route.result == 'success' && (needs.platform-impact.result != 'success' || needs.platform-impact.outputs.mac_workspace != 'false')",
            "Mac workspace pull request route",
        ),
        (
            "run: '\"$CI_MAC_REVISION_BINDER\" --mac-workspace'",
            "Mac native revision binding command",
        ),
        (
            r#"run: '"$RUNNER_TEMP/ci-workflow-tools" mac-tools'"#,
            "Mac revision binder comes from the workflow checkout",
        ),
        (
            "PR_BASE_SHA: ${{ github.event.pull_request.base.sha }}",
            "Mac pull request base context binding",
        ),
        (
            "name: ci-revision-binding-macos-workspace",
            "Mac revision binding artifact name",
        ),
        (
            "      - name: Bind Mac source and tested revisions\n        id: mac_revision_binding\n",
            "Mac revision binding step identity",
        ),
        (
            "if: always() && steps.mac_revision_binding.outcome == 'success'",
            "Mac revision artifact upload condition",
        ),
    ] {
        require_contains(mac, expected, label)?;
    }
    require_before(
        mac,
        "name: Bind Mac source and tested revisions",
        "name: Upload Mac revision binding",
        "Mac revision binding must precede artifact upload",
    )?;
    let upload = workflow_step(mac, "Upload Mac revision binding")?;
    let condition = upload
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("if: "));
    if condition != Some("if: always() && steps.mac_revision_binding.outcome == 'success'") {
        bail!(
            "Mac revision artifact upload condition must require successful binding for this run"
        );
    }
    Ok(())
}

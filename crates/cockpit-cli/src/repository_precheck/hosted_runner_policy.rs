use super::*;

pub(super) fn check_mac_cleanup_executable_binding(root: &Path, native: &str) -> Result<()> {
    let parallel = read_normalized_text(&root.join("tests/ci/workflow-tools/mac_parallel.rs"))?;
    check_mac_cleanup_binding_sources(native, &parallel)
}

fn check_mac_cleanup_binding_sources(native: &str, parallel: &str) -> Result<()> {
    let cleanup = section(native, "fn mac_cleanup_for(", "fn hosted_verification()")?;
    require_contains(
        cleanup,
        r#"let workspace = mac_parallel::source_for(diagnostic)?;"#,
        "Mac owner cleanup workspace binding",
    )?;
    require_contains(
        cleanup,
        r#"let test_cli = workspace.join("target/debug/ai-cockpit");"#,
        "Mac owner cleanup executable binding",
    )?;
    let source = section(parallel, "pub(super) fn source_for(", "fn bind_args(")?;
    require_contains(
        source,
        "    path(\"GITHUB_WORKSPACE\")\n}",
        "Mac owner cleanup workspace source",
    )
}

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
    let profile = &cockpit_verification::workflow_structure::workflow_profile::PROFILE;
    let linux = &profile.platform("x86_64-unknown-linux-gnu").runner_image;
    let mac = &profile.platform("aarch64-apple-darwin").runner_image;
    let windows = &profile.platform("x86_64-pc-windows-msvc").runner_image;
    let expected = format!(
        r#"runs-on: ${{{{ fromJSON(github.event_name == 'pull_request' && '["{linux}"]' || inputs.development_platform == 'macos' && '["{mac}"]' || inputs.development_platform == 'windows' && '["{windows}"]' || '["{linux}"]') }}}}"#
    );
    require_hosted_runner(job, &expected, "Development check")
}

pub(super) fn check_macos_workspace_policy(ci: &str) -> Result<()> {
    check_mac_suite_configuration(ci)?;
    let mac = job_block(ci, "macos-workspace")?;
    let runner = &cockpit_verification::workflow_structure::workflow_profile::PROFILE
        .platform("aarch64-apple-darwin")
        .runner_image;
    require_hosted_runner(mac, &format!("runs-on: {runner}"), "Mac workspace")?;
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

#[cfg(test)]
mod mac_cleanup_binding_tests {
    use super::*;

    #[test]
    fn actual_mac_cleanup_source_preserves_workspace_and_executable_binding() {
        let native = include_str!("../../../../tests/ci/workflow-tools.rs");
        let parallel = include_str!("../../../../tests/ci/workflow-tools/mac_parallel.rs");
        assert!(check_mac_cleanup_binding_sources(native, parallel).is_ok());
        for (from, to) in [
            (
                "let workspace = mac_parallel::source_for(diagnostic)?;",
                "let workspace = PathBuf::new();",
            ),
            (
                r#"let test_cli = workspace.join("target/debug/ai-cockpit");"#,
                r#"let test_cli = PathBuf::from("target/debug/ai-cockpit");"#,
            ),
        ] {
            assert!(native.contains(from));
            assert!(
                check_mac_cleanup_binding_sources(&native.replace(from, to), parallel).is_err()
            );
        }
        let from = "    path(\"GITHUB_WORKSPACE\")\n}";
        assert_eq!(parallel.matches(from).count(), 1);
        let changed = parallel.replace(from, "    path(\"RUNNER_TEMP\")\n}");
        assert!(check_mac_cleanup_binding_sources(native, &changed).is_err());
    }
}

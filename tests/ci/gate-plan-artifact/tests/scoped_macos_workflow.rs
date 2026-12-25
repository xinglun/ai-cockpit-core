const WORKFLOW: &str = include_str!("../../../../.github/workflows/release.yml");

#[test]
fn native_candidate_workflow_delegates_each_multicommand_step_to_rust() {
    for retired in [
        "staged_intel_candidate",
        "attest_intel_candidate",
        "publish_intel_release",
        "public_intel_acceptance",
        "close_intel_release",
    ] {
        assert!(!WORKFLOW.contains(&format!("\n  {retired}:")));
    }
    assert!(WORKFLOW.contains("__repository-gate-execute --release-session --repo ."));
    assert!(WORKFLOW.contains("__repository-gate-execute --release-join --repo release-source"));
}
#[test]
fn scoped_driver_runs_only_for_the_native_runner_and_exact_git_source() {
    let tmp = tempfile::tempdir().unwrap();
    for operation in [
        "scoped-macos-build",
        "scoped-macos-stage",
        "scoped-macos-staged-acceptance",
        "intel-subjects",
        "intel-predecessor",
        "intel-publish-preflight",
        "intel-seal-staged",
        "apple-silicon-delivery",
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-ci-release-close"))
            .current_dir(tmp.path())
            .env("RUNNER_TEMP", tmp.path())
            .arg(operation)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{operation}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("unknown release evidence operation"),
            "{operation}: {output:?}"
        );
        assert!(std::fs::read_dir(tmp.path()).unwrap().next().is_none());
    }
}

use cockpit_verification::source_coverage::{CoverageScope, plan, review_report};
use std::path::Path;

#[test]
fn core_scope_deduplicates_packages_and_skips_prose() {
    assert!(plan(&["docs/guide.md".into()]).is_none());
    let plan = plan(&[
        "crates/cockpit-core/src/lib.rs".into(),
        "crates/cockpit-core/src/cleanup_policy.rs".into(),
        "crates/cockpit-git/Cargo.toml".into(),
    ])
    .expect("Core source changes select their packages");
    assert_eq!(
        plan.scope,
        CoverageScope::Packages(vec!["cockpit-core".into(), "cockpit-git".into()])
    );
    assert_eq!(plan.source_paths.len(), 2);
    assert_eq!(
        cockpit_verification::source_coverage::plan(&["rust-toolchain.toml".into()])
            .expect("compiler configuration has workspace impact")
            .scope,
        CoverageScope::Workspace
    );
}

#[test]
fn report_only_draws_conclusions_for_matching_changed_files() {
    let report = br#"{"type":"llvm.coverage.json.export","data":[{"files":[
        {"filename":"/repo/crates/cockpit-core/src/lib.rs","summary":{"lines":{"count":10,"covered":7}}},
        {"filename":"/outside/crates/cockpit-core/src/unused.rs","summary":{"lines":{"count":10,"covered":1}}}
    ]}]}"#;
    let changed = [
        "crates/cockpit-core/src/lib.rs".into(),
        "crates/cockpit-core/src/unused.rs".into(),
    ];
    let report = review_report(Path::new("/repo"), &changed, report).expect("valid LLVM report");
    assert_eq!(report.measured_files, 1);
    assert_eq!(report.gaps[0].uncovered_lines, Some(3));
    assert_eq!(report.gaps[1].uncovered_lines, None);
    assert!(review_report(Path::new("/repo"), &changed, br#"{"data":[]}"#).is_err());
}

#[test]
fn coverage_never_extends_a_test_plan_or_replays_a_reused_node() {
    use cockpit_protocol::{EvidenceAssurance, VerificationStage, VerificationTier};
    use cockpit_verification::{VerificationCoverageManifest, VerificationPlanReceipt};
    let mut receipt: cockpit_verification::VerificationReceipt = serde_json::from_value(serde_json::json!({
        "results": [], "executionRecords": [], "receiptCandidates": [],
        "nodesPlanned": 1, "nodesExecuted": 1, "nodesReused": 0, "rerunStale": 0, "rerunUnknown": 0,
        "protectedNodesExecuted": 0, "protectedNodesSkipped": 0, "planningElapsedMs": 0,
        "executionElapsedMs": 0, "processesSpawned": 1, "processSpawnFailures": 0,
        "gitCalls": 0, "filesRead": 0, "filesHashed": 0, "elapsedMs": 0, "passed": true
    })).expect("receipt fixture");
    let digest = format!("sha256:{}", "a".repeat(64));
    let mut route = VerificationPlanReceipt::new(
        VerificationStage::Task,
        VerificationTier::T0,
        VerificationTier::T0,
        EvidenceAssurance::RepositoryVerified,
        Vec::new(),
        Vec::new(),
    )
    .expect("test route");
    route.coverage_manifest = Some(VerificationCoverageManifest {
        schema_version: 1,
        source_program: "cargo".into(),
        source_args: vec!["test".into(), "--locked".into(), "--workspace".into()],
        planning_program: "cargo".into(),
        planning_args: vec![],
        planning_processes_spawned: 1,
        metadata_digest: digest.clone(),
        workspace_members: vec!["cockpit-core".into()],
        node_ids: vec!["project-command-0-package-cockpit-core".into()],
        command_digests: vec![digest.clone()],
    });
    let fresh = serde_json::from_value(serde_json::json!({
        "nodeId": "project-command-0-package-cockpit-core", "commandDigest": digest, "deadlineMs": 1000,
        "spawned": true, "passed": true, "exitCode": 0,
        "stdout": "", "stderr": "", "stdoutTruncated": false, "stderrTruncated": false, "timedOut": false, "elapsedMs": 0
    })).expect("execution record fixture");
    receipt.plan_receipt = Some(route);
    assert!(cockpit_verification::source_coverage::admitted_packages(&receipt).is_none());
    receipt.execution_records.push(fresh);
    assert_eq!(
        cockpit_verification::source_coverage::admitted_packages(&receipt)
            .expect("fresh whole-package test route"),
        ["cockpit-core"]
    );
    let plan = receipt.plan_receipt.as_mut().expect("route");
    plan.coverage_manifest
        .as_mut()
        .expect("manifest")
        .source_args
        .push("--lib".into());
    assert!(cockpit_verification::source_coverage::admitted_packages(&receipt).is_none());
    let plan = receipt.plan_receipt.as_mut().expect("route");
    plan.coverage_manifest
        .as_mut()
        .expect("manifest")
        .source_args
        .pop();
    plan.stage = VerificationStage::Release;
    assert!(cockpit_verification::source_coverage::admitted_packages(&receipt).is_none());
}

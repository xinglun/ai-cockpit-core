use super::*;
use crate::{
    RepositoryVerificationPolicy, finish_work_item_with_runtime, outcome_v2_with_runtime,
    run_repository_verification, work_item_status_snapshot_with_runtime,
};
use std::process::Command;

const ID: &str = "WI-RETRY-LATE-PROJECTION";

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("repository tempdir");
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "fixture baseline",
        ][..],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(directory.path())
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    attach(directory.path()).expect("attach");
    directory
}

fn receipt(
    root: &Path,
    runtime: &RuntimeContext,
    node: &str,
) -> (serde_json::Value, RepositorySnapshot) {
    let run = run_repository_verification(
        root,
        &RepositoryVerificationRequest {
            node_id: node.into(),
            program: "git".into(),
            args: vec!["status".into(), "--short".into()],
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: Some(ID.into()),
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("real repository verification");
    let mut receipt = serde_json::to_value(&run.receipt).expect("serialize receipt");
    receipt["runtimeVersion"] = runtime.runtime_version.clone().into();
    receipt["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    (receipt, run.final_snapshot)
}

fn retry_request(root: &Path, runtime: &RuntimeContext) -> serde_json::Value {
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{ID}.contract.json"));
    let summary = active.join(format!("{ID}.summary.json"));
    let outcome = active.join(format!("{ID}.outcome.json"));
    let events = active.join(format!("{ID}.events.jsonl"));
    let mut request = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "retry",
        "workItemId": ID,
        "predecessorWorkItemId": ID,
        "repositoryId": repository_id(root),
        "predecessorContractDigest": contract_digest(&contract).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&read_json(&summary).unwrap()).unwrap(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&read_json(&outcome).unwrap()).unwrap(),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:fixture",
        "authoritySource": "repository-local",
        "reason": "repeat the failed verification publication",
        "evidenceRefs": [],
        "policyRefs": [],
        "decidedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "resumeCondition": "local verification runs successfully",
    });
    if events.is_file() {
        request["predecessorEventsDigest"] =
            serde_json::json!(Digest::sha256_bytes(&fs::read(events).unwrap()));
    }
    request
}

fn read_optional(path: &Path) -> Option<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("read {}: {error}", path.display()),
    }
}

#[test]
fn late_outcome_refresh_failure_restores_previous_generation_and_allows_native_retry() {
    let directory = repository();
    let root = directory
        .path()
        .canonicalize()
        .expect("canonical test root");
    let runtime = RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"late verification publication fixture"),
    };
    start_work_item_with_options(
        &root,
        ID,
        "record a local command",
        "recover a verified Work Item after a publication error",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["local command succeeds".into()],
            required_evidence_classes: vec!["verification".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{ID}.contract.json"));
    preflight_work_item_with_runtime(&root, &contract, &runtime).expect("preflight");
    checkpoint_work_item(&root, ID).expect("checkpoint");
    let (initial, snapshot) = receipt(&root, &runtime, "initial");
    record_verification_with_runtime(&root, ID, &initial, &runtime, &snapshot)
        .expect("record initial verification");
    finish_work_item_with_runtime(&root, ID, &runtime).expect("finish");
    let request = retry_request(&root, &runtime);
    record_recovery_decision(&root, ID, &request, &runtime).expect("record native retry");
    let (retry, snapshot) = receipt(&root, &runtime, "retry");

    let paths = [
        root.join(format!(".ai/evidence/{ID}.verification.json")),
        active.join(format!("{ID}.summary.json")),
        active.join(format!("{ID}.outcome.json")),
        active.join(format!("{ID}.task-report.json")),
        active.join(format!("{ID}.task-report.md")),
        active.join(format!("{ID}.events.jsonl")),
    ];
    let physical = || paths.each_ref().map(|path| read_optional(path));
    let before = physical();
    let before_summary = read_json(&paths[1]).expect("granted retry Summary");
    assert_eq!(before_summary["recoveryRetryPending"], true);
    let decision = root.join(
        before_summary["recoveryRetryDecisionPath"]
            .as_str()
            .expect("recorded retry decision path"),
    );
    let decision_before = fs::read(&decision).expect("recorded retry decision");
    let previous_evidence = before[0].clone();
    let previous_summary = before[1].clone();
    let pending = root.join(format!(".ai/locks/{ID}.verification-pending"));
    assert!(!pending.exists(), "no pending verification before retry");
    let pending_for_fault = pending.clone();
    LATE_PROJECTION_FAULT.set(Some(Box::new(move |evidence, summary| {
        assert!(
            pending_for_fault.is_file(),
            "real transaction remains fenced"
        );
        assert_ne!(
            Some(fs::read(evidence).expect("physically written next evidence")),
            previous_evidence,
            "fault must execute after replacing actual evidence bytes"
        );
        assert_ne!(
            Some(fs::read(summary).expect("physically written next Summary")),
            previous_summary,
            "fault must execute after replacing actual Summary bytes"
        );
        Err(ObserverError::State {
            path: summary.into(),
            message: "synthetic_late_outcome_projection_failure".into(),
        })
    })));

    let error = record_verification_with_runtime(&root, ID, &retry, &runtime, &snapshot)
        .expect_err("injected error after real partial publication");
    assert!(
        LATE_PROJECTION_FAULT.take().is_none(),
        "fault was not reached"
    );
    assert!(matches!(error, ObserverError::State { message, .. }
        if message == "synthetic_late_outcome_projection_failure"));
    assert_eq!(
        physical(),
        before,
        "writer must restore all paths before any reader can recover them"
    );
    assert_eq!(
        fs::read(&decision).expect("retained authority"),
        decision_before
    );
    assert!(
        !pending.exists(),
        "successful rollback must clear publication fence"
    );

    let committed = record_verification_with_runtime(&root, ID, &retry, &runtime, &snapshot)
        .expect("same original receipt can be retried");
    let summary = read_json(&paths[1]).expect("committed Summary");
    assert_eq!(
        summary["recoveryRetryConsumed"]["decisionDigest"],
        serde_json::json!(cockpit_protocol::digest_json(&request).unwrap())
    );
    assert_ne!(summary["recoveryRetryPending"], true);
    assert_eq!(read_json(&paths[0]).unwrap(), committed);
    assert_eq!(
        work_item_status_snapshot_with_runtime(&root, ID, &runtime)
            .unwrap()
            .verification,
        "verified"
    );
    let _ = outcome_v2_with_runtime(&root, ID, &runtime).expect("verified Outcome is readable");
    assert!(!pending.exists(), "retry committed without leaving a fence");
    assert_eq!(
        fs::read(&decision).expect("unchanged retry authority"),
        decision_before
    );
}

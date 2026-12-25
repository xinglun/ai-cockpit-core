use cockpit_repository as repository;
#[path = "support/unbound_verification_fixture.rs"]
mod unbound_verification_fixture;
use crate::unbound_verification_fixture::run_unbound_verification;

use cockpit_core::{DecisionState, Digest};
use cockpit_protocol::{ResourceFinalizationContext, RuntimeContext};
use cockpit_repository::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest, WorkItemStartOptions,
    archive_work_item, attach, checkpoint_work_item, finish_work_item, plan_resource_finalization,
    preflight_work_item, preflight_work_item_with_runtime, record_recovery_decision,
    record_verification, record_verification_with_runtime, revalidate_contract_amendment,
    start_work_item_with_options, work_item_status_snapshot_with_runtime,
};
use std::{fs, process::Command};

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "fixture baseline",
            ])
            .current_dir(directory.path())
            .status()
            .expect("git baseline commit")
            .success()
    );
    attach(directory.path()).expect("attach");
    directory
}

fn commit_fixture_source(path: &std::path::Path, source: &str, message: &str) {
    assert!(
        Command::new("git")
            .args(["add", "--", source])
            .current_dir(path)
            .status()
            .expect("git add fixture source")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "-m",
                message,
            ])
            .current_dir(path)
            .status()
            .expect("git commit fixture source")
            .success()
    );
}

fn record_fixture_retry(directory: &tempfile::TempDir, work_item_id: &str) {
    let active = directory.path().join(".ai/work-items/active");
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.contract.json"))).expect("Contract"),
    )
    .expect("Contract JSON");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.summary.json"))).expect("Summary"),
    )
    .expect("Summary JSON");
    let outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(active.join(format!("{work_item_id}.outcome.json"))).expect("Outcome"),
    )
    .expect("Outcome JSON");
    let events = fs::read(active.join(format!("{work_item_id}.events.jsonl"))).expect("Events");
    let runtime = RuntimeContext {
        runtime_version: "0.2.8".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime"),
    };
    let retry = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "retry",
        "workItemId": work_item_id,
        "repositoryId": contract["repositoryId"],
        "predecessorWorkItemId": work_item_id,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).expect("Summary digest"),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).expect("Outcome digest"),
        "predecessorEventsDigest": Digest::sha256_bytes(&events),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:test-fixture",
        "authoritySource": "WI-1111 lifecycle fixture",
        "reason": "source changed after a completed finish",
        "evidenceRefs": [],
        "policyRefs": [],
        "decidedAt": "2026-10-25T12:00:00Z",
        "resumeCondition": "current preflight, replacement verification, and explicit finish"
    });
    record_recovery_decision(directory.path(), work_item_id, &retry, &runtime)
        .expect("bind retry to exact finish predecessor");
}

fn start(path: &std::path::Path, id: &str, required: &[&str]) {
    start_work_item_with_options(
        path,
        id,
        "lifecycle ordering",
        "preserve serial governance",
        &[".ai/**".into(), "src/**".into(), "source.rs".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            out_of_scope: vec!["target/**".into()],
            acceptance_criteria: vec!["lifecycle remains bounded".into()],
            required_evidence_classes: required.iter().map(|value| (*value).into()).collect(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
}

fn contract(path: &std::path::Path, id: &str) -> std::path::PathBuf {
    path.join(".ai/work-items/active")
        .join(format!("{id}.contract.json"))
}

fn runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "0.2.91-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"runtime-bound-lifecycle"),
    }
}

#[test]
fn skipped_preflight_and_checkpoint_fail_closed() {
    let directory = repository();
    start(directory.path(), "WI-ORDER-SKIP", &[]);

    let verify = record_verification(
        directory.path(),
        "WI-ORDER-SKIP",
        &serde_json::json!({"passed": true}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect_err("verification before checkpoint must fail closed");
    assert!(verify.to_string().contains("checkpoint"));
    let finish = finish_work_item(directory.path(), "WI-ORDER-SKIP")
        .expect_err("finish without preflight/checkpoint must fail closed");
    assert!(finish.to_string().contains("state") || finish.to_string().contains("checkpoint"));
    assert!(
        directory
            .path()
            .join(".ai/work-items/active/WI-ORDER-SKIP.summary.json")
            .is_file()
    );
}

#[test]
fn checkpoint_requires_preflight_and_duplicate_checkpoint_is_rejected() {
    let directory = repository();
    start(directory.path(), "WI-ORDER-DUPLICATE", &[]);
    let summary = directory
        .path()
        .join(".ai/work-items/active/WI-ORDER-DUPLICATE.summary.json");

    let before_preflight = checkpoint_work_item(directory.path(), "WI-ORDER-DUPLICATE")
        .expect_err("checkpoint without preflight must fail closed");
    assert!(before_preflight.to_string().contains("preflight"));

    let decision = preflight_work_item(
        directory.path(),
        &contract(directory.path(), "WI-ORDER-DUPLICATE"),
    )
    .expect("preflight");
    assert_eq!(decision.state, DecisionState::Green);
    checkpoint_work_item(directory.path(), "WI-ORDER-DUPLICATE").expect("checkpoint");
    let duplicate = checkpoint_work_item(directory.path(), "WI-ORDER-DUPLICATE")
        .expect_err("duplicate checkpoint must fail closed");
    assert!(duplicate.to_string().contains("duplicate"));
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(summary).expect("summary")).expect("summary JSON");
    assert_eq!(stored["checkpointCount"], 1);
    assert_eq!(stored["state"], "checkpointed");
}

#[test]
fn before_edit_checkpoint_rejects_existing_verification_results() {
    let directory = repository();
    let id = "WI-ORDER-BEFORE-VERIFY";
    start(directory.path(), id, &[]);
    let contract_path = contract(directory.path(), id);
    let mut contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract_value["checkpointPolicy"] = serde_json::json!({
        "schemaVersion": 1,
        "profile": "strict",
        "requiredBeforeFinish": true,
        "requiredStages": ["before_edit", "before_finish"],
        "requiredChecks": []
    });
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract_value).expect("contract bytes"),
    )
    .expect("contract amendment");
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    let summary_path = directory
        .path()
        .join(".ai/work-items/active")
        .join(format!("{id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary")).expect("summary JSON");
    summary["verification"] = serde_json::json!([
        {"check": "quality", "result": "passed"}
    ]);
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("summary bytes"),
    )
    .expect("summary amendment");
    let error = checkpoint_work_item(directory.path(), id)
        .expect_err("before_edit checkpoint after verification must fail closed");
    assert!(
        error
            .to_string()
            .contains("before_edit checkpoint must be recorded before required verification"),
        "{error}"
    );
}

#[test]
fn verification_promotes_initial_yellow_preflight_and_allows_recovery() {
    let directory = repository();
    start(directory.path(), "WI-ORDER-RECOVER", &["verification"]);
    plan_resource_finalization(
        directory.path(),
        "WI-ORDER-RECOVER",
        &ResourceFinalizationContext {
            branch: "feature/WI-ORDER-RECOVER".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/WI-ORDER-RECOVER".into(),
        },
    )
    .expect("finalization plan");
    let decision = preflight_work_item(
        directory.path(),
        &contract(directory.path(), "WI-ORDER-RECOVER"),
    )
    .expect("preflight");
    assert_eq!(decision.state, DecisionState::Yellow);
    checkpoint_work_item(directory.path(), "WI-ORDER-RECOVER").expect("checkpoint");

    let missing = finish_work_item(directory.path(), "WI-ORDER-RECOVER")
        .expect_err("finish before verification must preserve recovery state");
    assert!(
        missing.to_string().contains("preflight") || missing.to_string().contains("verification")
    );

    fs::create_dir_all(directory.path().join("src")).expect("source directory");
    fs::write(directory.path().join("src/main.rs"), "fn main() {}\n").expect("source change");
    record_verification(
        directory.path(),
        "WI-ORDER-RECOVER",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-ORDER-RECOVER.summary.json"),
        )
        .expect("summary"),
    )
    .expect("summary JSON");
    assert_eq!(summary["preflightState"], "green");
    assert!(
        summary["changedPaths"]
            .as_array()
            .is_some_and(|paths| paths.iter().any(|path| path == "src/main.rs")),
        "verification input paths must be retained in the canonical Summary: {summary}"
    );
    let outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-ORDER-RECOVER.outcome.json"),
        )
        .expect("reconciled outcome"),
    )
    .expect("reconciled outcome JSON");
    assert_eq!(
        outcome["state"], "checkpointed",
        "fresh verification must replace the stale blocked projection"
    );
    assert_eq!(outcome["verification"]["status"], "verified");
    assert_eq!(outcome["decisionState"], "green");
    commit_fixture_source(directory.path(), "src/main.rs", "verified recovery source");
    let contract_path = contract(directory.path(), "WI-ORDER-RECOVER");
    preflight_work_item(directory.path(), &contract_path)
        .expect("refresh preflight for committed source");
    let report_path = directory
        .path()
        .join(".ai/work-items/active/WI-ORDER-RECOVER.task-report.md");
    let report = fs::read(&report_path).expect("prior recovery report");
    let evidence_path = directory
        .path()
        .join(".ai/evidence/WI-ORDER-RECOVER.verification.json");
    let prior_evidence = fs::read(&evidence_path).expect("prior evidence");
    fs::remove_file(&report_path).expect("remove only the synthetic markdown member");
    let missing = record_verification(
        directory.path(),
        "WI-ORDER-RECOVER",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect_err("one missing report cannot turn a publication into a fresh projection");
    assert!(
        missing
            .to_string()
            .contains("verification_recovery_projection_preserved"),
        "{missing}"
    );
    assert!(!report_path.exists());
    assert_eq!(fs::read(&evidence_path).unwrap(), prior_evidence);
    fs::write(&report_path, &report).unwrap();
    let changed_report = b"operator-preserved report
";
    fs::write(&report_path, changed_report).unwrap();
    let rejected = record_verification(
        directory.path(),
        "WI-ORDER-RECOVER",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect_err("a changed report is not replaceable");
    assert!(
        rejected
            .to_string()
            .contains("verification_recovery_projection_preserved"),
        "{rejected}"
    );
    assert_eq!(fs::read(&report_path).unwrap(), changed_report);
    assert_eq!(fs::read(evidence_path).unwrap(), prior_evidence);
    fs::write(report_path, report).unwrap();
    record_verification(
        directory.path(),
        "WI-ORDER-RECOVER",
        &serde_json::json!({"passed": true, "nodesPlanned": 1}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("record current verification");
    let refreshed_summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-ORDER-RECOVER.summary.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let refreshed_outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-ORDER-RECOVER.outcome.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let refreshed_evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/evidence/WI-ORDER-RECOVER.verification.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let current_evidence_digest = cockpit_protocol::digest_json(&refreshed_evidence)
        .unwrap()
        .to_string();
    assert_eq!(
        refreshed_summary["verificationRecoveryReconciled"], current_evidence_digest,
        "reverification must rebind the reconciliation marker"
    );
    assert_eq!(
        refreshed_outcome["evidenceDigest"], current_evidence_digest,
        "reverification must refresh the exact replaceable projection"
    );
    for (name, claim) in [
        ("task-report.json", "taskReportDigest"),
        ("task-report.md", "taskReportMarkdownDigest"),
    ] {
        let path = directory
            .path()
            .join(format!(".ai/work-items/active/WI-ORDER-RECOVER.{name}"));
        assert_eq!(
            refreshed_outcome[claim],
            Digest::sha256_bytes(&fs::read(path).unwrap()).to_string()
        );
    }
    finish_work_item(directory.path(), "WI-ORDER-RECOVER").expect("finish after recovery");
    let finished_summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-ORDER-RECOVER.summary.json"),
        )
        .expect("finished summary"),
    )
    .expect("finished summary JSON");
    assert!(
        finished_summary
            .get("verificationRecoveryReconciled")
            .is_none(),
        "finish must consume the recovery projection marker"
    );
}

#[test]
fn future_lifecycle_evidence_is_deferred_until_terminal_completion_boundary() {
    let directory = repository();
    let id = "WI-ORDER-FUTURE-EVIDENCE";
    start_work_item_with_options(
        directory.path(),
        id,
        "lifecycle ordering",
        "preserve serial governance",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["delegated:github".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract_path = contract(directory.path(), id);
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");

    let preflight = preflight_work_item(directory.path(), &contract_path).expect("preflight");
    assert_eq!(preflight.state, DecisionState::Green);
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(format!(".ai/work-items/active/{id}.summary.json")),
        )
        .expect("summary"),
    )
    .expect("summary JSON");
    assert_eq!(summary["preflightState"], "green");
    finish_work_item(directory.path(), id).expect("finish must not require future evidence");

    archive_work_item(directory.path(), id)
        .expect("archive must defer evidence produced by reviewed provider actions");
}

#[test]
fn future_lifecycle_stage_labels_are_rejected_at_entry_boundary() {
    let directory = repository();
    let id = "WI-ORDER-FUTURE-LABEL";
    let error = start_work_item_with_options(
        directory.path(),
        id,
        "lifecycle ordering",
        "reject future-stage labels before verification",
        &[".ai/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            required_evidence_classes: vec!["public-install".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect_err("future lifecycle labels must fail before verification");
    let message = error.to_string();
    assert!(
        message.contains("unsupported required evidence class"),
        "{message}"
    );
    assert!(message.contains("public-install"), "{message}");
    assert!(
        !directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.json"))
            .exists()
    );
}

#[test]
fn runtime_bound_verification_keeps_governance_bound_to_current_runtime() {
    let directory = repository();
    let id = "WI-ORDER-RUNTIME-BOUND";
    start(directory.path(), id, &["verification"]);
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    let current_runtime = runtime();
    let contract_path = contract(directory.path(), id);
    preflight_work_item_with_runtime(directory.path(), &contract_path, &current_runtime)
        .expect("runtime-bound preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");

    let run = run_unbound_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "runtime-bound-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec![".ai/**".into(), "src/**".into(), "source.rs".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: current_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("verification run");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&run.receipt).expect("verification receipt JSON"),
        &current_runtime,
        &run.final_snapshot,
    )
    .expect("runtime-bound verification");

    let summary_path = directory
        .path()
        .join(".ai/work-items/active")
        .join(format!("{id}.summary.json"));
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary")).expect("summary JSON");
    assert_eq!(summary["preflightState"], "green");
    assert_eq!(
        work_item_status_snapshot_with_runtime(directory.path(), id, &current_runtime)
            .expect("post-verification status")
            .verification,
        "verified",
        "the current Runtime-bound receipt remains valid without a redundant preflight"
    );
    finish_work_item(directory.path(), id).expect("finish after runtime-bound verification");
}

#[test]
fn finalize_plan_after_finish_ready_is_rejected_before_it_can_invalidate_evidence() {
    let directory = repository();
    let id = "WI-ORDER-FINALIZE-TOO-LATE";
    start(directory.path(), id, &["verification"]);
    let contract_path = contract(directory.path(), id);
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    let summary_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary")).expect("summary JSON");
    summary["state"] = serde_json::json!("finish_ready");
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("summary bytes"),
    )
    .expect("finish-ready fixture");

    let error = plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect_err("finalize-plan after finish_ready must fail closed");
    assert!(error.to_string().contains("before verification"), "{error}");
}

#[test]
fn source_change_requires_bound_retry_fresh_preflight_and_explicit_finish() {
    let directory = repository();
    let id = "WI-ORDER-REVERIFY";
    start(directory.path(), id, &[]);
    let contract_path = contract(directory.path(), id);
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("initial verification");
    finish_work_item(directory.path(), id).expect("finish");

    let active = directory.path().join(".ai/work-items/active");
    let summary_path = active.join(format!("{id}.summary.json"));
    let outcome_path = active.join(format!("{id}.outcome.json"));
    let report_path = active.join(format!("{id}.task-report.json"));
    let original_summary = fs::read(&summary_path).expect("finished Summary bytes");
    let original_outcome = fs::read(&outcome_path).expect("finished Outcome bytes");
    let original_report = fs::read(&report_path).expect("finished report bytes");

    fs::write(directory.path().join("source.rs"), "pub fn changed() {}\n").expect("source");
    commit_fixture_source(directory.path(), "source.rs", "source changed after finish");
    let refused = record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect_err("implicit source-change refresh must require the native retry flow");
    assert!(refused.to_string().contains("native retry"), "{refused}");
    assert_eq!(
        fs::read(&summary_path).expect("unchanged Summary"),
        original_summary
    );
    assert_eq!(
        fs::read(&outcome_path).expect("unchanged Outcome"),
        original_outcome
    );
    assert_eq!(
        fs::read(&report_path).expect("unchanged report"),
        original_report
    );

    record_fixture_retry(&directory, id);
    let retried_summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("retry Summary"))
            .expect("retry Summary JSON");
    assert_eq!(retried_summary["state"], "checkpointed");
    assert_eq!(retried_summary["recoveryRetryPending"], true);

    preflight_work_item(directory.path(), &contract_path).expect("fresh source preflight");
    let evidence = record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.8",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification after authorized retry and fresh preflight");
    let evidence_digest = cockpit_protocol::digest_json(&evidence).expect("evidence digest");
    finish_work_item(directory.path(), id).expect("explicit finish after fresh verification");

    let outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("finished outcome"))
            .expect("finished outcome JSON");
    assert_eq!(outcome["evidenceDigest"], evidence_digest.to_string());
    assert_eq!(
        outcome["taskOutcomeReport"]["bindings"]["repositorySnapshotDigest"],
        evidence["repositorySnapshotDigest"]
    );
    let finished_summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("finished Summary"))
            .expect("finished Summary JSON");
    assert_eq!(finished_summary["state"], "finish_ready");
    assert_ne!(
        fs::read(&report_path).expect("new report"),
        original_report,
        "explicit finish writes the replacement projection and retains the predecessor separately"
    );
}

#[test]
fn contract_amendment_after_finish_ready_reopens_checkpointed_recovery() {
    let directory = repository();
    let id = "WI-ORDER-AMEND-FINISH-READY";
    start(directory.path(), id, &[]);
    let contract_path = contract(directory.path(), id);
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.33",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), id).expect("finish");

    let mut contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract_value["title"] = serde_json::json!("amended after finish-ready");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract_value).expect("serialize contract"),
    )
    .expect("contract amendment");
    revalidate_contract_amendment(
        directory.path(),
        id,
        "record a post-finish amendment and reopen the verification cycle",
    )
    .expect("amendment revalidation");

    let summary_path = directory
        .path()
        .join(".ai/work-items/active")
        .join(format!("{id}.summary.json"));
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("summary")).expect("summary JSON");
    assert_eq!(summary["state"], "checkpointed");
    assert_eq!(summary["preflightState"], "not_run");
    assert!(summary["recoveryRetryPending"].is_null());
}

#[test]
fn before_edit_checkpoint_survives_authorized_edit_and_fresh_preflight() {
    let directory = repository();
    let id = "WI-ORDER-SNAPSHOT-HISTORY";
    start(directory.path(), id, &[]);
    let contract_path = contract(directory.path(), id);
    let mut contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract_value["checkpointPolicy"] = serde_json::json!({
        "schemaVersion": 1,
        "profile": "standard",
        "requiredBeforeFinish": true,
        "requiredStages": ["before_edit", "before_finish"],
        "requiredChecks": []
    });
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract_value).expect("serialize contract"),
    )
    .expect("contract amendment");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    preflight_work_item(directory.path(), &contract_path).expect("initial preflight");
    checkpoint_work_item(directory.path(), id).expect("before_edit checkpoint");

    fs::write(directory.path().join("source.rs"), "pub fn changed() {}\n").expect("source edit");
    commit_fixture_source(directory.path(), "source.rs", "authorized source edit");
    preflight_work_item(directory.path(), &contract_path).expect("fresh preflight");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.33",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");
    finish_work_item(directory.path(), id).expect("finish after fresh snapshot binding");
}

#[test]
fn legacy_command_only_amendment_after_verification_detects_formal_receipt() {
    let directory = repository();
    let id = "WI-ORDER-LEGACY-AMENDMENT";
    start(directory.path(), id, &[]);
    let contract_path = contract(directory.path(), id);
    let mut contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract_value["checkpointPolicy"] = serde_json::json!({
        "schemaVersion": 1,
        "profile": "standard",
        "requiredBeforeFinish": true,
        "requiredStages": ["before_edit", "before_finish"],
        "requiredChecks": []
    });
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract_value).expect("serialize contract"),
    )
    .expect("contract amendment");
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.33",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("verification");

    contract_value["title"] = serde_json::json!("amended after verification");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract_value).expect("serialize amended contract"),
    )
    .expect("amended contract");
    let amendment = revalidate_contract_amendment(
        directory.path(),
        id,
        "record the post-verification legacy amendment",
    )
    .expect("legacy amendment with no required gates");
    assert_eq!(amendment["verificationStarted"], serde_json::json!(true));
    assert_eq!(
        amendment["invalidatedRequiredChecks"],
        serde_json::json!([])
    );
}

#[test]
fn contract_amendment_allows_stale_predecessor_verification_to_be_replaced() {
    let directory = repository();
    let id = "WI-ORDER-AMEND-REVERIFY";
    start(directory.path(), id, &[]);
    let contract_path = contract(directory.path(), id);
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: format!("feature/{id}"),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: format!("https://github.com/example/ai-cockpit/pull/{id}"),
        },
    )
    .expect("finalization plan");
    preflight_work_item(directory.path(), &contract_path).expect("preflight");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.74",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("initial verification");

    let mut amended: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract")).expect("JSON");
    amended["title"] = serde_json::json!("amended after verification");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&amended).expect("serialize contract"),
    )
    .expect("amended contract");
    revalidate_contract_amendment(
        directory.path(),
        id,
        "replace the predecessor verification after an authorized Contract amendment",
    )
    .expect("amendment revalidation");

    let decision = preflight_work_item(directory.path(), &contract_path)
        .expect("stale predecessor must not block a fresh preflight");
    assert_ne!(decision.state, DecisionState::Red);
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.74",
        &Digest::sha256_bytes(b"runtime"),
    )
    .expect("replacement verification");
}

use cockpit_protocol::ResourceFinalizationContext;
use cockpit_repository::{
    WorkItemStartOptions, attach, checkpoint_work_item, finish_work_item,
    plan_resource_finalization, preflight_work_item, record_verification,
    record_work_item_governance_controls, render_human_outcome, start_work_item_with_options,
};
use std::{fs, process::Command};

fn commit_empty_baseline(path: &std::path::Path) {
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit test fixture",
                "-c",
                "user.email=ai-cockpit-test@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "test fixture baseline",
            ])
            .current_dir(path)
            .status()
            .expect("git baseline commit")
            .success()
    );
}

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
    commit_empty_baseline(directory.path());
    attach(directory.path()).expect("attach");
    start_work_item_with_options(
        directory.path(),
        "WI-RECOVERY",
        "exercise recovery",
        "persist a blocked lifecycle outcome",
        &["crates/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["blocked outcome is recoverable".into()],
            required_evidence_classes: vec!["verification".into()],
            ..Default::default()
        },
    )
    .expect("start");
    plan_resource_finalization(
        directory.path(),
        "WI-RECOVERY",
        &ResourceFinalizationContext {
            branch: "feature/WI-RECOVERY".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/WI-RECOVERY".into(),
        },
    )
    .expect("finalization plan");
    let contract = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY.contract.json");
    record_work_item_governance_controls(
        directory.path(),
        "WI-RECOVERY",
        &serde_json::json!({
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["crates/cockpit-repository/tests/recovery_events.rs"]
            }
        }),
    )
    .expect("intent alignment");
    preflight_work_item(directory.path(), &contract).expect("preflight");
    checkpoint_work_item(directory.path(), "WI-RECOVERY").expect("checkpoint");
    directory
}

#[test]
fn failed_finish_persists_blocked_outcome_and_recovery_event_without_terminal_state() {
    let directory = repository();
    let error = finish_work_item(directory.path(), "WI-RECOVERY")
        .expect_err("missing verification must fail closed");
    assert!(error.to_string().contains("verification"));

    let outcome_path = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY.outcome.json");
    let outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).unwrap()).unwrap();
    assert_eq!(outcome["state"], "blocked");
    assert_eq!(outcome["decisionState"], "red");
    assert_eq!(outcome["failedGate"], "finish.verification");
    assert!(
        outcome["recoveryCondition"]
            .as_str()
            .unwrap()
            .contains("verification")
    );
    assert_eq!(
        outcome["taskOutcomeReport"]["failedGate"],
        "finish.verification"
    );

    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-RECOVERY.summary.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(summary["state"], "checkpointed");
    let events = fs::read_to_string(
        directory
            .path()
            .join(".ai/work-items/active/WI-RECOVERY.events.jsonl"),
    )
    .unwrap();
    let event: serde_json::Value = serde_json::from_str(events.lines().next().unwrap()).unwrap();
    assert_eq!(event["eventType"], "blocked");
    assert_eq!(event["workItemId"], "WI-RECOVERY");
}

#[test]
fn valid_finish_appends_completion_after_blocked_event_without_rewriting_history() {
    let directory = repository();
    finish_work_item(directory.path(), "WI-RECOVERY").expect_err("first finish must block");
    let events_path = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY.events.jsonl");
    let blocked_history = fs::read_to_string(&events_path).unwrap();

    record_verification(
        directory.path(),
        "WI-RECOVERY",
        &serde_json::json!({"passed": true, "workItemId": "WI-RECOVERY"}),
        "test-runtime",
        &cockpit_core::Digest::sha256_bytes(b"test-runtime"),
    )
    .expect("record verification");
    finish_work_item(directory.path(), "WI-RECOVERY").expect("finish after recovery");

    let events = fs::read_to_string(&events_path).unwrap();
    assert!(events.starts_with(&blocked_history));
    assert!(events.lines().any(|line| {
        serde_json::from_str::<serde_json::Value>(line)
            .ok()
            .and_then(|event| event["eventType"].as_str().map(str::to_owned))
            .as_deref()
            == Some("completed")
    }));
}

#[test]
fn malformed_recovery_event_is_rejected_before_archive_success() {
    let directory = repository();
    finish_work_item(directory.path(), "WI-RECOVERY").expect_err("first finish must block");
    let events_path = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY.events.jsonl");
    fs::write(
        &events_path,
        fs::read_to_string(&events_path)
            .unwrap()
            .replace(
                "\"eventType\":\"blocked\"",
                "\"eventType\":\"made_up_success\"",
            )
            .as_bytes(),
    )
    .unwrap();
    assert!(
        cockpit_repository::validate_work_item_governance_controls(directory.path(), "WI-RECOVERY")
            .is_ok()
    );
    assert!(cockpit_repository::archive_work_item(directory.path(), "WI-RECOVERY").is_err());
}

#[test]
fn canonical_handoff_does_not_claim_an_unbound_native_finish_diagnostic_is_current() {
    let directory = repository();
    let root = directory.path();
    finish_work_item(root, "WI-RECOVERY").expect_err("first finish must block");
    let stored_outcome = root.join(".ai/work-items/active/WI-RECOVERY.outcome.json");
    let diagnostic_before = fs::read(&stored_outcome).unwrap();
    let outcome = cockpit_repository::outcome_render_input(root, "WI-RECOVERY").expect("outcome");
    assert_eq!(
        outcome.outcome.state,
        cockpit_protocol::OutcomeState::NotReady
    );
    assert_eq!(
        outcome.outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    assert_ne!(
        outcome.outcome.failed_gate.as_deref(),
        Some("finish.verification")
    );
    assert!(
        outcome
            .outcome
            .unknowns
            .iter()
            .any(|reason| reason == "prior_finish_diagnostic_unconfirmed")
    );
    for (language, observation) in [
        ("zh", "不能证明当前失败"),
        ("ja", "現在の失敗を証明するものではありません"),
        ("en", "does not establish a current failure"),
    ] {
        let handoff = render_human_outcome(&outcome, language);
        assert!(handoff.starts_with("Outcome: 🟡"), "{language}: {handoff}");
        assert!(handoff.contains(observation), "{language}: {handoff}");
        assert!(
            !handoff.contains("finish.verification"),
            "{language}: {handoff}"
        );
    }
    assert_eq!(fs::read(stored_outcome).unwrap(), diagnostic_before);
}

#[test]
fn foreign_blocked_outcome_is_not_projected_as_a_current_failure() {
    let directory = repository();
    finish_work_item(directory.path(), "WI-RECOVERY").expect_err("first finish must block");
    let outcome_path = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY.outcome.json");
    let mut outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).unwrap()).unwrap();
    outcome["repositoryId"] = serde_json::json!(
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    );
    fs::write(&outcome_path, serde_json::to_vec_pretty(&outcome).unwrap()).unwrap();

    let projected = cockpit_repository::outcome_v2(directory.path(), "WI-RECOVERY").unwrap();
    assert_eq!(projected.state, cockpit_protocol::OutcomeState::NotReady);
    assert_eq!(
        projected.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    assert_ne!(
        projected.failed_gate.as_deref(),
        Some("finish.verification")
    );
}

#[cfg(unix)]
#[test]
fn symlinked_blocked_outcome_is_not_trusted() {
    use std::os::unix::fs::symlink;

    let directory = repository();
    finish_work_item(directory.path(), "WI-RECOVERY").expect_err("first finish must block");
    let outcome_path = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY.outcome.json");
    let target = directory
        .path()
        .join(".ai/work-items/active/WI-RECOVERY.blocked.json");
    fs::rename(&outcome_path, &target).unwrap();
    symlink(&target, &outcome_path).unwrap();

    let projected = cockpit_repository::outcome_v2(directory.path(), "WI-RECOVERY").unwrap();
    assert!(
        !projected
            .unknowns
            .iter()
            .any(|reason| reason == "prior_finish_diagnostic_unconfirmed")
    );
    assert_ne!(projected.state, cockpit_protocol::OutcomeState::Verified);
    assert_ne!(
        projected.failed_gate.as_deref(),
        Some("finish.verification")
    );
}

#[test]
fn unbound_active_outcome_json_cannot_hide_a_valid_verification_receipt() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-RECOVERY";
    record_verification(
        root,
        id,
        &serde_json::json!({"passed": true, "workItemId": id}),
        "test-runtime",
        &cockpit_core::Digest::sha256_bytes(b"test-runtime"),
    )
    .expect("record valid current verification");
    let evidence_path = root.join(".ai/evidence/WI-RECOVERY.verification.json");
    let evidence = fs::read(&evidence_path).unwrap();
    let summary_path = root.join(".ai/work-items/active/WI-RECOVERY.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary
        .as_object_mut()
        .unwrap()
        .remove("verificationRecoveryReconciled");
    fs::write(&summary_path, serde_json::to_vec(&summary).unwrap()).unwrap();
    let before = cockpit_repository::outcome_v2(root, id).expect("baseline verified Outcome");
    assert_eq!(before.state, cockpit_protocol::OutcomeState::Verified);
    let spoofed = serde_json::to_vec(&serde_json::json!({
        "state": "blocked",
        "repositoryId": cockpit_repository::repository_id(root),
        "workItemId": id,
        "failedGate": "fabricated.gate",
        "recoveryCondition": "Fabricated recovery instruction."
    }))
    .unwrap();
    let outcome_path = root.join(".ai/work-items/active/WI-RECOVERY.outcome.json");
    fs::write(&outcome_path, &spoofed).unwrap();

    let projected = cockpit_repository::outcome_v2(root, id).expect("current native Outcome");
    assert_eq!(projected.state, cockpit_protocol::OutcomeState::Verified);
    assert_eq!(projected.decision_state, before.decision_state);
    assert_eq!(projected.failed_gate, before.failed_gate);
    assert_eq!(projected.recovery_condition, before.recovery_condition);
    assert_eq!(fs::read(&evidence_path).unwrap(), evidence);
    assert_eq!(fs::read(outcome_path).unwrap(), spoofed);
}

#[test]
fn current_outcome_does_not_copy_bogus_failure_messages_when_verification_is_missing() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-RECOVERY";
    let baseline = cockpit_repository::outcome_v2(root, id).unwrap();
    let path = root.join(".ai/work-items/active/WI-RECOVERY.outcome.json");
    fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({
            "state": "blocked",
            "repositoryId": cockpit_repository::repository_id(root),
            "workItemId": id,
            "failedGate": "fabricated.gate",
            "recoveryCondition": "A fabricated recovery instruction."
        }))
        .unwrap(),
    )
    .unwrap();
    let current = cockpit_repository::outcome_v2(root, id).unwrap();
    assert_eq!(current.decision_state, baseline.decision_state);
    assert_eq!(current.failed_gate, baseline.failed_gate);
    assert_eq!(current.recovery_condition, baseline.recovery_condition);
}

#[test]
fn oversized_finish_diagnostic_is_not_read_or_projected() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-RECOVERY";
    let path = root.join(".ai/work-items/active/WI-RECOVERY.outcome.json");
    let mut bytes = serde_json::to_vec(&serde_json::json!({
        "state": "blocked",
        "repositoryId": cockpit_repository::repository_id(root),
        "workItemId": id,
    }))
    .unwrap();
    bytes.resize(64 * 1024 + 1, b' ');
    fs::write(&path, &bytes).unwrap();

    let outcome = cockpit_repository::outcome_v2(root, id).unwrap();
    assert_eq!(
        outcome.decision_state,
        Some(cockpit_core::DecisionState::Yellow)
    );
    assert!(
        !outcome
            .unknowns
            .iter()
            .any(|reason| reason == "prior_finish_diagnostic_unconfirmed")
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

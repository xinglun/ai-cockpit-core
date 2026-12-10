use cockpit_core::Digest;
use cockpit_repository::{
    WorkItemStartOptions, attach, checkpoint_work_item, finish_work_item, preflight_work_item,
    record_verification, record_work_item_governance_controls, start_work_item_with_options,
};
use std::{fs, process::Command, thread, time::Duration};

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
    let baseline = Command::new("git")
        .args([
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
            "commit",
            "--allow-empty",
            "--quiet",
            "-m",
            "fixture baseline",
        ])
        .current_dir(directory.path())
        .output()
        .expect("create fixture baseline");
    assert!(
        baseline.status.success(),
        "fixture baseline failed: {}",
        String::from_utf8_lossy(&baseline.stderr)
    );
    attach(directory.path()).expect("attach");
    start_work_item_with_options(
        directory.path(),
        "WI-PREFLIGHT",
        "review a bounded implementation",
        "record a human preflight receipt",
        &["crates/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            out_of_scope: vec!["target/**".into()],
            acceptance_criteria: vec!["bounded review remains explicit".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    preflight_work_item(
        directory.path(),
        &directory
            .path()
            .join(".ai/work-items/active/WI-PREFLIGHT.contract.json"),
    )
    .expect("preflight");
    directory
}

fn receipt(directory: &tempfile::TempDir) -> serde_json::Value {
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-PREFLIGHT.summary.json"),
        )
        .expect("summary"),
    )
    .expect("summary JSON");
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-PREFLIGHT.contract.json"),
        )
        .expect("contract"),
    )
    .expect("contract JSON");
    let contract_digest = cockpit_protocol::digest_json(&contract).expect("contract digest");
    serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "contract-preflight-review",
        "decision": "confirm_review",
        "workItemId": "WI-PREFLIGHT",
        "repositoryId": cockpit_repository::repository_id(directory.path()),
        "contractDigest": contract_digest,
        "preflightDecisionDigest": summary["preflightDecisionDigest"].clone(),
        "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"].clone(),
        "recordedAt": "2026-08-22T00:00:00Z",
        "recordedBy": "human:owner",
        "reason": "bounded implementation review confirmed"
    })
}

fn add_human_review_requirement(directory: &tempfile::TempDir) {
    let path = directory
        .path()
        .join(".ai/work-items/active/WI-PREFLIGHT.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    contract["agentCapability"] = serde_json::json!({
        "canImplement": true,
        "canVerify": true,
        "needsHumanDecision": true,
        "blockedReason": "review the bounded implementation path"
    });
    fs::write(path, serde_json::to_vec_pretty(&contract).unwrap()).unwrap();
}

#[test]
fn valid_preflight_decision_evidence_is_persisted_and_bound() {
    let directory = repository();
    let value = receipt(&directory);
    let summary = record_work_item_governance_controls(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"decisionEvidence": value}),
    )
    .expect("valid receipt");
    assert_eq!(summary["decisionEvidence"]["decision"], "confirm_review");
    assert!(
        directory
            .path()
            .join(".ai/decisions/WI-PREFLIGHT.preflight-review.json")
            .is_file()
    );
}

#[test]
fn exact_local_review_correction_requires_a_fresh_receipt() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-PREFLIGHT";
    add_human_review_requirement(&directory);
    let contract = root.join(".ai/work-items/active/WI-PREFLIGHT.contract.json");
    preflight_work_item(root, &contract).expect("prepare review");
    record_work_item_governance_controls(
        root,
        id,
        &serde_json::json!({"decisionEvidence": receipt(&directory)}),
    )
    .expect("record initial bound review");
    let approved = preflight_work_item(root, &contract).expect("approved preflight");
    assert_eq!(
        approved.review_state.as_deref(),
        Some("human_decision_recorded")
    );

    let path = root.join(".ai/decisions/WI-PREFLIGHT.preflight-review.json");
    let original = fs::read(&path).expect("exact receipt");
    cockpit_repository::record_review_correction(
        root,
        id,
        &cockpit_protocol::review_authority::ReviewCorrectionRequest {
            schema_version: 1,
            repository_id: cockpit_repository::repository_id(root).to_string(),
            work_item_id: id.into(),
            target_receipt_raw_digest: Digest::sha256_bytes(&original),
            reason: "The original preflight review needs to be reconsidered.".into(),
        },
    )
    .expect("append a local denial-only correction");
    let denied =
        checkpoint_work_item(root, id).expect_err("corrected receipt cannot authorize checkpoint");
    assert!(
        denied
            .to_string()
            .contains("preflight_decision_evidence_corrected"),
        "{denied}"
    );
    let corrected = preflight_work_item(root, &contract).expect("explain corrected review");
    assert_eq!(
        corrected.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    assert!(
        corrected
            .unknowns
            .iter()
            .any(|code| code == "preflight_decision_evidence_corrected")
    );
    assert!(
        !corrected
            .safe_actions
            .iter()
            .any(|action| action == "continue_to_checkpoint")
    );
    assert!(
        corrected
            .human_decision_request
            .unwrap()
            .what_happened
            .contains("correction")
    );
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut replacement = receipt(&directory);
    replacement["reason"] = "A fresh decision reviewed the bounded implementation.".into();
    replacement["recordedAt"] = "2026-08-22T00:01:00Z".into();
    record_work_item_governance_controls(
        root,
        id,
        &serde_json::json!({"decisionEvidence": replacement}),
    )
    .expect("record new bound review");
    let renewed = preflight_work_item(root, &contract).expect("fresh review is usable");
    assert_eq!(
        renewed.review_state.as_deref(),
        Some("human_decision_recorded")
    );
    assert_eq!(fs::read(path).unwrap(), original);
    checkpoint_work_item(root, id).expect("fresh review allows checkpoint");
}

#[test]
fn repeated_identical_preflight_does_not_rewrite_summary_or_observation_cache() {
    let directory = repository();
    let contract = directory
        .path()
        .join(".ai/work-items/active/WI-PREFLIGHT.contract.json");
    let summary = directory
        .path()
        .join(".ai/work-items/active/WI-PREFLIGHT.summary.json");
    let observation_cache = directory
        .path()
        .join(".ai/decisions/observer-snapshot.json");
    let summary_before = fs::read(&summary).expect("initial summary");
    let observation_cache_before = fs::read(&observation_cache).ok();

    thread::sleep(Duration::from_millis(5));
    preflight_work_item(directory.path(), &contract).expect("repeat identical preflight");

    assert_eq!(
        fs::read(&summary).expect("summary after repeated preflight"),
        summary_before,
        "unchanged preflight inputs must not rewrite the Summary timestamp or bytes"
    );
    assert_eq!(
        fs::read(&observation_cache).ok(),
        observation_cache_before,
        "preflight must not persist request-scoped observations"
    );
}

#[test]
fn refreshed_preflight_decision_is_append_only_after_snapshot_change() {
    let directory = repository();
    let first = receipt(&directory);
    record_work_item_governance_controls(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"decisionEvidence": first.clone()}),
    )
    .expect("first receipt");

    fs::write(
        directory.path().join("reviewed-after.rs"),
        b"fresh snapshot\n",
    )
    .unwrap();
    let contract = directory
        .path()
        .join(".ai/work-items/active/WI-PREFLIGHT.contract.json");
    preflight_work_item(directory.path(), &contract).expect("refresh preflight");
    let second = receipt(&directory);
    assert_ne!(
        first["repositorySnapshotDigest"],
        second["repositorySnapshotDigest"]
    );
    record_work_item_governance_controls(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"decisionEvidence": second.clone()}),
    )
    .expect("fresh receipt must be appended, not overwrite history");

    let decisions = directory.path().join(".ai/decisions");
    assert!(
        decisions
            .join("WI-PREFLIGHT.preflight-review.json")
            .is_file()
    );
    let versioned = fs::read_dir(&decisions)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("WI-PREFLIGHT.preflight-review.")
                        && name.ends_with(".json")
                        && name != "WI-PREFLIGHT.preflight-review.json"
                })
        })
        .expect("versioned receipt");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(versioned).unwrap()).unwrap(),
        second
    );
}

#[test]
fn foreign_or_stale_preflight_decision_evidence_is_rejected_without_writes() {
    let directory = repository();
    let mut value = receipt(&directory);
    value["repositoryId"] =
        serde_json::Value::String(Digest::sha256_bytes(b"foreign-repository").to_string());
    let error = record_work_item_governance_controls(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"decisionEvidence": value}),
    )
    .expect_err("foreign receipt must fail closed");
    assert!(error.to_string().contains("repository") || error.to_string().contains("identity"));
    assert!(
        !directory
            .path()
            .join(".ai/decisions/WI-PREFLIGHT.preflight-review.json")
            .exists()
    );
}

#[test]
fn bounded_human_review_survives_snapshot_refresh_but_not_contract_change() {
    let directory = repository();
    add_human_review_requirement(&directory);
    let contract = directory
        .path()
        .join(".ai/work-items/active/WI-PREFLIGHT.contract.json");
    let decision = preflight_work_item(directory.path(), &contract).expect("preflight review");
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );

    record_work_item_governance_controls(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"decisionEvidence": receipt(&directory)}),
    )
    .expect("record bound review");
    let original_snapshot_digest = receipt(&directory)["repositorySnapshotDigest"].clone();
    let confirmed = preflight_work_item(directory.path(), &contract).expect("re-preflight");
    assert_eq!(
        confirmed.review_state.as_deref(),
        Some("human_decision_recorded")
    );
    checkpoint_work_item(directory.path(), "WI-PREFLIGHT").expect("checkpoint after review");

    fs::create_dir_all(directory.path().join("crates")).unwrap();
    fs::write(
        directory.path().join("crates/reviewed-after.rs"),
        b"changed after review\n",
    )
    .unwrap();
    let add_source = Command::new("git")
        .args(["add", "--", "crates/reviewed-after.rs"])
        .current_dir(directory.path())
        .status()
        .expect("stage source snapshot");
    assert!(add_source.success(), "stage source snapshot");
    let commit_source = Command::new("git")
        .args([
            "-c",
            "user.name=AI Cockpit Test",
            "-c",
            "user.email=ai-cockpit-test@example.invalid",
            "commit",
            "--quiet",
            "-m",
            "fixture source snapshot",
        ])
        .current_dir(directory.path())
        .status()
        .expect("commit source snapshot");
    assert!(commit_source.success(), "commit source snapshot");
    let stale = preflight_work_item(directory.path(), &contract).expect("stale preflight");
    assert_eq!(
        stale.review_state.as_deref(),
        Some("human_decision_recorded"),
        "snapshot refresh should preserve bounded authorization: {stale:#?}"
    );
    assert_eq!(
        stale.outcome_state, "verification_pending",
        "preserving authorization must not reuse verification for a changed source snapshot"
    );
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-PREFLIGHT.summary.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_ne!(
        summary["preflightRepositorySnapshotDigest"],
        original_snapshot_digest
    );

    let mut changed_contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
    changed_contract["scope"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!("docs/**"));
    fs::write(
        &contract,
        serde_json::to_vec_pretty(&changed_contract).unwrap(),
    )
    .unwrap();
    let changed_boundary = preflight_work_item(directory.path(), &contract)
        .expect("preflight after Contract authority changes");
    assert_eq!(
        changed_boundary.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
}

#[test]
fn planned_required_scenario_is_implementation_ready_but_not_completion_evidence() {
    let directory = repository();
    let contract = directory
        .path()
        .join(".ai/work-items/active/WI-PREFLIGHT.contract.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
    value["risk"] = serde_json::json!("high");
    value["operation"] = serde_json::json!("code");
    value["scenarioCoverage"] = serde_json::json!([{
        "scenario": "post-implementation integration check",
        "required": true,
        "status": "unverified",
        "expected": "the integration check passes after implementation",
        "verificationPlan": "run the focused integration test and retain its receipt",
        "evidence": []
    }]);
    fs::write(&contract, serde_json::to_vec_pretty(&value).unwrap()).unwrap();

    let decision = preflight_work_item(directory.path(), &contract).expect("preflight");
    assert_eq!(decision.state, cockpit_core::DecisionState::Green);
    assert!(
        !decision.unknowns.iter().any(|unknown| unknown
            == "required_scenario_unverified:post-implementation integration check")
    );
    checkpoint_work_item(directory.path(), "WI-PREFLIGHT").expect("planned scenario checkpoint");
    record_verification(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"passed": true, "workItemId": "WI-PREFLIGHT"}),
        "test-runtime",
        &Digest::sha256_bytes(b"test-runtime"),
    )
    .expect("verification receipt");
    assert!(finish_work_item(directory.path(), "WI-PREFLIGHT").is_err());
}

#[cfg(unix)]
#[test]
fn existing_preflight_decision_symlink_is_never_replaced() {
    use std::os::unix::fs::symlink;

    let directory = repository();
    let decision_path = directory
        .path()
        .join(".ai/decisions/WI-PREFLIGHT.preflight-review.json");
    let target = directory.path().join("foreign.json");
    fs::write(&target, b"{}").unwrap();
    symlink(&target, &decision_path).unwrap();

    let error = record_work_item_governance_controls(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"decisionEvidence": receipt(&directory)}),
    )
    .expect_err("symlink destination must fail closed");
    assert!(error.to_string().contains("symlink"));
    assert!(
        fs::symlink_metadata(&decision_path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn malformed_preflight_decision_timestamp_is_rejected() {
    let directory = repository();
    let mut value = receipt(&directory);
    value["recordedAt"] = serde_json::json!("not-a-timestamp");
    let error = record_work_item_governance_controls(
        directory.path(),
        "WI-PREFLIGHT",
        &serde_json::json!({"decisionEvidence": value}),
    )
    .expect_err("malformed timestamp must fail closed");
    assert!(error.to_string().contains("RFC3339"));
}

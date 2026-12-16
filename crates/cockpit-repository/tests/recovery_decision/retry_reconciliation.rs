#[test]
fn retry_recovery_restores_checkpointed_state_after_failed_finish() {
    let directory = repository();
    let runtime = current_runtime();
    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["checkpointEvidence"] = json!([
        {"stage": "before_finish", "recorded": true}
    ]);
    summary["state"] = json!("finish_ready");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after repairing the lifecycle gate");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let mut retry = receipt(&directory, "retry after a failed finish projection");
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:04:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("retry recovery should reopen the legal checkpointed state");

    let recovered: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(recovered["state"], "checkpointed");
    assert_eq!(recovered["checkpointCount"], 1);
    assert_eq!(recovered["preflightState"], "green");
    assert_eq!(
        recovered["checkpointEvidence"]
            .as_array()
            .expect("checkpoint evidence")
            .iter()
            .filter(|entry| entry.get("stage") == Some(&json!("before_finish")))
            .count(),
        0,
        "retry must refresh a stale terminal checkpoint candidate"
    );
    assert!(recovered.get("failedGate").is_none());
    assert!(recovered.get("recoveryCondition").is_none());
    assert!(
        recovered["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "failed pre-finish artifacts must not become a completed predecessor"
    );
    let outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.outcome.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(outcome["state"], "blocked");
}

#[test]
fn future_dated_stale_retry_does_not_strand_current_runtime_recovery() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();

    let mut retry = receipt(
        &directory,
        "record a current retry before a clock-skewed receipt",
    );
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:02:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime)
        .expect("current retry recovery");

    let mut clock_skewed = retry;
    clock_skewed["runtimeDigest"] = json!(Digest::sha256_bytes(b"older-runtime").to_string());
    clock_skewed["decidedAt"] = json!("2099-01-01T00:00:00Z");
    let digest = cockpit_protocol::digest_json(&clock_skewed).expect("recovery digest");
    let path = directory.path().join(format!(
        ".ai/decisions/{id}.recovery.{}.json",
        digest.to_string().trim_start_matches("sha256:")
    ));
    fs::write(
        path,
        serde_json::to_vec_pretty(&clock_skewed).expect("recovery JSON"),
    )
    .expect("clock-skewed recovery");

    assert_action_admitted(directory.path(), id, "run_verification", &runtime);
}

#[test]
fn retry_recovery_clears_failed_finish_marker_when_state_is_already_checkpointed() {
    let directory = repository();
    let runtime = current_runtime();
    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["state"] = json!("checkpointed");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after restoring the lifecycle state");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let mut retry = receipt(&directory, "retry a checkpointed failed finish");
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:06:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("retry recovery should clear a stale failed-finish marker");

    let recovered: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(recovered["state"], "checkpointed");
    assert_eq!(recovered["recoveryRetryPending"], true);
    assert!(recovered.get("failedGate").is_none());
    assert!(recovered.get("recoveryCondition").is_none());
    assert!(
        recovered["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "partial blocked artifacts must remain provisional"
    );
}

#[test]
fn retry_recovery_admits_verification_after_a_blocked_finish_projection() {
    let directory = repository();
    let runtime = current_runtime();
    let outcome_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.outcome.json");
    fs::write(
        &outcome_path,
        serde_json::to_vec_pretty(&json!({
            "state": "blocked",
            "workItemId": "WI-BLOCKED",
            "repositoryId": repository_id(directory.path()),
            "failedGate": "finish.governance",
            "recoveryCondition": "retry after restoring the lifecycle state"
        }))
        .expect("blocked outcome JSON"),
    )
    .expect("blocked outcome");

    let mut retry = receipt(
        &directory,
        "retry a blocked finish through the public action path",
    );
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:07:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("retry recovery should be recorded");

    let status = work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &runtime)
        .expect("status after retry recovery");
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "an explicit retry must admit fresh verification even while the old blocked projection is visible: {status:#?}"
    );
    require_current_action_admission(directory.path(), "WI-BLOCKED", "run_verification", &runtime)
        .expect("the execution admission must consume the same retry authorization");
}

#[test]
fn pending_retry_remains_idempotent_after_same_version_runtime_rebuild() {
    let directory = repository();
    let original_runtime = current_runtime();
    let mut retry = receipt(&directory, "retry remains bound across a rebuild");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(original_runtime.runtime_version);
    retry["runtimeDigest"] = json!(original_runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:06:30Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &original_runtime)
        .expect("initial retry recovery");

    let rebuilt_runtime = RuntimeContext {
        runtime_version: original_runtime.runtime_version.clone(),
        protocol_version: original_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-0.2.31"),
    };
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &rebuilt_runtime)
        .expect("the exact pending retry marker remains idempotent after a same-version rebuild");

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &rebuilt_runtime)
            .expect("status after same-version rebuild");
    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "the current Runtime action, rather than a redundant preflight, must remain admitted: {status:#?}"
    );
    require_current_action_admission(
        directory.path(),
        "WI-BLOCKED",
        "run_verification",
        &rebuilt_runtime,
    )
    .expect("same-version rebuild retains current verification admission");
}

#[test]
fn pending_retry_survives_finalize_plan_but_rejects_unbound_contract_mutation() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();
    let mut retry = receipt(&directory, "retry before binding the reviewed resource");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/recovery-binding-finalize-plan".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request:
                "https://github.com/example/ai-cockpit/pull/recovery-binding-finalize-plan".into(),
        },
    )
    .expect("finalize-plan should preserve the authorized retry");
    anchor_resource_binding(directory.path(), id);
    review_bound_resource(directory.path(), id);

    assert_action_admitted(directory.path(), id, "run_verification", &runtime);

    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract")).expect("contract");
    contract["title"] = json!("unbound contract mutation");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract JSON"),
    )
    .expect("tamper contract");
    let error = preflight_work_item_with_runtime(directory.path(), &contract_path, &runtime)
        .expect_err("unbound Contract mutation must invalidate the pending retry");
    let broken_chain = "amendment Contract transition chain is discontinuous";
    assert!(
        error.to_string().contains(broken_chain),
        "unexpected error: {error}"
    );
    let status_error = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime)
        .expect_err("status must not project the tampered Contract as an admissible retry");
    assert!(
        status_error
            .to_string()
            .contains("exact start/checkpoint/history bindings"),
        "{status_error}"
    );
    assert!(
        require_current_action_admission(directory.path(), id, "run_verification", &runtime)
            .is_err(),
        "an unbound Contract must not be verified under the old retry"
    );
}

#[test]
fn pending_retry_survives_a_bounded_contract_amendment() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();
    let mut retry = receipt(&directory, "retry before a bounded Contract amendment");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:03:30Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/recovery-binding-amendment".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/recovery-binding-amendment"
                .into(),
        },
    )
    .expect("finalize-plan");
    anchor_resource_binding(directory.path(), id);
    amend_work_item_contract(
        directory.path(),
        id,
        &json!({
            "acceptanceAppend": ["the bounded amendment remains linked to the retry"]
        }),
        "cover a bounded Contract amendment after retry",
    )
    .expect("bounded Contract amendment");
    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    preflight_work_item(directory.path(), &contract_path)
        .expect("preflight after bounded Contract amendment");
    record_human_preflight_review(directory.path(), id);

    assert_action_admitted(directory.path(), id, "run_verification", &runtime);
}

#[test]
fn retry_recovery_accepts_a_lifecycle_state_failure_with_red_preflight() {
    let directory = repository();
    let runtime = current_runtime();
    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["state"] = json!("finish_ready");
    summary["preflightState"] = json!("red");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after restoring the lifecycle state");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let mut retry = receipt(
        &directory,
        "retry the governance transition after a red preflight",
    );
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:05:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &runtime)
        .expect("lifecycle state failure remains explicitly retryable");

    let recovered: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(recovered["state"], "checkpointed");
    assert_eq!(recovered["preflightState"], "red");
    assert!(recovered.get("failedGate").is_none());
    assert!(recovered.get("recoveryCondition").is_none());
}

#[test]
fn same_version_runtime_rebuild_marks_old_receipt_stale_without_retry_recovery() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-same-version"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "same-version-runtime-rebuild".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-runtime verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-runtime evidence");

    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_ne!(
        summary.get("recoveryRetryPending"),
        Some(&json!(true)),
        "a same-version executable rebuild must not require a retry decision"
    );

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &candidate_runtime)
            .expect("status before candidate action");
    assert!(
        !status.blockers.contains(&"governance_red".into()),
        "a valid prior receipt from a rebuilt same-version Runtime is stale, not contradictory"
    );
    assert!(status.missing_evidence.contains(&"evidence_stale".into()));

    assert!(
        status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "the candidate must admit a new exact-executable verification, not reuse the old receipt: {status:#?}"
    );
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "rebuilt-runtime-fresh-verification".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: candidate_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("candidate verification");
    let original_summary = fs::read(&summary_path).unwrap();
    let evidence_path = directory
        .path()
        .join(".ai/evidence/WI-BLOCKED.verification.json");
    let original_evidence = fs::read(&evidence_path).unwrap();
    let mut corrupted_policy: serde_json::Value =
        serde_json::from_slice(&original_summary).unwrap();
    corrupted_policy["taskOutcomeProjectionPolicy"]["producerRuntimeDigest"] =
        json!(Digest::sha256_bytes(b"foreign").to_string());
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&corrupted_policy).unwrap(),
    )
    .unwrap();
    assert!(
        record_verification_with_runtime(
            directory.path(),
            "WI-BLOCKED",
            &serde_json::to_value(&run.receipt).unwrap(),
            &candidate_runtime,
            &snapshot
        )
        .is_err(),
        "foreign prior policy must be rejected"
    );
    assert_eq!(
        fs::read(&evidence_path).unwrap(),
        original_evidence,
        "failed publication must preserve prior evidence"
    );
    fs::write(&summary_path, &original_summary).unwrap();
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).unwrap(),
        &candidate_runtime,
        &snapshot,
    )
    .expect("record new executable's fresh evidence");
    let evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(".ai/evidence/WI-BLOCKED.verification.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        evidence["runtimeDigest"],
        candidate_runtime.runtime_digest.to_string()
    );
    assert_eq!(
        evidence["receipt"]["runtimeDigest"],
        candidate_runtime.runtime_digest.to_string()
    );
    let summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(
        summary["taskOutcomeProjectionPolicy"]["producerRuntimeDigest"],
        candidate_runtime.runtime_digest.to_string()
    );
}

#[test]
fn runtime_mismatch_after_finish_is_rejected_before_verification() {
    let (directory, original_runtime) = ready_finished_active_repository();
    let replacement_runtime = RuntimeContext {
        runtime_version: original_runtime.runtime_version.clone(),
        protocol_version: original_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"different-runtime-after-finish"),
    };
    let root = directory.path();
    let snapshot = cockpit_git::GitRepository::discover(root)
        .expect("git repository")
        .snapshot()
        .expect("source snapshot");
    let evidence_path = root.join(".ai/evidence/WI-BLOCKED.verification.json");
    let outcome_path = root.join(".ai/work-items/active/WI-BLOCKED.outcome.json");
    let evidence_before = fs::read(&evidence_path).expect("formal evidence");
    let outcome_before = fs::read(&outcome_path).expect("canonical Outcome");
    let rejection =
        require_verification_preconditions(root, "WI-BLOCKED", &replacement_runtime, &snapshot)
            .expect_err("a replacement Runtime must be rejected before executing checks");
    assert!(
        rejection
            .to_string()
            .contains("finish_ready Runtime identity changed"),
        "the rejection must identify the exact pre-execution boundary: {rejection}"
    );
    assert_eq!(fs::read(&evidence_path).unwrap(), evidence_before);
    assert_eq!(fs::read(&outcome_path).unwrap(), outcome_before);
    assert!(
        !root
            .join(".ai/locks/WI-BLOCKED.verification-pending")
            .exists()
    );
}

#[test]
fn source_and_runtime_change_require_retry_before_verification_execution() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"changed-source-and-runtime"),
    };
    let original_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "before-source-and-runtime-change".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("old verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt"),
        &previous_runtime,
        &original_snapshot,
    )
    .expect("record old verification");
    fs::create_dir_all(directory.path().join("src")).expect("src directory");
    fs::write(directory.path().join("src/lib.rs"), "pub fn changed() {}\n").expect("source change");
    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let dirty =
        preflight_work_item_with_runtime(directory.path(), &contract_path, &candidate_runtime)
            .expect_err("the dirty changed source cannot be rebound");
    assert!(
        dirty
            .to_string()
            .contains("material_review_projection_unavailable"),
        "{dirty}"
    );
    git(directory.path(), &["add", "--", "src/lib.rs"]);
    git(
        directory.path(),
        &[
            "-c",
            "user.name=AI Cockpit test fixture",
            "-c",
            "user.email=ai-cockpit@example.invalid",
            "commit",
            "-qm",
            "Record changed source before refresh",
        ],
    );
    preflight_work_item_with_runtime(directory.path(), &contract_path, &candidate_runtime)
        .expect("current preflight");
    let candidate_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("candidate snapshot");
    let source_only = require_verification_preconditions(
        directory.path(),
        "WI-BLOCKED",
        &previous_runtime,
        &candidate_snapshot,
    );
    assert!(
        source_only.err().is_none_or(|error| !error
            .to_string()
            .contains("source and Runtime identity both changed")),
        "a source-only edit must keep its separate admission path"
    );
    let error = require_verification_preconditions(
        directory.path(),
        "WI-BLOCKED",
        &candidate_runtime,
        &candidate_snapshot,
    )
    .expect_err("a replacement receipt would be rejected after an expensive run");
    assert!(
        error.to_string().contains("native retry"),
        "the pre-execution reason must identify the required native retry: {error}"
    );
}

#[test]
fn same_version_runtime_rebuild_does_not_hide_a_malformed_old_receipt() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-with-invalid-receipt"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "same-version-runtime-malformed-receipt".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-runtime verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-runtime evidence");

    let evidence_path = directory
        .path()
        .join(".ai/evidence/WI-BLOCKED.verification.json");
    let mut evidence: serde_json::Value =
        serde_json::from_slice(&fs::read(&evidence_path).unwrap()).unwrap();
    evidence["receipt"]["passed"] = json!(false);
    evidence["receiptDigest"] = json!(
        cockpit_protocol::digest_json(&evidence["receipt"])
            .expect("recompute receipt digest")
            .to_string()
    );
    fs::write(
        &evidence_path,
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &candidate_runtime)
            .expect("status with malformed predecessor receipt");
    assert!(
        status.blockers.contains(&"governance_red".into())
            && status
                .missing_evidence
                .contains(&"evidence_contradictory".into()),
        "same-version Runtime rebuild must not downgrade a malformed receipt to stale: {status:#?}"
    );
    let damaged = fs::read(&evidence_path).unwrap();
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "malformed-prior-candidate".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: candidate_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("candidate verification");
    assert!(
        record_verification_with_runtime(
            directory.path(),
            "WI-BLOCKED",
            &serde_json::to_value(&run.receipt).unwrap(),
            &candidate_runtime,
            &snapshot
        )
        .is_err(),
        "malformed predecessor must block replacement"
    );
    assert_eq!(
        fs::read(&evidence_path).unwrap(),
        damaged,
        "failed publication must preserve damaged historical bytes"
    );
}

#[test]
fn different_runtime_version_still_requires_an_explicit_retry_recovery() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let candidate_runtime = RuntimeContext {
        runtime_version: "0.2.32".into(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"runtime-0.2.32"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "different-runtime-version".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-version verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-version evidence");

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &candidate_runtime)
            .expect("status after Runtime version change");
    assert!(
        status.blockers.contains(&"governance_red".into())
            && status
                .missing_evidence
                .contains(&"evidence_contradictory".into()),
        "a Runtime version change must retain the explicit recovery boundary: {status:#?}"
    );
    assert!(
        !status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification")
    );
    let evidence_path = directory
        .path()
        .join(".ai/evidence/WI-BLOCKED.verification.json");
    let original = fs::read(&evidence_path).unwrap();
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "different-version-candidate".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: candidate_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("candidate verification");
    assert!(
        record_verification_with_runtime(
            directory.path(),
            "WI-BLOCKED",
            &serde_json::to_value(&run.receipt).unwrap(),
            &candidate_runtime,
            &snapshot
        )
        .is_err()
    );
    assert_eq!(fs::read(&evidence_path).unwrap(), original);
}

#[test]
fn retry_recovery_classifies_previous_runtime_evidence_as_stale_before_verify() {
    let directory = repository();
    let previous_runtime = current_runtime();
    let current_runtime = RuntimeContext {
        runtime_version: previous_runtime.runtime_version.clone(),
        protocol_version: previous_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"runtime-current"),
    };
    let snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "runtime-transition-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: previous_runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("previous-runtime verification");
    record_verification_with_runtime(
        directory.path(),
        "WI-BLOCKED",
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &previous_runtime,
        &snapshot,
    )
    .expect("record previous-runtime evidence");

    let summary_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.summary.json");
    let mut summary: serde_json::Value =
        serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    summary["state"] = json!("checkpointed");
    summary["failedGate"] = json!("finish.governance");
    summary["recoveryCondition"] = json!("retry after the Runtime changed");
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    contract["title"] = json!("Contract revised before replacement verification");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();

    let mut retry = receipt(&directory, "retry after the Runtime changed");
    retry["decision"] = json!("retry");
    retry.as_object_mut().unwrap().remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(current_runtime.runtime_version);
    retry["runtimeDigest"] = json!(current_runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:07:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &retry, &current_runtime)
        .expect("retry recovery");

    let status =
        work_item_status_snapshot_with_runtime(directory.path(), "WI-BLOCKED", &current_runtime)
            .expect("status before replacement verification");
    assert!(
        !status
            .missing_evidence
            .contains(&"evidence_contradictory".into()),
        "runtime transition should be stale under an explicit retry"
    );
    assert!(status.missing_evidence.contains(&"evidence_stale".into()));
    assert_action_admitted(
        directory.path(),
        "WI-BLOCKED",
        "run_verification",
        &current_runtime,
    );
}

#[test]
fn retry_verify_preflight_finish_keeps_recovery_receipt_bound_to_the_attempt() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/recovery-binding".into(),
        },
    )
    .expect("finalization plan");
    anchor_resource_binding(directory.path(), id);
    review_bound_resource(directory.path(), id);

    let mut retry = receipt(&directory, "retry the failed lifecycle attempt");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:00:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    let outcome_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.outcome.json"));
    let mut projected_outcome: serde_json::Value =
        serde_json::from_slice(&fs::read(&outcome_path).expect("outcome")).expect("outcome JSON");
    projected_outcome["summary"] = json!("A later Runtime projection kept the item recoverable.");
    fs::write(
        &outcome_path,
        serde_json::to_vec_pretty(&projected_outcome).expect("projected outcome bytes"),
    )
    .expect("projected outcome");
    let events_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.events.jsonl"));
    let event = json!({
        "schemaVersion": 1,
        "eventId": "blocked-after-retry",
        "repositoryId": repository_id(directory.path()),
        "workItemId": id,
        "eventType": "blocked",
        "timestamp": "2026-08-28T05:01:00Z",
        "detail": "Runtime projected a recoverable retry state",
        "evidenceRefs": [],
        "relatedEventIds": [],
        "correctionOf": null
    });
    use std::io::Write;
    let mut events = fs::OpenOptions::new()
        .append(true)
        .open(&events_path)
        .expect("events");
    writeln!(
        events,
        "{}",
        serde_json::to_string(&event).expect("event JSON")
    )
    .expect("append event");

    let projected = outcome_v2_with_runtime(directory.path(), id, &runtime)
        .expect("Runtime-owned retry projection remains readable");
    assert_eq!(
        projected
            .recovery_decision
            .as_ref()
            .map(|value| value.decision.as_str()),
        Some("retry")
    );

    let git = cockpit_git::GitRepository::discover(directory.path()).expect("git repository");
    let snapshot = git.snapshot().expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "recovery-binding-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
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
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &runtime,
        &snapshot,
    )
    .expect("record verification");

    let recovered_summary: serde_json::Value = serde_json::from_slice(
        &fs::read(
            directory
                .path()
                .join(format!(".ai/work-items/active/{id}.summary.json")),
        )
        .expect("summary after retry verification"),
    )
    .expect("summary JSON");
    assert!(
        recovered_summary.get("recoveryRetryPending").is_none(),
        "fresh verification must consume the retry marker projection"
    );
    assert!(
        recovered_summary.get("recoveryRetryDecisionPath").is_none(),
        "fresh verification must not leave a stale retry path projection"
    );

    assert_action_admitted(directory.path(), id, "finish", &runtime);
    finish_work_item_with_runtime(directory.path(), id, &runtime)
        .expect("finish after retry verification");
}

#[test]
fn retry_after_previous_completion_appends_a_new_completion_without_rewriting_history() {
    let (directory, runtime) = ready_finished_active_repository();
    let id = "WI-BLOCKED";
    let events_path = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.events.jsonl"));
    let historical_event_bytes = fs::read(&events_path).expect("historical events");

    let mut retry = receipt(&directory, "retry after a previously completed attempt");
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-23T00:02:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    let git = cockpit_git::GitRepository::discover(directory.path()).expect("git repository");
    let snapshot = git.snapshot().expect("snapshot");
    let run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "retry-after-completion-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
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
        &serde_json::to_value(&run.receipt).expect("receipt JSON"),
        &runtime,
        &snapshot,
    )
    .expect("record verification");
    assert_action_admitted(directory.path(), id, "finish", &runtime);
    finish_work_item_with_runtime(directory.path(), id, &runtime)
        .expect("retry finish must append after a previous completion");

    let events_after = fs::read(&events_path).expect("events after retry");
    assert!(
        events_after.starts_with(&historical_event_bytes),
        "retry must preserve the prior completion event bytes"
    );
    assert_eq!(
        String::from_utf8_lossy(&events_after)
            .matches("\"eventType\":\"completed\"")
            .count(),
        2,
        "retry should append exactly one current completion"
    );
}

#[test]
fn retry_cannot_downgrade_a_completed_predecessor_after_finish_markers_are_removed() {
    for remove_event_binding in [false, true] {
        let (directory, runtime) = ready_finished_active_repository();
        let id = "WI-BLOCKED";
        let active = directory.path().join(".ai/work-items/active");
        let summary_path = active.join(format!("{id}.summary.json"));
        let mut summary: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        summary
            .as_object_mut()
            .unwrap()
            .remove("taskOutcomeProjectionPolicy");
        summary["lifecycleFacts"]
            .as_object_mut()
            .unwrap()
            .remove("taskOutcomeProjectionFinishBinding");
        fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();

        if remove_event_binding {
            let events_path = active.join(format!("{id}.events.jsonl"));
            let mut events = String::new();
            for line in fs::read_to_string(&events_path).unwrap().lines() {
                let mut value: serde_json::Value = serde_json::from_str(line).unwrap();
                if value["eventType"] == "completed" {
                    value.as_object_mut().unwrap().remove("projectionBinding");
                }
                events.push_str(&serde_json::to_string(&value).unwrap());
                events.push('\n');
            }
            fs::write(events_path, events).unwrap();
        }

        let mut retry = receipt(&directory, "reject marker deletion after completion");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-23T00:08:00Z");
        let error = record_recovery_decision(directory.path(), id, &retry, &runtime)
            .expect_err("a completion declaration cannot be downgraded into an early retry");
        assert!(
            error.to_string().contains("completion event exists"),
            "unexpected rejection for remove_event_binding={remove_event_binding}: {error}"
        );
        let unchanged: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        assert_eq!(unchanged["state"], "finish_ready");
        assert!(unchanged.get("recoveryRetryPending").is_none());
        assert!(
            !directory
                .path()
                .join(format!(".ai/decisions/{id}.recovery.json"))
                .exists()
        );
    }
}

#[test]
fn contract_amendment_allows_fresh_verification_to_reconcile_stale_evidence() {
    let directory = repository();
    let id = "WI-BLOCKED";
    let runtime = current_runtime();

    let initial_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("initial snapshot");
    let initial_run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "contract-amendment-initial-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("initial verification run");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&initial_run.receipt).expect("initial receipt JSON"),
        &runtime,
        &initial_snapshot,
    )
    .expect("initial verification");

    let mut retry = receipt(
        &directory,
        "retry after binding the reviewed resource context",
    );
    retry["decision"] = json!("retry");
    retry
        .as_object_mut()
        .expect("retry receipt object")
        .remove("successorWorkItemId");
    retry["runtimeVersion"] = json!(runtime.runtime_version);
    retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    retry["decidedAt"] = json!("2026-08-28T05:04:00Z");
    record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item(directory.path(), &contract).expect("refresh preflight before binding");
    plan_resource_finalization(
        directory.path(),
        id,
        &ResourceFinalizationContext {
            branch: "feature/contract-amendment-recovery".into(),
            worktree: directory.path().display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/ai-cockpit/pull/355".into(),
        },
    )
    .expect("finalization plan");
    anchor_resource_binding(directory.path(), id);
    let history = cockpit_repository::read_work_item_contract_amendments(directory.path(), id)
        .expect("native resource binding journal");
    assert_eq!(history.len(), 1);
    assert_ne!(
        history[0].previous_contract_digest,
        history[0].new_contract_digest
    );
    review_bound_resource(directory.path(), id);

    let stale_status = work_item_status_snapshot_with_runtime(directory.path(), id, &runtime)
        .expect("stale predecessor evidence should remain recoverable");
    assert!(
        !stale_status
            .missing_evidence
            .contains(&"evidence_contradictory".into())
    );
    assert_action_admitted(directory.path(), id, "run_verification", &runtime);

    let refreshed_snapshot = cockpit_git::GitRepository::discover(directory.path())
        .expect("git repository")
        .snapshot()
        .expect("refreshed snapshot");
    let refreshed_run = run_repository_verification(
        directory.path(),
        &RepositoryVerificationRequest {
            node_id: "contract-amendment-fresh-check".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: vec!["src/**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        },
    )
    .expect("fresh verification run");
    record_verification_with_runtime(
        directory.path(),
        id,
        &serde_json::to_value(&refreshed_run.receipt).expect("fresh receipt JSON"),
        &runtime,
        &refreshed_snapshot,
    )
    .expect("fresh verification should reconcile the amendment");

    assert_action_admitted(directory.path(), id, "finish", &runtime);
}

#[test]
fn pending_retry_requires_a_matching_receipt_at_each_lifecycle_boundary() {
    for case in ["missing", "misnamed", "tampered"] {
        let directory = repository();
        let id = "WI-BLOCKED";
        let runtime = current_runtime();
        plan_resource_finalization(
            directory.path(),
            id,
            &ResourceFinalizationContext {
                branch: "feature/recovery-binding-negative".into(),
                worktree: directory.path().display().to_string(),
                base_branch: "main".into(),
                base_remote: "origin".into(),
                provider: "github".into(),
                pull_request:
                    "https://github.com/example/ai-cockpit/pull/recovery-binding-negative".into(),
            },
        )
        .expect("finalization plan");

        let mut retry = receipt(&directory, "retry with a pending current receipt");
        retry["decision"] = json!("retry");
        retry
            .as_object_mut()
            .expect("retry receipt object")
            .remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:02:00Z");
        record_recovery_decision(directory.path(), id, &retry, &runtime).expect("retry recovery");

        let canonical = directory
            .path()
            .join(".ai/decisions/WI-BLOCKED.recovery.json");
        match case {
            "missing" => fs::remove_file(&canonical).expect("remove retry receipt"),
            "misnamed" => fs::rename(
                &canonical,
                directory
                    .path()
                    .join(".ai/decisions/WI-BLOCKED.recovery.misnamed.json"),
            )
            .expect("rename retry receipt"),
            "tampered" => {
                let mut value: serde_json::Value =
                    serde_json::from_slice(&fs::read(&canonical).expect("retry receipt"))
                        .expect("retry receipt JSON");
                value["predecessorSummaryDigest"] = json!(Digest::sha256_bytes(b"stale-summary"));
                fs::write(
                    &canonical,
                    serde_json::to_vec_pretty(&value).expect("receipt JSON"),
                )
                .expect("tamper retry receipt");
            }
            _ => unreachable!(),
        }

        let outcome = outcome_v2_with_runtime(directory.path(), id, &runtime)
            .expect("invalid pending retry remains renderable");
        assert_eq!(outcome.state, OutcomeState::Unknown, "{case}");
        assert_eq!(
            outcome.decision_state,
            Some(cockpit_core::DecisionState::Red),
            "{case}"
        );
        assert!(
            outcome
                .unknowns
                .contains(&"recovery_decision_invalid".into()),
            "{case}: {:?}",
            outcome.unknowns
        );

        let contract_path = directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.contract.json");
        let preflight =
            preflight_work_item_with_runtime(directory.path(), &contract_path, &runtime)
                .expect_err("preflight must not trust a pending marker alone");
        assert!(
            preflight.to_string().contains("recovery_decision_invalid"),
            "{case}: {preflight}"
        );

        let git = cockpit_git::GitRepository::discover(directory.path()).expect("git repository");
        let snapshot = git.snapshot().expect("snapshot");
        let run = run_repository_verification(
            directory.path(),
            &RepositoryVerificationRequest {
                node_id: "recovery-binding-negative-check".into(),
                program: "true".into(),
                args: Vec::new(),
                scope: vec!["src/**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: None,
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .expect("verification run");
        let record = record_verification_with_runtime(
            directory.path(),
            id,
            &serde_json::to_value(&run.receipt).expect("receipt JSON"),
            &runtime,
            &snapshot,
        )
        .expect_err("verification must not trust a pending marker alone");
        assert!(
            record.to_string().contains("recovery_decision_invalid"),
            "{case}: {record}"
        );

        let finish = finish_work_item_with_runtime(directory.path(), id, &runtime)
            .expect_err("finish must not trust a pending marker alone");
        assert!(
            finish.to_string().contains("recovery_decision_invalid"),
            "{case}: {finish}"
        );
    }
}

#[test]
fn newer_retry_receipt_supersedes_stale_contract_binding_in_append_only_chain() {
    let directory = repository();
    let runtime = current_runtime();

    let mut first = receipt(&directory, "record the initial retry");
    first["decision"] = json!("retry");
    first.as_object_mut().unwrap().remove("successorWorkItemId");
    first["runtimeVersion"] = json!(runtime.runtime_version);
    first["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    first["decidedAt"] = json!("2026-08-23T00:06:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &first, &runtime)
        .expect("initial retry receipt");

    let contract_path = directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
    contract["title"] = json!("amended recovery");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();

    let mut second = receipt(&directory, "record the amended retry");
    second["decision"] = json!("retry");
    second
        .as_object_mut()
        .unwrap()
        .remove("successorWorkItemId");
    second["runtimeVersion"] = json!(runtime.runtime_version);
    second["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
    second["decidedAt"] = json!("2026-08-23T00:07:00Z");
    record_recovery_decision(directory.path(), "WI-BLOCKED", &second, &runtime)
        .expect("amended retry receipt");

    let outcome = outcome_v2_with_runtime(directory.path(), "WI-BLOCKED", &runtime)
        .expect("newer valid recovery receipt should be selected");
    assert_eq!(
        outcome.recovery_decision.as_ref().unwrap().reason,
        "record the amended retry"
    );
}

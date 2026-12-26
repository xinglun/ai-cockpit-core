use super::*;
use crate::{
    finish_work_item_with_runtime, outcome_v2_with_runtime, require_verification_preconditions,
    work_item_status_snapshot_with_runtime,
};
use std::process::Command;

#[test]
fn native_retry_summary_accepts_exact_active_states_only() {
    let digest = Digest::sha256_bytes(b"synthetic recovery binding");
    let prepare = |state: serde_json::Value| {
        prepare_retry_summary(
            Path::new("WI-SSOT.summary.json"),
            serde_json::json!({
                "state": state, "checkpointCount": 1, "preflightState": "green",
                "updatedAt": "before",
            }),
            "WI-SSOT.recovery.json".into(),
            &digest,
            &digest,
            "after".into(),
        )
    };
    for (state, updated_at) in [("checkpointed", "before"), ("finish_ready", "after")] {
        let summary = prepare(serde_json::json!(state)).unwrap();
        assert_eq!(summary["state"], "checkpointed");
        assert_eq!(summary["updatedAt"], updated_at);
        assert_eq!(summary["recoveryRetryPending"], true);
    }
    for state in [
        "verification_pending",
        "not_ready",
        "closed",
        "future_state",
    ] {
        let error = prepare(serde_json::json!(state)).unwrap_err();
        assert!(matches!(error, ObserverError::State { message, .. }
            if message == format!("retry recovery requires finish_ready state, got {state}")));
    }
    for nonstring in [serde_json::json!(null), serde_json::json!(7)] {
        assert!(matches!(
            prepare(nonstring),
            Err(ObserverError::State { .. })
        ));
    }
    let contract = Digest::sha256_bytes(b"different synthetic contract binding");
    let counts = [
        None,
        Some(serde_json::json!(1)),
        Some(serde_json::json!(1.0)),
        Some(serde_json::json!("1")),
        Some(serde_json::json!(null)),
        Some(serde_json::json!(2)),
        Some(serde_json::json!(-1)),
        Some(serde_json::json!(true)),
    ];
    let preflights = [
        None,
        Some(serde_json::json!("green")),
        Some(serde_json::json!("yellow")),
        Some(serde_json::json!("red")),
        Some(serde_json::json!("Green")),
        Some(serde_json::json!("green ")),
        Some(serde_json::json!(1)),
        Some(serde_json::json!(null)),
    ];
    let gates = [
        None,
        Some(serde_json::json!("finish.")),
        Some(serde_json::json!("finish.lifecycle")),
        Some(serde_json::json!("finish:")),
        Some(serde_json::json!("finish")),
        Some(serde_json::json!("Finish.lifecycle")),
        Some(serde_json::json!("xfinish.lifecycle")),
        Some(serde_json::json!("finish.日本語")),
        Some(serde_json::json!(null)),
        Some(serde_json::json!(1)),
    ];
    for state in ["checkpointed", "finish_ready"] {
        for count in &counts {
            for preflight in &preflights {
                for gate in &gates {
                    let mut source = serde_json::json!({"state": state, "updatedAt":"before", "checkpointEvidence":[{"stage":"before_finish", "value":"removed"},{"stage":"before_execute"},{"other":true}], "recoveryCondition":"old", "outcomeState":"old", "unrelated":{"keep":true}});
                    for (key, value) in [
                        ("checkpointCount", count),
                        ("preflightState", preflight),
                        ("failedGate", gate),
                    ] {
                        if let Some(value) = value {
                            source[key] = value.clone();
                        }
                    }
                    assert_eq!(
                        source["checkpointCount"].as_u64() == Some(1),
                        source["checkpointCount"] == serde_json::json!(1),
                        "raw integer adapter: {source}"
                    );
                    let reset_finish = state == "finish_ready"
                        && source["checkpointCount"] == serde_json::json!(1)
                        && (matches!(source["preflightState"].as_str(), Some("green" | "yellow"))
                            || source["failedGate"]
                                .as_str()
                                .is_some_and(|gate| gate.starts_with("finish.")));
                    let allowed = state == "checkpointed" || reset_finish;
                    let result = prepare_retry_summary(
                        Path::new("WI-SSOT.summary.json"),
                        source.clone(),
                        "WI-SSOT.recovery.json".into(),
                        &digest,
                        &contract,
                        "after".into(),
                    );
                    if !allowed {
                        assert!(
                            matches!(result, Err(ObserverError::State { message, .. }) if message == "retry recovery requires one checkpoint and either a non-red preflight result or a failed finish.lifecycle transition"),
                            "{source}"
                        );
                        continue;
                    }
                    let mut expected = source.clone();
                    if reset_finish {
                        expected["state"] = "checkpointed".into();
                        expected["updatedAt"] = "after".into();
                    }
                    expected["checkpointEvidence"] =
                        serde_json::json!([{"stage":"before_execute"},{"other":true}]);
                    let object = expected.as_object_mut().unwrap();
                    for key in ["failedGate", "recoveryCondition", "outcomeState"] {
                        object.remove(key);
                    }
                    expected["recoveryRetryPending"] = true.into();
                    expected["recoveryRetryDecisionPath"] = "WI-SSOT.recovery.json".into();
                    expected["recoveryRetryDecisionDigest"] = digest.to_string().into();
                    expected["recoveryRetryContractDigest"] = contract.to_string().into();
                    assert_eq!(result.unwrap(), expected, "{source}");
                }
            }
        }
    }
}

#[test]
fn mixed_cleanup_unknown_records_preserve_observed_command_results() {
    let clean_exit = serde_json::json!({
        "spawned": true,
        "timedOut": false,
        "exitCode": 0,
        "terminationSignal": null
    });
    let uncertain_exit = serde_json::json!({
        "spawned": true,
        "timedOut": false,
        "exitCode": 0,
        "terminationSignal": null,
        "commandResult": "succeeded",
        "cleanupUncertainty": {"phase": "mac_descendant_boundary"}
    });
    assert_eq!(
        summarize_cleanup_unknown_command_results(&[clean_exit.clone(), uncertain_exit.clone(),]),
        Some("succeeded")
    );

    let failed = serde_json::json!({
        "spawned": true,
        "timedOut": false,
        "exitCode": 7,
        "terminationSignal": null
    });
    assert_eq!(
        summarize_cleanup_unknown_command_results(&[failed, uncertain_exit.clone()]),
        Some("failed")
    );

    let timed_out = serde_json::json!({
        "spawned": true,
        "timedOut": true,
        "exitCode": null,
        "terminationSignal": null
    });
    assert_eq!(
        summarize_cleanup_unknown_command_results(&[timed_out, uncertain_exit.clone()]),
        Some("unknown")
    );

    let mut contradictory = uncertain_exit;
    contradictory["commandResult"] = serde_json::json!("failed");
    assert_eq!(
        summarize_cleanup_unknown_command_results(&[clean_exit.clone(), contradictory]),
        None
    );
    assert_eq!(
        summarize_cleanup_unknown_command_results(&[clean_exit]),
        None
    );
}

#[test]
fn explicit_supersession_overrides_tied_attempt_digest_order() {
    let execution_id = format!("sha256:{}", "f".repeat(64));
    let rejection_id = format!("sha256:{}", "0".repeat(64));
    let projection = |state: &str, attempt_id: &str| CurrentVerificationAttemptProjection {
        state: state.into(),
        attempt_id: attempt_id.into(),
        path: ".ai/evidence/attempt.json".into(),
        command_result: None,
        diagnostic_code: None,
        diagnostic_message: None,
        snapshot_digest: "sha256:snapshot".into(),
    };

    let selected = select_current_verification_attempt_projection(vec![
        (
            "2026-09-27T00:00:00Z".into(),
            None,
            projection("execution_completed", &execution_id),
        ),
        (
            "2026-09-27T00:00:00Z".into(),
            Some(execution_id),
            projection("formal_receipt_rejected", &rejection_id),
        ),
    ]);
    let Some(selected) = selected else {
        panic!("an unsuperseded rejection must remain the current attempt");
    };

    assert_eq!(selected.state, "formal_receipt_rejected");
    assert_eq!(selected.attempt_id, rejection_id);
}

#[test]
fn retryable_failure_does_not_displace_protective_attempt_observations() {
    let candidate = |created: &str, state: &str| -> VerificationAttemptCandidate {
        (
            created.into(),
            None,
            CurrentVerificationAttemptProjection {
                state: state.into(),
                attempt_id: state.into(),
                path: format!(".ai/evidence/{state}.json"),
                command_result: None,
                diagnostic_code: None,
                diagnostic_message: None,
                snapshot_digest: "sha256:snapshot".into(),
            },
        )
    };
    for protective in ["cleanup_unknown", "formal_receipt_rejected"] {
        let (existing, failure) = select_current_verification_attempt_observations(vec![
            candidate("2026-09-27T00:00:00Z", protective),
            candidate("2026-09-27T00:00:01Z", "execution_failed"),
        ]);
        assert_eq!(existing.unwrap().state, protective);
        assert_eq!(failure.unwrap().state, "execution_failed");
    }
    let (existing, failure) = select_current_verification_attempt_observations(vec![
        candidate("2026-09-27T00:00:00Z", "execution_failed"),
        candidate("2026-09-27T00:00:01Z", "execution_completed"),
    ]);
    assert_eq!(existing.unwrap().state, "execution_completed");
    assert!(failure.is_none());
}

#[test]
fn tied_verification_observations_do_not_claim_a_latest_failed_attempt() {
    let candidate = |created: &str, state: &str, id: &str| -> VerificationAttemptCandidate {
        (
            created.into(),
            None,
            CurrentVerificationAttemptProjection {
                state: state.into(),
                attempt_id: id.into(),
                path: format!(".ai/evidence/{id}.json"),
                command_result: None,
                diagnostic_code: None,
                diagnostic_message: None,
                snapshot_digest: "sha256:snapshot".into(),
            },
        )
    };
    let observed_at = "2026-09-27T00:00:00Z";
    let success = "execution_completed";
    let protective = "cleanup_unknown";
    for known in [success, protective, "formal_receipt_rejected"] {
        for (failed_id, known_id) in [("sha256:f", "sha256:0"), ("sha256:0", "sha256:f")] {
            let (existing, failure) = select_current_verification_attempt_observations(vec![
                candidate(observed_at, "execution_failed", failed_id),
                candidate(observed_at, known, known_id),
            ]);
            assert_eq!(existing.unwrap().state, known);
            assert!(
                failure.is_none(),
                "must not use digest order against {known}"
            );
        }
    }
    let (existing, failure) = select_current_verification_attempt_observations(vec![
        candidate(observed_at, "execution_failed", "sha256:f"),
        candidate(observed_at, "execution_failed", "sha256:0"),
    ]);
    assert!(existing.is_none());
    assert!(
        failure.is_none(),
        "neither tied failure is provably the latest"
    );

    let (existing, failure) = select_current_verification_attempt_observations(vec![
        candidate(observed_at, "execution_failed", "sha256:f"),
        candidate("2026-09-26T18:00:00-06:00", protective, "sha256:0"),
    ]);
    assert_eq!(existing.unwrap().state, protective);
    assert!(failure.is_none(), "equivalent offsets are the same instant");

    let (existing, failure) = select_current_verification_attempt_observations(vec![
        candidate("2026-09-26T19:00:00-06:00", "execution_failed", "sha256:f"),
        candidate(observed_at, success, "sha256:0"),
    ]);
    assert_eq!(existing.unwrap().state, success);
    assert_eq!(failure.unwrap().state, "execution_failed");

    let (existing, failure) = select_current_verification_attempt_observations(vec![
        candidate(observed_at, "execution_failed", "sha256:f"),
        candidate("corrupt-time", protective, "sha256:0"),
    ]);
    assert_eq!(existing.unwrap().state, protective);
    assert!(failure.is_none(), "malformed competing time is not absence");

    let (existing, failure) = select_current_verification_attempt_observations(vec![
        candidate(observed_at, success, "sha256:0"),
        candidate("9999-01-01T00:00:00Z", "execution_failed", "sha256:f"),
    ]);
    assert_eq!(existing.unwrap().state, success);
    assert!(
        failure.is_none(),
        "a future record cannot substantiate a prior failure"
    );

    let (_, failure) = select_current_verification_attempt_observations(vec![candidate(
        "corrupt-time",
        "execution_failed",
        "sha256:f",
    )]);
    assert!(
        failure.is_none(),
        "malformed time cannot justify a latest attempt"
    );
}

#[test]
fn recovery_rejection_diagnostics_are_bounded() {
    let unknowns = (0..100)
        .map(|index| format!("untrusted-{index}-{}", "x".repeat(2048)))
        .collect::<Vec<_>>();
    let rendered_unknowns = bounded_recovery_unknowns(&unknowns);
    assert!(
        rendered_unknowns.len() <= MAX_RECOVERY_UNKNOWN_DIAGNOSTIC_BYTES,
        "unknown list must have a strict byte bound: {} bytes",
        rendered_unknowns.len()
    );
    assert!(
        rendered_unknowns.contains("+92 omitted"),
        "truncation must report omitted unknowns: {rendered_unknowns}"
    );
    let rendered_message = bounded_recovery_projection_message("x".repeat(10_000));
    assert!(
        rendered_message.len() <= MAX_RECOVERY_PROJECTION_MESSAGE_BYTES,
        "the final recovery diagnostic must have a strict byte bound"
    );
}

#[test]
fn recovery_rejection_diagnostics_are_bounded_for_rejected_projection() {
    let unknowns = (0..100)
        .map(|index| format!("untrusted-{index}-{}", "x".repeat(2048)))
        .collect::<Vec<_>>();
    let outcome = OutcomeV2 {
        schema_version: 2,
        source_coverage: None,
        probe_summary: None,
        repository_id: "repository".into(),
        work_item_id: "WI-RECOVERY-DIAGNOSTIC".into(),
        state: OutcomeState::NotReady,
        decision_state: Some(DecisionState::Yellow),
        summary: "verification is not current".into(),
        acceptance_results: Vec::new(),
        unknowns,
        evidence_refs: Vec::new(),
        human_benefit_report: cockpit_protocol::HumanBenefitReport {
            state: OutcomeState::Unknown,
            user_visible_changes: Vec::new(),
            affected_users: Vec::new(),
            unknowns: Vec::new(),
            evidence_refs: Vec::new(),
        },
        task_outcome_report: None,
        failed_gate: None,
        recovery_condition: None,
        recovery_decision: None,
        historical_status: None,
        governance_reasons: Vec::new(),
        finalization: None,
    };
    let evidence = serde_json::json!({
        "repositorySnapshotDigest": "sha256:current",
        "contractDigest": "sha256:contract",
        "runtimeDigest": "sha256:runtime"
    });
    let snapshot_digest = Digest::sha256_bytes(b"current snapshot");

    let error = recovery_projection_rejection(
        PathBuf::from(".ai/evidence/WI-RECOVERY-DIAGNOSTIC.verification.json"),
        &outcome,
        &evidence,
        &snapshot_digest,
    )
    .expect("a non-green recovery projection must be rejected");
    let ObserverError::State { message, .. } = error else {
        panic!("rejected projection must preserve its structured state error");
    };
    assert!(
        message.len() <= MAX_RECOVERY_PROJECTION_MESSAGE_BYTES,
        "the composed rejected-projection diagnostic must be bounded: {} bytes",
        message.len()
    );
    assert!(
        message.contains("+92 omitted"),
        "the composed diagnostic must report omitted unknowns: {message}"
    );
    assert!(
        !message.contains(&"x".repeat(128)),
        "the composed diagnostic must truncate each untrusted unknown entry"
    );
}

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("repository tempdir");
    let output = Command::new("git")
        .args(["init", "-q"])
        .current_dir(directory.path())
        .output()
        .expect("git init");
    assert!(
        output.status.success(),
        "git init failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "fixture baseline",
            ])
            .current_dir(directory.path())
            .status()
            .expect("git commit baseline")
            .success()
    );
    attach(directory.path()).expect("attach repository");
    directory
}

#[test]
fn retry_accepts_partial_unbound_projection_but_rejects_partial_bound_finish() {
    let directory = tempfile::tempdir().expect("fixture directory");
    let root = directory.path();
    let active = root.join(".ai/work-items/active");
    std::fs::create_dir_all(&active).expect("active directory");
    let work_item_id = "WI-PARTIAL-RETRY-PROJECTION";
    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    std::fs::write(&report_path, br#"{"schemaVersion":1}"#).expect("partial report");
    let mut unbound_summary = serde_json::json!({
        "state": "checkpointed",
        "lifecycleFacts": {}
    });

    super::preserve_task_outcome_projection_predecessor(root, work_item_id, &mut unbound_summary)
        .expect("an unbound checkpointed projection is provisional and replaceable");
    assert!(unbound_summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"].is_null());

    let mut bound_summary = serde_json::json!({
        "state": "checkpointed",
        "lifecycleFacts": {
            "taskOutcomeProjectionFinishBinding": {"schemaVersion": 1}
        }
    });
    let error =
        super::preserve_task_outcome_projection_predecessor(root, work_item_id, &mut bound_summary)
            .expect_err("a finish-bound projection with missing artifacts is damaged");
    assert!(
        error
            .to_string()
            .contains("incomplete predecessor Task Outcome projection"),
        "bound partial projection must remain an explicit failure: {error}"
    );
}

#[test]
fn advisory_attempt_unavailable_preserves_verified_finish_but_not_missing_evidence() {
    const ID: &str = "WI-FINISH-ADVISORY-ATTEMPT";
    let directory = repository();
    let root = directory.path();
    let runtime = publication_runtime();
    prepare_publication(root, ID, &runtime);
    let (receipt, source) = publication_receipt(root, ID, &runtime);
    record_verification_with_runtime(root, ID, &receipt, &runtime, &source).unwrap();
    let summary_path = root.join(format!(".ai/work-items/active/{ID}.summary.json"));
    let evidence_path = root.join(format!(".ai/evidence/{ID}.verification.json"));
    let summary = fs::read(&summary_path).unwrap();
    let evidence = fs::read(&evidence_path).unwrap();

    let describe = || super::super::work_item_status_snapshot_with_runtime(root, ID, &runtime);
    let admit = || {
        super::super::require_current_action_admission_with_caller(
            root, ID, "finish", &runtime, None,
        )
    };

    let before = describe().unwrap();
    assert_eq!(before.verification, "verified");
    assert!(before.safe_actions.iter().any(|action| action == "finish"));
    let admission_digest = admit().unwrap().admission_digest;
    let outcome = super::super::outcome_v2_with_runtime(root, ID, &runtime).unwrap();
    assert!(
        !outcome
            .unknowns
            .iter()
            .any(|reason| reason == "verification_attempt_advisory_unavailable")
    );

    struct ClearAdvisoryReadFault;
    impl Drop for ClearAdvisoryReadFault {
        fn drop(&mut self) {
            FAIL_ATTEMPT_ADVISORY_READ.with(|fault| fault.set(false));
        }
    }
    let _fault_scope = ClearAdvisoryReadFault;
    FAIL_ATTEMPT_ADVISORY_READ.with(|fault| fault.set(true));
    let observed = describe().unwrap();
    assert_eq!(observed.verification, before.verification);
    assert_eq!(observed.safe_actions, before.safe_actions);
    assert_eq!(observed.completion_domains, before.completion_domains);
    assert_eq!(admit().unwrap().admission_digest, admission_digest);
    assert!(
        observed
            .unknowns
            .iter()
            .any(|reason| reason == VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE)
    );
    assert!(
        !observed
            .effective_unknowns
            .iter()
            .any(|reason| reason == VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE)
    );
    let degraded = super::super::outcome_v2_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(degraded.state, outcome.state);
    assert_eq!(degraded.decision_state, outcome.decision_state);
    assert!(
        degraded
            .unknowns
            .iter()
            .any(|reason| reason == "verification_attempt_advisory_unavailable")
    );
    assert!(
        !degraded
            .unknowns
            .iter()
            .any(|reason| reason.starts_with("verification_attempt_cleanup_unknown:"))
    );
    assert_eq!(fs::read(&summary_path).unwrap(), summary);
    assert_eq!(fs::read(&evidence_path).unwrap(), evidence);

    let held_evidence = directory
        .path()
        .join(".ai/evidence/advisory-test-held-receipt.json");
    fs::rename(&evidence_path, &held_evidence).unwrap();
    assert!(
        admit().is_err(),
        "advisory isolation cannot admit without the formal receipt"
    );
    assert_eq!(fs::read(&summary_path).unwrap(), summary);
    assert!(!evidence_path.exists());
    fs::rename(&held_evidence, &evidence_path).unwrap();
    assert_eq!(
        finish_work_item_with_runtime(root, ID, &runtime)
            .unwrap()
            .state,
        "finish_ready"
    );
    assert_eq!(fs::read(&evidence_path).unwrap(), evidence);
}

fn publication_runtime() -> RuntimeContext {
    RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"publication-fixture"),
    }
}

fn prepare_publication(root: &Path, id: &str, runtime: &RuntimeContext) {
    start_work_item_with_options(
        root,
        id,
        "verify a local command",
        "record its result",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["local command succeeds".into()],
            required_evidence_classes: vec!["verification".into()],
            verification_commands: vec!["git status --short".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    preflight_work_item_with_runtime(root, &contract, runtime).expect("preflight");
    checkpoint_work_item(root, id).expect("checkpoint");
}

fn run_prepared_start_status_fixture(
    root: &Path,
    id: &str,
    schedule: &dyn Fn(&Path),
) -> Result<serde_json::Value, ObserverError> {
    let options = WorkItemStartOptions {
        authority: "authorized".into(),
        ..Default::default()
    };
    let request = super::super::WorkItemStartDeclaration {
        work_item_id: id,
        intent: "complete the prepared start",
        goal: "preserve the committed checkpoint",
        scope: &["src/**".into()],
        options: &options,
        sources: &[],
        prepare: true,
    };
    start_work_item_with_preparation_and_cleanup_discovery(
        root,
        &request,
        &publication_runtime(),
        None,
        schedule,
    )
}

#[test]
fn prepared_start_preserves_committed_checkpoint_when_status_is_unavailable() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-PREPARED-STATUS-FAULT";
    let scheduled = std::cell::Cell::new(0);
    PREPARED_START_STATUS_FAULT.set(true);
    let response = run_prepared_start_status_fixture(root, id, &|_| {
        scheduled.set(scheduled.get() + 1);
    });
    let summary =
        read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json"))).unwrap();
    assert_eq!(summary["state"], "checkpointed");
    assert_eq!(summary["checkpointCount"], 1);
    let response = response.expect("already committed checkpoint must not be reported as failed");
    assert_eq!(response["state"], "checkpointed");
    assert_eq!(response["checkpoint"]["workItemId"], id);
    assert_eq!(response["checkpoint"]["state"], "checkpointed");
    assert_eq!(response["checkpoint"]["timestamp"], summary["checkpointAt"]);
    assert!(
        response["continuation"].is_null(),
        "must not offer redispatch"
    );
    assert_eq!(response["statusRefresh"]["state"], "unavailable");
    assert_eq!(response["statusRefresh"]["action"], "refresh_status");
    assert_eq!(
        response["statusRefresh"]["cli"]["argv"],
        serde_json::json!(["work-item", "status", "--repo", root, "--id", id, "--json"])
    );
    assert_eq!(response["statusRefresh"]["mcp"]["tool"], "work_item_status");
    assert_eq!(
        response["statusRefresh"]["mcp"]["arguments"]["workItemId"],
        id
    );
    assert!(response["preflight"]["actionAdmission"].is_null());
    assert_eq!(
        response["nextActions"],
        serde_json::json!(["refresh_status"])
    );
    assert_eq!(scheduled.get(), 1);
    assert_eq!(
        observe_prepared_checkpoint_status(root, id, &publication_runtime())
            .unwrap()
            .lifecycle_phase,
        "checkpointed"
    );
    assert_eq!(
        read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json"))).unwrap()["checkpointCount"],
        1
    );
}

#[test]
fn prepared_start_with_readable_status_preserves_normal_admission() {
    let directory = repository();
    let id = "WI-PREPARED-STATUS-NORMAL";
    let scheduled = std::cell::Cell::new(0);
    let response = run_prepared_start_status_fixture(directory.path(), id, &|_| {
        scheduled.set(scheduled.get() + 1);
    })
    .unwrap();
    assert_eq!(response["state"], "checkpointed");
    assert_eq!(response["checkpoint"]["state"], "checkpointed");
    assert_eq!(
        response["preflight"]["actionAdmission"]["lifecyclePhase"],
        "checkpointed"
    );
    assert_eq!(
        response["nextActions"],
        serde_json::json!(["implement_within_contract_scope", "verify"])
    );
    assert!(response.get("statusRefresh").is_none());
    assert_eq!(scheduled.get(), 1);
}

fn recovery_successor_request(
    root: &Path,
    predecessor: &str,
    successor: &str,
    runtime: &RuntimeContext,
) -> serde_json::Value {
    let active = root.join(".ai/work-items/active");
    let predecessor_contract = active.join(format!("{predecessor}.contract.json"));
    let predecessor_summary = active.join(format!("{predecessor}.summary.json"));
    let mut request = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": predecessor,
        "predecessorWorkItemId": predecessor,
        "successorWorkItemId": successor,
        "repositoryId": repository_id(root),
        "predecessorContractDigest": contract_digest(&predecessor_contract).unwrap(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&read_json(&predecessor_summary).unwrap()).unwrap(),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": "human:fixture",
        "authoritySource": "repository-local",
        "reason": "prepare the same requested successor",
        "decidedAt": now(),
        "resumeCondition": "both successor records are present",
        "evidenceRefs": [],
        "policyRefs": []
    });
    let outcome = active.join(format!("{predecessor}.outcome.json"));
    if outcome.is_file() {
        request["predecessorOutcomeDigest"] = serde_json::json!(
            cockpit_protocol::digest_json(&read_json(&outcome).unwrap()).unwrap()
        );
    }
    let events = active.join(format!("{predecessor}.events.jsonl"));
    if events.is_file() {
        request["predecessorEventsDigest"] =
            serde_json::json!(Digest::sha256_bytes(&fs::read(events).unwrap()));
    }
    request
}

#[test]
fn successor_replay_recovers_an_early_receipt_without_false_success() {
    let directory = repository();
    let root = directory.path();
    let runtime = publication_runtime();
    let predecessor = "WI-SUCCESSOR-PREDECESSOR";
    let successor = "WI-SUCCESSOR-RECOVERED";
    prepare_publication(root, predecessor, &runtime);
    let active = root.join(".ai/work-items/active");
    let request = recovery_successor_request(root, predecessor, successor, &runtime);
    let mut alias = request.clone();
    alias["successorWorkItemId"] = serde_json::json!(predecessor.to_ascii_lowercase());
    let refusal = record_recovery_decision(root, predecessor, &alias, &runtime).unwrap_err();
    assert!(
        refusal.to_string().contains("successor_identity_invalid"),
        "{refusal}"
    );
    let receipt_path = root.join(format!(".ai/decisions/{predecessor}.recovery.json"));
    let archive = root.join(format!(".ai/work-items/archive/{successor}.archive.json"));
    fs::write(&archive, b"protected prior archive").unwrap();
    let refusal = record_recovery_decision(root, predecessor, &request, &runtime).unwrap_err();
    assert!(
        refusal
            .to_string()
            .contains("successor_projection_conflict"),
        "{refusal}"
    );
    assert_eq!(fs::read(&archive).unwrap(), b"protected prior archive");
    assert!(!receipt_path.exists());
    fs::remove_file(archive).unwrap();
    atomic_json(&receipt_path, &request).unwrap();
    let original = fs::read(&receipt_path).unwrap();
    let recorded = record_recovery_decision(root, predecessor, &request, &runtime).unwrap();
    assert_eq!(recorded, request);
    for suffix in ["contract", "summary"] {
        let artifact = active.join(format!("{successor}.{suffix}.json"));
        assert!(
            artifact.is_file(),
            "a success receipt without the successor {suffix} is not completion"
        );
        let value = read_json(&artifact).unwrap();
        assert_eq!(value["predecessorWorkItemId"], predecessor);
        assert_eq!(
            value["predecessorContractDigest"],
            request["predecessorContractDigest"]
        );
        assert_eq!(
            value["recoveryDecisionPath"],
            format!(".ai/decisions/{predecessor}.recovery.json")
        );
    }
    assert_eq!(fs::read(&receipt_path).unwrap(), original);
}

#[test]
fn successor_publication_process_exit_and_resubmission() {
    use std::process::Stdio;
    const PREDECESSOR: &str = "WI-SUCCESSOR-PRIOR";
    const SUCCESSOR: &str = "WI-SUCCESSOR-NEXT";
    const CHILD: &str = "COCKPIT_TEST_SUCCESSOR_DECISION_CUT";
    let runtime = publication_runtime();
    if let Ok(cut) = std::env::var(CHILD) {
        let root = std::env::current_dir().unwrap();
        let request = serde_json::from_reader(std::io::stdin()).unwrap();
        EXIT_AT_SUCCESSOR_WRITE.set(Some(match cut.as_str() {
            "prepared" => SuccessorWritePoint::Prepared,
            "contract" | "existing" | "changed" => SuccessorWritePoint::Contract,
            "summary" => SuccessorWritePoint::Summary,
            "receipt" => SuccessorWritePoint::Receipt,
            _ => panic!("unexpected cut"),
        }));
        record_recovery_decision(&root, PREDECESSOR, &request, &runtime).unwrap();
        panic!("writer returned past the cut");
    }
    for cut in [
        "prepared", "contract", "summary", "receipt", "existing", "changed",
    ] {
        let directory = repository();
        let root = directory.path().canonicalize().unwrap();
        prepare_publication(&root, PREDECESSOR, &runtime);
        let mut request = recovery_successor_request(&root, PREDECESSOR, SUCCESSOR, &runtime);
        if matches!(cut, "existing" | "changed") {
            start_work_item_with_options(
                &root,
                SUCCESSOR,
                "bind the existing successor",
                "preserve its original state",
                &["docs/**".into()],
                &WorkItemStartOptions {
                    authority: "authorized".into(),
                    ..Default::default()
                },
            )
            .unwrap();
            request["successorBindingMode"] = serde_json::json!("existing_active_successor");
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lifecycle::recovery_retry_consumption_tests::successor_publication_process_exit_and_resubmission"])
            .current_dir(&root)
            .env(CHILD, cut)
            .stdin(Stdio::piped())
            .spawn().unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &request).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(75), "cut {cut}");
        let intent = successor_intent_path(&root, PREDECESSOR).unwrap();
        assert!(intent.is_file());
        let receipt = root.join(format!(".ai/decisions/{PREDECESSOR}.recovery.json"));
        assert_eq!(receipt.exists(), cut == "receipt", "cut {cut}");
        let active = root.join(".ai/work-items/active");
        let contract = active.join(format!("{SUCCESSOR}.contract.json"));
        let summary = active.join(format!("{SUCCESSOR}.summary.json"));
        if cut == "changed" {
            let mut changed = read_json(&summary).unwrap();
            changed["preflightState"] = serde_json::json!("foreign_change");
            atomic_json(&summary, &changed).unwrap();
            let untouched = fs::read(&summary).unwrap();
            let protected_contract = fs::read(&contract).unwrap();
            let refused =
                record_recovery_decision(&root, PREDECESSOR, &request, &runtime).unwrap_err();
            assert!(
                refused
                    .to_string()
                    .contains("successor_projection_conflict"),
                "{refused}"
            );
            assert_eq!(fs::read(&summary).unwrap(), untouched);
            assert_eq!(fs::read(&contract).unwrap(), protected_contract);
            assert!(!receipt.exists());
            continue;
        }
        if cut != "receipt" {
            let mut conflicting = request.clone();
            conflicting["reason"] =
                serde_json::json!("a different recovery must not take over an interrupted one");
            let refused =
                record_recovery_decision(&root, PREDECESSOR, &conflicting, &runtime).unwrap_err();
            assert!(
                refused
                    .to_string()
                    .contains("successor_transaction_pending"),
                "{refused}"
            );
            assert!(!receipt.exists());
        }
        let completed = record_recovery_decision(&root, PREDECESSOR, &request, &runtime).unwrap();
        assert_eq!(completed, request);
        assert!(!intent.exists());
        assert_eq!(read_json(&receipt).unwrap(), request);
        let relative = format!(".ai/decisions/{PREDECESSOR}.recovery.json");
        for member in [&contract, &summary] {
            let value = read_json(member).unwrap();
            assert_eq!(value["predecessorWorkItemId"], PREDECESSOR);
            assert_eq!(
                value["predecessorContractDigest"],
                request["predecessorContractDigest"]
            );
            assert_eq!(value["recoveryDecisionPath"], relative);
        }
        assert_eq!(
            record_recovery_decision(&root, PREDECESSOR, &request, &runtime).unwrap(),
            request
        );
    }
}

fn publication_receipt(
    root: &Path,
    id: &str,
    runtime: &RuntimeContext,
) -> (serde_json::Value, RepositorySnapshot) {
    let run =
        crate::declared_verification_fixture::run_declared_verification(root, id, runtime, None);
    let mut receipt = serde_json::to_value(&run.receipt).expect("receipt");
    receipt["runtimeVersion"] = runtime.runtime_version.clone().into();
    receipt["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    (receipt, run.final_snapshot)
}

#[test]
fn first_verification_decides_before_publishing_its_receipt() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-FIRST-PUBLICATION";
    let runtime = publication_runtime();
    prepare_publication(root, id, &runtime);
    let (receipt, snapshot) = publication_receipt(root, id, &runtime);
    BEFORE_VERIFICATION_PUBLICATION.set(Some(|path, decision| {
        assert!(!path.try_exists().expect("evidence path"));
        assert_eq!(decision.state, DecisionState::Green, "{decision:?}");
    }));
    let evidence =
        record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot).expect("record");
    assert!(BEFORE_VERIFICATION_PUBLICATION.take().is_none());
    let path = root.join(format!(".ai/evidence/{id}.verification.json"));
    assert_eq!(read_json(&path).expect("committed evidence"), evidence);
}

#[cfg(target_os = "linux")]
fn publication_dependencies(
    root: &Path,
    provider: &str,
    runtime: &RuntimeContext,
) -> crate::CoordinationStore {
    use cockpit_protocol::{
        CollaborationDeclaration, ConsumedOutcome, OutcomeStage, ProvidedOutcome,
        RuntimeCapabilityBinding, WorktreeRegistration,
    };
    let consumer = "WI-PUBLICATION-CONSUMER";
    start_work_item_with_options(
        root,
        consumer,
        "consume a local result",
        "observe the provider",
        &["docs/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let git = cockpit_git::GitRepository::discover(root).unwrap();
    let topology = git.topology().unwrap();
    let head = topology.head.unwrap();
    let binding = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
    };
    let store = crate::CoordinationStore::open(&git, binding.clone()).unwrap();
    let provided = ProvidedOutcome {
        outcome_id: "checked".into(),
        interface_contract: "result".into(),
        behavior_contract: "local check".into(),
        published_head: head.clone(),
        stage: OutcomeStage::ComposableHead,
        evidence_refs: vec![format!(".ai/evidence/{provider}.verification.json")],
    };
    let consumed = ConsumedOutcome {
        provider_work_item_id: provider.into(),
        outcome_id: "checked".into(),
        minimum_stage: OutcomeStage::ComposableHead,
        verification_required: true,
    };
    for (id, declaration) in [
        (
            provider,
            CollaborationDeclaration {
                provided_outcomes: vec![provided],
                ..Default::default()
            },
        ),
        (
            consumer,
            CollaborationDeclaration {
                consumed_outcomes: vec![consumed],
                ..Default::default()
            },
        ),
    ] {
        let document =
            read_json(&root.join(format!(".ai/work-items/active/{id}.contract.json"))).unwrap();
        store
            .register(WorktreeRegistration {
                schema_version: 1,
                repository_id: crate::repository_id(root),
                work_item_id: id.into(),
                contract_digest: cockpit_protocol::digest_json(&document).unwrap(),
                worktree_path: topology.repository_root.to_str().unwrap().into(),
                branch: topology.branch.clone().unwrap(),
                head: head.clone(),
                generation: 1,
                declaration,
                runtime: binding.clone(),
                environment: None,
            })
            .unwrap();
    }
    store
}

#[cfg(target_os = "linux")]
#[test]
fn process_exit_selects_only_committed_verification_outcomes() {
    const ID: &str = "WI-PUBLICATION-EXIT";
    const CHILD: &str = "COCKPIT_TEST_VERIFICATION_PUBLICATION_CUT";
    let runtime = publication_runtime();
    if let Some(cut) = std::env::var_os(CHILD) {
        let root = std::env::current_dir().unwrap();
        let runtime = if let Some(cli) = std::env::var_os("COCKPIT_TEST_PUBLICATION_INSPECT_CLI") {
            let inspected = Command::new(cli)
                .args(["inspect", "--repo", ".", "--json"])
                .output()
                .unwrap();
            assert!(inspected.status.success());
            serde_json::from_slice(&inspected.stdout).unwrap()
        } else {
            runtime
        };
        let (receipt, snapshot) = publication_receipt(&root, ID, &runtime);
        if let Some(directory) = std::env::var_os(PUBLICATION_BASELINE) {
            write_publication_baseline(&root, ID, &runtime, Path::new(&directory));
        }
        let point = match cut.to_str().unwrap() {
            "prepared" => PublicationPoint::Prepared,
            "evidence" => {
                LEGACY_PUBLICATION_FIXTURE.set(true);
                PublicationPoint::Evidence
            }
            "before-fence" => PublicationPoint::BeforeFence,
            "after-fence" => PublicationPoint::AfterFence,
            "partial" => PublicationPoint::Evidence,
            "report" => PublicationPoint::Report,
            "projected" => PublicationPoint::Projected,
            "selected" => PublicationPoint::Selected,
            "committed" => PublicationPoint::Committed,
            _ => panic!("unknown cut"),
        };
        EXIT_AT_PUBLICATION.set(Some(point));
        record_verification_with_runtime(&root, ID, &receipt, &runtime, &snapshot).unwrap();
        panic!("record returned past the cut");
    }
    for cut in ["prepared", "evidence", "committed"] {
        let dir = repository();
        let root = dir.path();
        prepare_publication(root, ID, &runtime);
        let read = || crate::outcome_render_input_with_runtime(root, ID, &runtime);
        let summary = root.join(format!(".ai/work-items/active/{ID}.summary.json"));
        let baseline = exit_record_process(root, cut);
        let before = baseline.outcome();
        let original_summary = baseline.record("summary.json");
        let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
        assert_eq!(evidence.try_exists().unwrap(), cut != "prepared");
        if cut != "committed" {
            assert_eq!(fs::read(&summary).unwrap(), original_summary);
        }
        let status = work_item_status_snapshot_with_runtime(root, ID, &runtime);
        let contract =
            read_contract(&root.join(format!(".ai/work-items/active/{ID}.contract.json"))).unwrap();
        let snapshot = cockpit_git::GitRepository::discover(root)
            .unwrap()
            .snapshot()
            .unwrap();
        let decision = crate::governance_decision_for_contract_with_runtime(
            root, &contract, &snapshot, &runtime,
        );
        let direct_evidence =
            crate::evidence_state_for_contract_with_runtime(root, &contract, &snapshot, &runtime);
        let index = crate::work_item_status_index_with_runtime(root, &runtime).unwrap();
        let entry = index
            .items
            .iter()
            .find(|item| item.work_item_id == ID)
            .unwrap();
        if cut == "evidence" {
            let code = "verification_publication_incomplete";
            eprintln!(
                "status={:?}, governance={:?}, evidence={direct_evidence:?}",
                status.as_ref().map(|s| &s.evidence_freshness.state),
                decision.as_ref().map(|d| &d.state)
            );
            assert!(status.unwrap_err().to_string().contains(code));
            assert!(decision.unwrap_err().to_string().contains(code));
            assert!(direct_evidence.unwrap_err().to_string().contains(code));
            assert!(entry.status.is_none() && entry.diagnostics.iter().any(|d| d.contains(code)));
        } else if cut == "committed" {
            assert_eq!(status.unwrap().evidence_freshness.state, "fresh");
            assert_eq!(entry.status.as_ref().unwrap().verification, "verified");
            assert_eq!(decision.unwrap().state, DecisionState::Green);
            assert_eq!(direct_evidence.unwrap(), EvidenceState::Complete);
        } else {
            assert_eq!(status.unwrap().evidence_freshness.state, "missing");
        }
        match cut {
            "prepared" => assert_eq!(read().unwrap().outcome, before),
            "evidence" => {
                for error in [
                    read().unwrap_err(),
                    outcome_v2_with_runtime(root, ID, &runtime).unwrap_err(),
                ] {
                    assert!(
                        error
                            .to_string()
                            .contains("verification_publication_incomplete"),
                        "{error}"
                    );
                }
                assert!(
                    matches!(acquire_lifecycle_lock(root, ID), Err(ObserverError::State { message, .. }) if message == "verification_publication_incomplete")
                );
            }
            _ => {
                let after = read().unwrap();
                assert_ne!(before.state, after.outcome.state);
                assert_eq!(
                    after.outcome.state,
                    cockpit_protocol::OutcomeState::Verified
                );
                assert_eq!(
                    read_json(&summary).unwrap()["verification"][0]["result"],
                    "passed"
                );
                assert!(after.assembly.is_some());
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn interrupted_first_verification_recovers_at_the_normal_entry() {
    let id = "WI-PUBLICATION-EXIT";
    let dir = repository();
    let root = dir.path();
    let runtime = publication_runtime();
    prepare_publication(root, id, &runtime);
    let baseline = exit_record_process(root, "partial");
    let recovered = crate::outcome_render_input_with_runtime(root, id, &runtime).unwrap();
    assert_eq!(recovered.outcome, baseline.outcome());
    let (receipt, snapshot) = publication_receipt(root, id, &runtime);
    record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot).unwrap();
    assert_eq!(
        work_item_status_snapshot_with_runtime(root, id, &runtime)
            .unwrap()
            .verification,
        "verified"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn unfenced_verification_records_stay_out_of_git_inventory() {
    let id = "WI-PUBLICATION-EXIT";
    let runtime = publication_runtime();
    for cut in ["before-fence", "partial", "after-fence"] {
        let dir = repository();
        let root = dir.path();
        prepare_publication(root, id, &runtime);
        exit_record_process(root, cut);
        assert_eq!(
            root.join(format!(".ai/locks/{id}.verification-pending"))
                .exists(),
            cut == "partial"
        );
        assert!(
            root.join(format!(
                ".ai/evidence/.cockpit-transactions/.{id}.verification-previous"
            ))
            .is_file()
        );
        fs::write(root.join("ordinary-change.txt"), b"ordinary change").unwrap();
        let git = cockpit_git::GitRepository::discover(root).unwrap();
        for paths in [
            git.snapshot().unwrap().changed_paths,
            git.source_snapshot_bounded(1048576).unwrap().changed_paths,
        ] {
            assert!(paths.iter().any(|path| path == "ordinary-change.txt"));
            assert!(
                !paths
                    .iter()
                    .any(|path| path.contains(".cockpit-transactions")
                        || path.ends_with(".verification-pending")
                        || path.contains(&format!(".{id}.verification-")))
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn interrupted_report_set_selects_one_complete_generation() {
    let id = "WI-PUBLICATION-EXIT";
    let runtime = publication_runtime();
    for cut in [
        "report",
        "projected",
        "selected",
        "committed",
        "prepared",
        "partial",
    ] {
        let dir = repository();
        let root = dir.path();
        prepare_publication(root, id, &runtime);
        let (verified, snapshot) = publication_receipt(root, id, &runtime);
        record_verification_with_runtime(root, id, &verified, &runtime, &snapshot).unwrap();
        finish_work_item_with_runtime(root, id, &runtime).unwrap();
        let request = ordinary_retry_request(root, id, &runtime);
        record_recovery_decision(root, id, &request, &runtime).unwrap();
        let files = || {
            let active = root.join(".ai/work-items/active");
            [
                root.join(format!(".ai/evidence/{id}.verification.json")),
                active.join(format!("{id}.summary.json")),
                active.join(format!("{id}.outcome.json")),
                active.join(format!("{id}.task-report.json")),
                active.join(format!("{id}.task-report.md")),
            ]
            .map(|path| fs::read(path).unwrap())
        };
        let baseline = exit_record_process(root, cut);
        let old = [
            "verification.json",
            "summary.json",
            "outcome.json",
            "task-report.json",
            "task-report.md",
        ]
        .map(|record| baseline.record(record));
        let physical = files();
        let changed = physical
            .iter()
            .zip(&old)
            .map(|(a, b)| a != b)
            .collect::<Vec<_>>();
        eprintln!(
            "cut={cut} physical changes [evidence, summary, outcome, report, markdown]={changed:?}"
        );
        if cut == "report" {
            assert!(changed[0] && changed[1] && changed[3]);
            assert!(!changed[2] && !changed[4]);
        }
        let _ = crate::outcome_render_input_with_runtime(root, id, &runtime).unwrap();
        if matches!(cut, "selected" | "committed") {
            assert_eq!(files(), physical);
            assert!(changed.iter().all(|item| *item));
        } else {
            assert_eq!(files(), old);
            let (receipt, snapshot) = publication_receipt(root, id, &runtime);
            record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot).unwrap();
        }
        let status = work_item_status_snapshot_with_runtime(root, id, &runtime).unwrap();
        assert_eq!(status.verification, "verified");
        let image = files();
        let value = |i: usize| serde_json::from_slice::<serde_json::Value>(&image[i]).unwrap();
        assert_eq!(
            value(1)["recoveryRetryConsumed"]["decisionDigest"],
            serde_json::json!(cockpit_protocol::digest_json(&request).unwrap())
        );
        assert_eq!(
            value(2)["taskReportDigest"],
            serde_json::json!(Digest::sha256_bytes(&image[3]))
        );
        assert_eq!(
            value(2)["taskReportMarkdownDigest"],
            serde_json::json!(Digest::sha256_bytes(&image[4]))
        );
        assert_eq!(
            value(2)["evidenceDigest"],
            serde_json::json!(cockpit_protocol::digest_json(&value(0)).unwrap())
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn exact_receipt_replay_recovers_after_process_exit() {
    use std::process::Stdio;
    const ID: &str = "WI-PUBLICATION-REPLAY";
    const CHILD: &str = "COCKPIT_TEST_EXACT_RECEIPT_CUT";
    let runtime = publication_runtime();
    if let Ok(cut) = std::env::var(CHILD) {
        let root = std::env::current_dir().unwrap();
        let receipt: serde_json::Value = serde_json::from_reader(std::io::stdin()).unwrap();
        let snapshot = cockpit_git::GitRepository::discover(&root)
            .unwrap()
            .snapshot()
            .unwrap();
        EXIT_AT_PUBLICATION.set(Some(match cut.as_str() {
            "prepared" => PublicationPoint::Prepared,
            "staged" => PublicationPoint::FileStaged,
            "committed" => PublicationPoint::FileCommitted,
            _ => panic!("unexpected cut"),
        }));
        record_verification_with_runtime(&root, ID, &receipt, &runtime, &snapshot).unwrap();
        panic!("process continued past publication");
    }
    for cut in ["prepared", "staged", "committed"] {
        let directory = repository();
        let root = directory.path();
        prepare_publication(root, ID, &runtime);
        let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
        let evidence =
            record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
        let active = root.join(".ai/work-items/active");
        let summary = active.join(format!("{ID}.summary.json"));
        let canonical = root.join(format!(".ai/evidence/{ID}.verification.json"));
        let old_files = || {
            let mut files = vec![Some(fs::read(&canonical).unwrap())];
            for suffix in [
                "outcome.json",
                "task-report.json",
                "task-report.md",
                "events.jsonl",
            ] {
                let path = active.join(format!("{ID}.{suffix}"));
                files.push(match fs::read(path) {
                    Ok(bytes) => Some(bytes),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => panic!("{e}"),
                });
            }
            files
        };
        let before = old_files();
        let old_summary = fs::read(&summary).unwrap();
        let observed_changes = cockpit_git::GitRepository::discover(root)
            .unwrap()
            .snapshot()
            .unwrap()
            .changed_paths;
        let old_time = read_json(&summary).unwrap()["preflightAt"]
            .as_str()
            .unwrap()
            .to_owned();
        while now() == old_time {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lifecycle::recovery_retry_consumption_tests::exact_receipt_replay_recovers_after_process_exit"])
            .env(CHILD, cut).current_dir(root).stdin(Stdio::piped()).spawn().unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &receipt).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(73));
        assert!(
            old_files() == before,
            "{cut}: canonical evidence or projections changed"
        );
        let current = fs::read(&summary).unwrap();
        assert_eq!(current == old_summary, cut != "committed");
        if cut == "committed" {
            let mut expected: serde_json::Value = serde_json::from_slice(&old_summary).unwrap();
            let published = read_json(&summary).unwrap();
            assert_ne!(published["preflightAt"], old_time);
            expected["preflightAt"] = published["preflightAt"].clone();
            expected["changedPaths"] = serde_json::json!(observed_changes);
            assert_eq!(published, expected);
        }
        let stage = active
            .join(".cockpit-transactions")
            .join(format!(".{ID}.summary.json.stage"));
        assert_eq!(stage.try_exists().unwrap(), cut == "staged");
        let status = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
        assert_eq!(status.evidence_freshness.state, "fresh");
        assert_eq!(status.verification, "verified");
        let retried =
            record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
        assert_eq!(retried, evidence);
        assert!(!stage.try_exists().unwrap());
        assert_eq!(old_files(), before);
        let (fresh, next_snapshot) = publication_receipt(root, ID, &runtime);
        assert_ne!(receipt, fresh);
        let new =
            record_verification_with_runtime(root, ID, &fresh, &runtime, &next_snapshot).unwrap();
        assert_eq!(read_json(&canonical).unwrap(), new);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn fresh_receipt_with_unchanged_summary_recovers_after_process_exit() {
    use std::process::Stdio;
    const ID: &str = "WI-PUBLICATION-FRESH";
    const CHILD: &str = "COCKPIT_TEST_FRESH_RECEIPT_CUT";
    let runtime = publication_runtime();
    if let Ok(cut) = std::env::var(CHILD) {
        let root = std::env::current_dir().unwrap();
        let input: serde_json::Value = serde_json::from_reader(std::io::stdin()).unwrap();
        let snapshot = cockpit_git::GitRepository::discover(&root)
            .unwrap()
            .snapshot()
            .unwrap();
        EXIT_AT_PUBLICATION.set(Some(match cut.as_str() {
            "staged" => PublicationPoint::FileStaged,
            "committed" => PublicationPoint::FileCommitted,
            _ => panic!("unexpected cut"),
        }));
        record_verification_with_runtime(&root, ID, &input, &runtime, &snapshot).unwrap();
        return;
    }
    for cut in ["staged", "committed"] {
        let mut observed = false;
        for _ in 0..3 {
            let directory = repository();
            let root = directory.path();
            prepare_publication(root, ID, &runtime);
            let (first, initial) = publication_receipt(root, ID, &runtime);
            let original =
                record_verification_with_runtime(root, ID, &first, &runtime, &initial).unwrap();
            let (second, current) = publication_receipt(root, ID, &runtime);
            assert_ne!(first, second);
            let mut bound = second.clone();
            bound["workItemId"] = ID.into();
            let summary = root.join(format!(".ai/work-items/active/{ID}.summary.json"));
            let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
            let stage = evidence
                .parent()
                .unwrap()
                .join(".cockpit-transactions")
                .join(format!(".{ID}.verification.json.stage"));
            while chrono::Utc::now().timestamp_subsec_millis() > 75 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            record_verification_with_runtime(root, ID, &first, &runtime, &current).unwrap();
            let previous = fs::read(&summary).unwrap();
            let primed = read_json(&summary).unwrap()["preflightAt"].clone();
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact","lifecycle::recovery_retry_consumption_tests::fresh_receipt_with_unchanged_summary_recovers_after_process_exit"])
                .env(CHILD,cut).current_dir(root).stdin(Stdio::piped()).spawn().unwrap();
            serde_json::to_writer(child.stdin.take().unwrap(), &second).unwrap();
            let code = child.wait().unwrap().code();
            if code == Some(0) && primed != now() {
                continue;
            }
            assert_eq!(code, Some(73), "{cut}");
            assert_eq!(previous, fs::read(&summary).unwrap());
            assert_eq!(stage.try_exists().unwrap(), cut == "staged");
            let raw = read_json(&evidence).unwrap();
            if cut == "staged" {
                assert_eq!(raw, original);
            } else {
                assert_ne!(raw["receiptDigest"], original["receiptDigest"]);
                assert_eq!(raw["receipt"], bound);
            }
            assert_eq!(
                work_item_status_snapshot_with_runtime(root, ID, &runtime)
                    .unwrap()
                    .verification,
                "verified"
            );
            let completed =
                record_verification_with_runtime(root, ID, &second, &runtime, &current).unwrap();
            assert_eq!(completed["receipt"], bound);
            assert_eq!(completed, read_json(&evidence).unwrap());
            assert!(!stage.try_exists().unwrap());
            eprintln!(
                "fresh verification {cut}: child=73, prior Summary bytes retained, normal retry recorded receipt"
            );
            observed = true;
            break;
        }
        assert!(
            observed,
            "{cut}: no single-file publication observed in three real clock windows"
        );
    }
}

#[test]
fn ordinary_finish_refuses_every_changed_inspected_predecessor_without_adoption() {
    use super::super::lifecycle_lock_guard::ordinary_finish::{self, Observation};
    const ID: &str = "WI-FINISH-CHANGING-PREDECESSOR";
    let runtime = publication_runtime();
    let directory = repository();
    let root = directory.path();
    prepare_publication(root, ID, &runtime);
    let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
    record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
    let active = root.join(".ai/work-items/active");
    let paths = [
        "task-report.json",
        "task-report.md",
        "outcome.json",
        "events.jsonl",
        "summary.json",
    ]
    .map(|name| active.join(format!("{ID}.{name}")));
    let capture = || {
        paths
            .each_ref()
            .map(|path| snapshot_finish_artifact(path).unwrap())
    };
    let before = capture();
    for (index, path) in paths.iter().enumerate() {
        let changed = path.clone();
        let replacement = if let Some(bytes) = &before[index] {
            [bytes.as_slice(), b"\n"].concat()
        } else {
            b"new competing prior bytes".to_vec()
        };
        let bytes = replacement.clone();
        ordinary_finish::BEFORE_PLAN_OBSERVATION.with(|hook| {
            hook.replace(Some(Box::new(move || fs::write(changed, bytes).unwrap())));
        });
        let error = finish_work_item_with_runtime(root, ID, &runtime).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("ordinary_finish_predecessor_changed"),
            "{error}"
        );
        let mut expected = before.clone();
        expected[index] = Some(replacement);
        assert_eq!(
            capture(),
            expected,
            "finish wrote after slot {index} changed"
        );
        assert!(matches!(
            ordinary_finish::observe(&root.canonicalize().unwrap(), ID, Some(&runtime)).unwrap(),
            Observation::Absent
        ));
        match &before[index] {
            Some(original) => fs::write(path, original).unwrap(),
            None => fs::remove_file(path).unwrap(),
        }
    }
    assert_eq!(capture(), before);
    assert_eq!(
        finish_work_item_with_runtime(root, ID, &runtime)
            .unwrap()
            .state,
        "finish_ready"
    );
}

#[test]
fn ordinary_finish_recovers_late_process_exit_and_retires_before_replacement() {
    const CHILD: &str = "COCKPIT_TEST_ORDINARY_FINISH_LATE_EXIT";
    const ID: &str = "WI-FINISH-LATE-PUBLICATION";
    let runtime = publication_runtime();
    if std::env::var_os(CHILD).is_some() {
        let root = std::env::current_dir().unwrap();
        super::super::lifecycle_lock_guard::ordinary_finish::EXIT_BEFORE_SUMMARY
            .with(|value| value.set(true));
        finish_work_item_with_runtime(&root, ID, &runtime).unwrap();
        panic!("child continued past the finish publication boundary");
    }
    let directory = repository();
    let root = directory.path();
    prepare_publication(root, ID, &runtime);
    let (receipt, source) = publication_receipt(root, ID, &runtime);
    record_verification_with_runtime(root, ID, &receipt, &runtime, &source).unwrap();
    let active = root.join(".ai/work-items/active");
    let file = |suffix: &str| active.join(format!("{ID}.{suffix}"));
    let summary = file("summary.json");
    let baseline = fs::read(&summary).unwrap();
    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lifecycle::recovery_retry_consumption_tests::ordinary_finish_recovers_late_process_exit_and_retires_before_replacement"])
        .env(CHILD, "1").current_dir(root).status().unwrap();
    assert_eq!(result.code(), Some(74));
    assert_eq!(fs::read(&summary).unwrap(), baseline);
    let events = file("events.jsonl");
    let outcome = file("outcome.json");
    let frozen_events = fs::read(&events).unwrap();
    let frozen_outcome = fs::read(&outcome).unwrap();
    let occurred = read_json(&outcome).unwrap()["createdAt"]
        .as_str()
        .unwrap()
        .to_owned();
    let pending = super::super::outcome_v2_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(pending.state, OutcomeState::Partial);
    assert_eq!(pending.decision_state, Some(DecisionState::Yellow));
    assert!(pending.task_outcome_report.is_none());
    let displayed = super::super::outcome_render_input_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(displayed.outcome.state, OutcomeState::Partial);
    assert_eq!(displayed.lifecycle_status, "checkpointed");
    assert!(displayed.legacy_outcome.is_none());
    let status = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(status.verification, "verified");
    assert_eq!(status.completion_domains["workResult"], "pending");
    assert_ne!(status.lifecycle_phase, "finish_ready");
    assert!(
        status.safe_actions.iter().any(|action| action == "finish"),
        "{status:?}"
    );
    assert!(
        !status
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "{status:?}"
    );
    let error = record_verification_with_runtime(root, ID, &receipt, &runtime, &source)
        .expect_err("competing verification record must stop before publication");
    assert!(
        error
            .to_string()
            .contains("ordinary_finish_publication_pending"),
        "{error}"
    );
    let finish = finish_work_item_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(finish.timestamp, occurred);
    assert_eq!(fs::read(&events).unwrap(), frozen_events);
    assert_eq!(fs::read(&outcome).unwrap(), frozen_outcome);
    let replay = finish_work_item_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(replay, finish);
    assert_eq!(fs::read(&events).unwrap(), frozen_events);

    let plan_path = root.join(format!(
        ".ai/locks/.cockpit-transactions/.{ID}.ordinary-finish.json"
    ));
    let plan_bytes = fs::read(&plan_path).unwrap();
    let summary_bytes = fs::read(&summary).unwrap();
    fs::write(&plan_path, b"synthetic malformed finish intent").unwrap();
    let malformed = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(malformed.lifecycle_phase, "unknown");
    assert_eq!(malformed.governance_state, "red");
    assert_eq!(malformed.verification, "verified");
    assert_eq!(malformed.completion_domains["verification"], "verified");
    assert_eq!(malformed.completion_domains["workResult"], "unknown");
    assert!(malformed.blocking);
    assert!(!malformed.safe_actions.iter().any(|action| matches!(
        action.as_str(),
        "archive_when_reviewed" | "finish" | "run_verification"
    )));
    assert_eq!(fs::read(&summary).unwrap(), summary_bytes);
    assert_eq!(
        fs::read(&plan_path).unwrap(),
        b"synthetic malformed finish intent"
    );
    fs::write(&plan_path, plan_bytes).unwrap();

    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/replacement.txt"),
        "new authorized material\n",
    )
    .unwrap();
    for args in [
        vec!["add", "src/replacement.txt"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "replacement",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
    }
    let contract = file("contract.json");
    assert_eq!(
        preflight_work_item_with_runtime(root, &contract, &runtime)
            .unwrap()
            .state,
        DecisionState::Yellow
    );
    let replacement = ordinary_retry_request(root, ID, &runtime);
    record_recovery_decision(root, ID, &replacement, &runtime).unwrap();
    let (receipt, source) = publication_receipt(root, ID, &runtime);
    record_verification_with_runtime(root, ID, &receipt, &runtime, &source).unwrap();
    let finished = finish_work_item_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(finished.state, "finish_ready");
    let all = fs::read_to_string(&events).unwrap();
    assert_eq!(
        all.lines()
            .filter(|line| {
                serde_json::from_str::<serde_json::Value>(line).unwrap()["eventType"] == "completed"
            })
            .count(),
        2
    );
}

#[test]
fn ordinary_finish_changed_owned_pending_is_invalidated_without_replaying_or_moving_evidence() {
    const CUT: &str = "COCKPIT_TEST_INVALIDATED_FINISH_CUT";
    const ID: &str = "WI-INVALIDATED-FINISH";
    const FRESH: &str = "WI-FRESH-AFTER-INVALIDATED";
    let runtime = publication_runtime();
    if let Ok(cut) = std::env::var(CUT) {
        let root = std::env::current_dir().unwrap();
        if cut == "terminal" {
            let error = finish_work_item_with_runtime(&root, ID, &runtime).unwrap_err();
            assert!(
                error.to_string().contains("ordinary_finish_invalidated"),
                "{error}"
            );
            std::process::exit(75);
        }
        super::super::lifecycle_lock_guard::ordinary_finish::EXIT_BEFORE_SUMMARY
            .with(|value| value.set(true));
        finish_work_item_with_runtime(&root, ID, &runtime).unwrap();
        panic!("child continued after the exact finish boundary");
    }
    let directory = repository();
    let root = directory.path();
    prepare_publication(root, ID, &runtime);
    let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
    record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
    let active = root.join(".ai/work-items/active");
    let file = |suffix: &str| active.join(format!("{ID}.{suffix}"));
    let plan = root.join(format!(
        ".ai/locks/.cockpit-transactions/.{ID}.ordinary-finish.json"
    ));
    let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
    let result = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lifecycle::recovery_retry_consumption_tests::ordinary_finish_changed_owned_pending_is_invalidated_without_replaying_or_moving_evidence"])
        .env(CUT, "1").current_dir(root).status().unwrap();
    assert_eq!(result.code(), Some(74));
    let held = tempfile::tempdir().unwrap();
    let old_lock = root.join(format!(".ai/locks/{ID}.lifecycle.lock"));
    let held_lock = held.path().join("original-lock");
    let summary_after_cut = fs::read(file("summary.json")).unwrap();
    let plan_after_cut = fs::read(&plan).unwrap();
    let outcome_after_cut = fs::read(file("outcome.json")).unwrap();
    fs::rename(&old_lock, &held_lock).unwrap();
    let no_pending_lock = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(no_pending_lock.governance_state, "red");
    assert_eq!(no_pending_lock.completion_domains["workResult"], "unknown");
    assert!(no_pending_lock.blocking);
    assert!(!no_pending_lock.safe_actions.iter().any(|action| matches!(
        action.as_str(),
        "finish" | "archive_when_reviewed" | "run_verification"
    )));
    let pending_outcome = super::super::outcome_v2_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(pending_outcome.decision_state, Some(DecisionState::Red));
    assert!(pending_outcome.task_outcome_report.is_none());
    assert!(!old_lock.exists());
    assert_eq!(fs::read(&plan).unwrap(), plan_after_cut);
    assert_eq!(fs::read(file("summary.json")).unwrap(), summary_after_cut);
    assert_eq!(fs::read(file("outcome.json")).unwrap(), outcome_after_cut);
    fs::rename(&held_lock, &old_lock).unwrap();
    fs::write(file("task-report.md"), b"competing predecessor bytes").unwrap();
    let paths = [
        file("summary.json"),
        file("task-report.json"),
        file("task-report.md"),
        file("events.jsonl"),
        file("outcome.json"),
        plan,
        evidence,
    ];
    let retained = || paths.each_ref().map(|path| fs::read(path).unwrap());
    let before = retained();
    let unconfirmed = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(unconfirmed.completion_domains["workResult"], "unknown");
    assert_eq!(unconfirmed.verification, "verified");
    let terminal_process = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "lifecycle::recovery_retry_consumption_tests::ordinary_finish_changed_owned_pending_is_invalidated_without_replaying_or_moving_evidence"])
        .env(CUT, "terminal").current_dir(root).status().unwrap();
    assert_eq!(terminal_process.code(), Some(75));
    let original_only = || {
        fs::read_dir(&active)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".contract.json"))
            .collect::<Vec<_>>()
            == [format!("{ID}.contract.json")]
    };
    assert!(
        original_only(),
        "interrupted terminal publication must not auto-create a successor"
    );
    assert_eq!(retained(), before);
    let terminal = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(terminal.lifecycle_phase, "invalidated");
    assert_eq!(terminal.completion_domains["workResult"], "invalidated");
    assert_eq!(terminal.verification, "verified");
    assert!(terminal.blocking);
    assert!(!terminal.safe_actions.iter().any(|action| {
        matches!(
            action.as_str(),
            "finish" | "archive_when_reviewed" | "run_verification"
        )
    }));
    let outcome = super::super::outcome_v2_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(outcome.decision_state, Some(DecisionState::Red));
    assert_eq!(outcome.state, OutcomeState::Verified);
    assert!(outcome.task_outcome_report.is_none());
    for (language, action) in [
        ("en", "start a fresh Work Item with a new ID"),
        ("zh", "使用新编号按正常流程开始"),
        ("ja", "新しい ID で通常どおり開始"),
    ] {
        for view in [
            super::super::OutcomeRenderView::Summary,
            super::super::OutcomeRenderView::Full,
        ] {
            let handoff =
                super::super::read_work_item_outcome(root, ID, &runtime, language, view, None)
                    .unwrap();
            assert_eq!(handoff.input.lifecycle_status, "invalidated");
            assert!(
                handoff.human_handoff.contains(action),
                "{language}: {}",
                handoff.human_handoff
            );
        }
    }
    let terminal_record = root.join(format!(
        ".ai/locks/.cockpit-transactions/.{ID}.ordinary-finish.invalidated.json"
    ));
    let terminal_bytes = fs::read(&terminal_record).unwrap();
    assert!(
        finish_work_item_with_runtime(root, ID, &runtime)
            .unwrap_err()
            .to_string()
            .contains("ordinary_finish_invalidated")
    );
    assert_eq!(retained(), before);
    assert_eq!(fs::read(&terminal_record).unwrap(), terminal_bytes);
    assert!(original_only(), "re-entry must not auto-create a successor");
    assert!(record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).is_err());

    let preserved_plan = tempfile::tempdir().unwrap();
    let saved_plan = preserved_plan.path().join("original-plan.json");
    fs::rename(&paths[5], &saved_plan).unwrap();
    let retained_without_plan = || {
        paths
            .each_ref()
            .map(|path| snapshot_finish_artifact(path).unwrap())
    };
    let mut unavailable = before.clone().map(Some);
    unavailable[5] = None;
    for marker in [
        terminal_bytes.as_slice(),
        b"synthetic malformed invalidation",
    ] {
        fs::write(&terminal_record, marker).unwrap();
        let status = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
        assert_eq!(status.governance_state, "red");
        assert_eq!(status.completion_domains["workResult"], "unknown");
        assert_eq!(status.verification, "verified");
        assert!(status.blocking);
        assert!(!status.safe_actions.iter().any(|action| matches!(
            action.as_str(),
            "finish" | "archive_when_reviewed" | "run_verification"
        )));
        let outcome = super::super::outcome_v2_with_runtime(root, ID, &runtime).unwrap();
        assert_eq!(outcome.decision_state, Some(DecisionState::Red));
        assert!(outcome.task_outcome_report.is_none());
        assert!(finish_work_item_with_runtime(root, ID, &runtime).is_err());
        assert!(record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).is_err());
        assert_eq!(retained_without_plan(), unavailable);
        assert_eq!(fs::read(&terminal_record).unwrap(), marker);
        assert_eq!(fs::read(&saved_plan).unwrap(), before[5]);
    }
    fs::write(&terminal_record, &terminal_bytes).unwrap();
    let old_lock = root.join(format!(".ai/locks/{ID}.lifecycle.lock"));
    let saved_lock = preserved_plan.path().join("original-lock");
    fs::rename(&old_lock, &saved_lock).unwrap();
    let no_lock = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
    assert_eq!(no_lock.governance_state, "red");
    assert_eq!(no_lock.completion_domains["workResult"], "unknown");
    assert!(no_lock.blocking);
    assert!(!old_lock.exists());
    assert_eq!(retained_without_plan(), unavailable);
    fs::rename(&saved_lock, &old_lock).unwrap();

    prepare_publication(root, FRESH, &runtime);
    let fresh_contract = read_contract(&active.join(format!("{FRESH}.contract.json"))).unwrap();
    assert!(fresh_contract.predecessor_work_item_id.is_none());
    assert!(
        fresh_contract
            .task_authorization_policy()
            .unwrap()
            .is_none()
    );
    let (fresh_receipt, fresh_snapshot) = publication_receipt(root, FRESH, &runtime);
    record_verification_with_runtime(root, FRESH, &fresh_receipt, &runtime, &fresh_snapshot)
        .unwrap();
    assert_eq!(
        finish_work_item_with_runtime(root, FRESH, &runtime)
            .unwrap()
            .state,
        "finish_ready"
    );
    assert_eq!(retained_without_plan(), unavailable);
    assert_eq!(fs::read(&terminal_record).unwrap(), terminal_bytes);
    assert_eq!(fs::read(&saved_plan).unwrap(), before[5]);
}

#[test]
fn ordinary_finish_rechecks_real_policy_deadline_before_summary_visibility() {
    use super::super::lifecycle_lock_guard::ordinary_finish::{self, Observation};
    use super::super::task_authorization::AUTHORIZATION_DEADLINE_TEST_TIME;
    use cockpit_protocol::{AssuranceLevel, TaskAuthorizationCaller, TaskAuthorizationPolicy};
    const ID: &str = "WI-FINISH-DEADLINE-BOUNDARY";
    let directory = repository();
    let root = directory.path();
    let runtime = publication_runtime();
    let caller = TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:task-worker".into(),
        authority_source: "conversation:fixture-owner".into(),
        assurance: AssuranceLevel::SelfDeclared,
    };
    let expires_at = "2099-01-01T00:00:00Z";
    start_work_item_with_options(
        root,
        ID,
        "finish within its reviewed lifetime",
        "keep expired results private",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["local fixture verifies".into()],
            verification_commands: vec!["git diff --check".into()],
            required_evidence_classes: vec!["verification".into()],
            task_authorization: Some(TaskAuthorizationPolicy {
                schema_version: 1,
                agent_actor: caller.actor.clone(),
                authority_source: caller.authority_source.clone(),
                allowed_actions: ["run_preflight", "checkpoint", "run_verification", "finish"]
                    .map(str::to_owned)
                    .into(),
                closeout_actions: vec![],
                expires_at: Some(expires_at.into()),
                public_target: None,
            }),
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let summary = active.join(format!("{ID}.summary.json"));
    let contract = active.join(format!("{ID}.contract.json"));
    preflight_work_item_with_runtime(root, &contract, &runtime).unwrap();
    let owner = read_json(&summary).unwrap();
    super::super::record_work_item_governance_controls_with_runtime(
        root, ID,
        &serde_json::json!({"decisionEvidence": {
            "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
            "workItemId":ID, "repositoryId":repository_id(root),
            "contractDigest": contract_digest(&contract).unwrap(),
            "preflightDecisionDigest":owner["preflightDecisionDigest"],
            "repositorySnapshotDigest":owner["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(), "recordedBy":"agent:test-recorder",
            "reason":"Synthetic exact owner confirmation"
        }}),
        &runtime,
    ).unwrap();
    checkpoint_work_item_with_caller(root, ID, &runtime, Some(&caller)).unwrap();
    let execution = crate::declared_verification_fixture::run_declared_verification(
        root,
        ID,
        &runtime,
        Some(&caller),
    );
    assert!(execution.receipt.passed);
    record_verification_with_caller(
        root,
        ID,
        &serde_json::to_value(execution.receipt).unwrap(),
        &runtime,
        &execution.final_snapshot,
        Some(&caller),
    )
    .unwrap();
    let before = fs::read(&summary).unwrap();
    let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
    let evidence_before = fs::read(&evidence).unwrap();
    let expired = chrono::DateTime::parse_from_rfc3339(expires_at)
        .unwrap()
        .to_utc();
    ordinary_finish::BEFORE_SUMMARY_AUTHORIZATION.with(|hook| {
        hook.replace(Some(Box::new(move || {
            AUTHORIZATION_DEADLINE_TEST_TIME.set(Some(expired))
        })));
    });
    let response = finish_work_item_with_caller(root, ID, &runtime, Some(&caller));
    let expired_status = work_item_status_snapshot_with_runtime(root, ID, &runtime);
    AUTHORIZATION_DEADLINE_TEST_TIME.set(None);
    let expired_status = expired_status.unwrap();
    assert_eq!(expired_status.task_authorization.unwrap().state, "expired");
    assert_eq!(expired_status.verification, "verified");
    assert_eq!(expired_status.completion_domains["workResult"], "pending");
    assert!(expired_status.blocking);
    assert!(
        !expired_status
            .safe_actions
            .iter()
            .any(|action| action == "finish")
    );
    let error = response.unwrap_err().to_string();
    assert!(error.contains("task_authorization_expired"), "{error}");
    assert_eq!(fs::read(&summary).unwrap(), before);
    assert_eq!(fs::read(&evidence).unwrap(), evidence_before);
    assert!(matches!(
        ordinary_finish::observe(&root.canonicalize().unwrap(), ID, Some(&runtime)).unwrap(),
        Observation::Pending
    ));
    let outcome = super::super::outcome_v2_with_runtime(root, ID, &runtime).unwrap();
    assert!(outcome.task_outcome_report.is_none());
}

fn ordinary_retry_request(root: &Path, id: &str, runtime: &RuntimeContext) -> serde_json::Value {
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{id}.contract.json"));
    let summary_path = active.join(format!("{id}.summary.json"));
    let mut request = serde_json::json!({
        "schemaVersion":1,"decisionId":"work-item-recovery","decision":"retry","workItemId":id,
        "predecessorWorkItemId":id,"repositoryId":repository_id(root),
        "predecessorContractDigest":contract_digest(&contract_path).unwrap(),
        "predecessorSummaryDigest":cockpit_protocol::digest_json(&read_json(&summary_path).unwrap()).unwrap(),
        "runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest,
        "actor":"human:fixture","authoritySource":"repository-local","reason":"repeat ordinary local verification",
        "evidenceRefs":[],"policyRefs":[],"decidedAt":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),"resumeCondition":"ordinary command succeeds"
    });
    let outcome = active.join(format!("{id}.outcome.json"));
    if outcome.is_file() {
        request["predecessorOutcomeDigest"] = serde_json::json!(
            cockpit_protocol::digest_json(&read_json(&outcome).unwrap()).unwrap()
        );
    }
    let events = active.join(format!("{id}.events.jsonl"));
    if events.is_file() {
        request["predecessorEventsDigest"] =
            serde_json::json!(Digest::sha256_bytes(&fs::read(events).unwrap()));
    }
    request
}

#[cfg(target_os = "linux")]
#[test]
fn retry_preparation_preserves_state_on_ordinary_precondition_changes() {
    const ID: &str = "WI-RETRY-PRECONDITION";
    let directory = repository();
    let root = directory.path();
    let runtime = publication_runtime();
    start_work_item_with_options(
        root,
        ID,
        "prepare ordinary retry",
        "retry local verification",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["local check succeeds".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{ID}.contract.json"));
    let summary = active.join(format!("{ID}.summary.json"));
    preflight_work_item_with_runtime(root, &contract, &runtime).unwrap();
    let request = ordinary_retry_request(root, ID, &runtime);
    let before = fs::read(&summary).unwrap();
    let denied = record_recovery_decision(root, ID, &request, &runtime).unwrap_err();
    assert!(
        denied
            .to_string()
            .contains("retry recovery requires finish_ready state"),
        "{denied}"
    );
    assert_eq!(before, fs::read(&summary).unwrap());
    checkpoint_work_item(root, ID).unwrap();
    let checkpoint = fs::read(&summary).unwrap();
    let changed = record_recovery_decision(root, ID, &request, &runtime).unwrap_err();
    assert!(
        changed.to_string().contains("predecessor_summary_mismatch"),
        "{changed}"
    );
    assert_eq!(checkpoint, fs::read(&summary).unwrap());
    assert!(
        !root
            .join(format!(".ai/decisions/{ID}.recovery.json"))
            .exists()
    );
    assert!(
        super::load_recovery_decision(root, ID, Some(&runtime))
            .unwrap()
            .is_none()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn retry_decision_process_exit_and_resubmission() {
    use std::process::Stdio;
    const ID: &str = "WI-RETRY-DECISION";
    const CHILD: &str = "COCKPIT_TEST_RETRY_DECISION_CUT";
    let runtime = publication_runtime();
    if let Ok(cut) = std::env::var(CHILD) {
        let root = std::env::current_dir().unwrap();
        let runtime = if let Some(cli) = std::env::var_os("COCKPIT_TEST_RETRY_INSPECT_CLI") {
            let inspected = Command::new(cli)
                .args(["inspect", "--repo", ".", "--json"])
                .output()
                .unwrap();
            assert!(inspected.status.success());
            serde_json::from_slice(&inspected.stdout).unwrap()
        } else {
            runtime
        };
        let request = serde_json::from_reader(std::io::stdin()).unwrap();
        EXIT_AT_RETRY_WRITE.set(Some(match cut.as_str() {
            "prepared" => RetryWritePoint::Prepared,
            "bound" | "versioned" => RetryWritePoint::Bound,
            "committed" => RetryWritePoint::Committed,
            _ => panic!("unexpected cut"),
        }));
        record_recovery_decision(&root, ID, &request, &runtime).unwrap();
        panic!("writer returned past the cut");
    }
    for cut in ["bound", "versioned", "prepared", "committed"] {
        let directory = repository();
        let root = directory.path();
        prepare_publication(root, ID, &runtime);
        let active = root.join(".ai/work-items/active");
        let summary_path = active.join(format!("{ID}.summary.json"));
        let contract_path = active.join(format!("{ID}.contract.json"));
        let canonical = root.join(format!(".ai/decisions/{ID}.recovery.json"));
        let previous = (cut == "versioned").then(|| {
            let first = ordinary_retry_request(root, ID, &runtime);
            record_recovery_decision(root, ID, &first, &runtime).unwrap();
            let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
            record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
            fs::read(&canonical).unwrap()
        });
        let before = fs::read(&summary_path).unwrap();
        let request = ordinary_retry_request(root, ID, &runtime);
        let file = if previous.is_some() {
            versioned_recovery_path(
                &root.join(".ai/decisions"),
                ID,
                &cockpit_protocol::digest_json(&request).unwrap(),
            )
        } else {
            canonical.clone()
        };
        let relative = repository_relative_path(root, &file);
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact","lifecycle::recovery_retry_consumption_tests::retry_decision_process_exit_and_resubmission"])
            .current_dir(root).env(CHILD,cut).stdin(Stdio::piped()).spawn().unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), &request).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(74));
        let observed = super::load_recovery_decision(root, ID, Some(&runtime));
        let after_exit = fs::read(&summary_path).unwrap();
        let receipt_was_visible = file.try_exists().unwrap();
        if matches!(cut, "bound" | "versioned") {
            let committed = read_json(&summary_path).unwrap();
            assert_eq!(committed["recoveryRetryCommit"]["receipt"], request);
            assert!(
                require_current_retry_recovery_binding(root, ID, &committed, Some(&runtime))
                    .is_err()
            );
            let rebuilt = RuntimeContext {
                runtime_digest: Digest::sha256_bytes(b"ordinary rebuild"),
                ..runtime.clone()
            };
            let refused = record_recovery_decision(root, ID, &request, &rebuilt).unwrap_err();
            assert!(
                refused.to_string().contains("runtime_mismatch"),
                "{refused}"
            );
            assert!(!file.exists());
            assert_eq!(after_exit, fs::read(&summary_path).unwrap());
        }
        let again = record_recovery_decision(root, ID, &request, &runtime);
        eprintln!(
            "cut={cut} original_summary={} reader={:?} resubmission={:?}",
            after_exit == before,
            observed
                .as_ref()
                .map(|r| r.is_some())
                .map_err(ToString::to_string),
            again.as_ref().map(|_| ()).map_err(ToString::to_string)
        );
        match cut {
            "bound" | "versioned" => {
                assert!(!receipt_was_visible);
                let bound: serde_json::Value = serde_json::from_slice(&after_exit).unwrap();
                assert_eq!(bound["recoveryRetryPending"], true);
                assert_eq!(bound["recoveryRetryDecisionPath"], relative);
                assert_eq!(
                    bound["recoveryRetryDecisionDigest"],
                    serde_json::json!(cockpit_protocol::digest_json(&request).unwrap())
                );
                assert_eq!(
                    bound["recoveryRetryContractDigest"],
                    serde_json::json!(contract_digest(&contract_path).unwrap())
                );
                assert!(
                    observed
                        .unwrap_err()
                        .to_string()
                        .contains("retry_binding_missing")
                );
                assert_eq!(after_exit, fs::read(&summary_path).unwrap());
                assert!(
                    again.is_ok(),
                    "same request after atomic Summary commit: {again:?}"
                );
            }
            "prepared" => {
                assert!(!receipt_was_visible);
                assert_eq!(after_exit, before);
                assert!(observed.unwrap().is_none());
            }
            _ => {
                assert!(receipt_was_visible);
                assert!(observed.unwrap().is_some());
            }
        }
        let value = again.unwrap();
        assert_eq!(read_json(&file).unwrap(), value);
        let summary = read_json(&summary_path).unwrap();
        assert_eq!(summary["recoveryRetryDecisionPath"], relative);
        assert_eq!(
            summary["recoveryRetryDecisionDigest"],
            serde_json::json!(cockpit_protocol::digest_json(&value).unwrap())
        );
        assert_eq!(
            summary["recoveryRetryContractDigest"],
            serde_json::json!(contract_digest(&contract_path).unwrap())
        );
        assert!(
            super::load_recovery_decision(root, ID, Some(&runtime))
                .unwrap()
                .is_some()
        );
        let projected = fs::read(&file).unwrap();
        let published = fs::read(&summary_path).unwrap();
        assert_eq!(
            record_recovery_decision(root, ID, &request, &runtime).unwrap(),
            value
        );
        assert_eq!(fs::read(&file).unwrap(), projected);
        assert_eq!(fs::read(&summary_path).unwrap(), published);
        let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
        record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
        let consumed = read_json(&summary_path).unwrap();
        assert!(consumed.get("recoveryRetryCommit").is_none());
        if let Some(previous) = previous {
            assert_eq!(fs::read(canonical).unwrap(), previous);
        }
        assert_ne!(consumed["recoveryRetryPending"], true);
        assert_eq!(
            consumed["recoveryRetryConsumed"]["decisionDigest"],
            summary["recoveryRetryDecisionDigest"]
        );
    }
}

#[cfg(target_os = "linux")]
const PUBLICATION_BASELINE: &str = "COCKPIT_TEST_VERIFICATION_PUBLICATION_BASELINE";

/// What the repository held when the interrupted process began to publish.
/// The verification that precedes publication durably records its processes in
/// the Summary, so records read before that run are not what recovery restores.
#[cfg(target_os = "linux")]
struct PublicationBaseline(tempfile::TempDir);

#[cfg(target_os = "linux")]
impl PublicationBaseline {
    fn record(&self, name: &str) -> Vec<u8> {
        fs::read(self.0.path().join(name)).expect(name)
    }

    fn outcome(&self) -> cockpit_protocol::OutcomeV2 {
        serde_json::from_slice(&self.record("rendered-outcome")).expect("baseline Outcome")
    }
}

#[cfg(target_os = "linux")]
fn publication_records(root: &Path, id: &str) -> [(&'static str, std::path::PathBuf); 5] {
    let active = root.join(".ai/work-items/active");
    let record = |name: &'static str| (name, active.join(format!("{id}.{name}")));
    [
        (
            "verification.json",
            root.join(format!(".ai/evidence/{id}.verification.json")),
        ),
        record("summary.json"),
        record("outcome.json"),
        record("task-report.json"),
        record("task-report.md"),
    ]
}

#[cfg(target_os = "linux")]
fn write_publication_baseline(root: &Path, id: &str, runtime: &RuntimeContext, directory: &Path) {
    for (name, path) in publication_records(root, id) {
        if path.try_exists().expect("record presence") {
            fs::copy(path, directory.join(name)).expect("baseline record");
        }
    }
    let rendered = crate::outcome_render_input_with_runtime(root, id, runtime)
        .expect("Outcome before publication");
    fs::write(
        directory.join("rendered-outcome"),
        serde_json::to_vec(&rendered.outcome).expect("Outcome JSON"),
    )
    .expect("baseline Outcome");
}

/// The verification that precedes publication may only record its processes in
/// the Summary. Every other record must still be what it was before that run.
#[cfg(target_os = "linux")]
fn assert_verification_only_recorded_processes(
    earlier: &[(&str, Option<Vec<u8>>)],
    baseline: &PublicationBaseline,
) {
    let without_process_record = |bytes: &[u8]| {
        let mut summary: serde_json::Value = serde_json::from_slice(bytes).expect("Summary JSON");
        let fields = summary.as_object_mut().expect("Summary object");
        fields.remove("processCleanup");
        fields.remove("updatedAt");
        summary
    };
    for (name, before) in earlier {
        let path = baseline.0.path().join(name);
        let after = path
            .try_exists()
            .expect("record presence")
            .then(|| fs::read(path).expect("baseline record"));
        if *name == "summary.json" {
            assert_eq!(
                after.as_deref().map(without_process_record),
                before.as_deref().map(without_process_record),
                "{name}"
            );
        } else {
            assert_eq!(&after, before, "{name}");
        }
    }
}

#[cfg(target_os = "linux")]
fn exit_record_process(root: &Path, cut: &str) -> PublicationBaseline {
    let earlier = publication_records(root, "WI-PUBLICATION-EXIT").map(|(name, path)| {
        let bytes = path
            .try_exists()
            .expect("record presence")
            .then(|| fs::read(path).expect("earlier record"));
        (name, bytes)
    });
    let baseline = PublicationBaseline(tempfile::tempdir().expect("baseline directory"));
    let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lifecycle::recovery_retry_consumption_tests::process_exit_selects_only_committed_verification_outcomes", "--nocapture"])
            .current_dir(root).env("COCKPIT_TEST_VERIFICATION_PUBLICATION_CUT", cut)
            .env(PUBLICATION_BASELINE, baseline.0.path()).output().unwrap();
    assert_eq!(output.status.code(), Some(73), "{cut}: {output:?}");
    assert_verification_only_recorded_processes(&earlier, &baseline);
    baseline
}

#[cfg(target_os = "linux")]
#[test]
fn registered_provider_requires_committed_verification() {
    let id = "WI-PUBLICATION-EXIT";
    let dir = repository();
    let root = dir.path();
    let runtime = publication_runtime();
    prepare_publication(root, id, &runtime);
    let (receipt, snapshot) = publication_receipt(root, id, &runtime);
    record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot).unwrap();
    let store = publication_dependencies(root, id, &runtime);
    crate::publish_outcome(&store, id, 1, "checked").unwrap();
    let blockers = || {
        crate::collaboration_projection(&store)
            .unwrap()
            .blockers
            .get("WI-PUBLICATION-CONSUMER")
            .cloned()
            .unwrap_or_default()
    };
    assert!(blockers().is_empty());
    {
        let _held = acquire_lifecycle_lock(root, id).unwrap();
        assert_eq!(
            work_item_status_snapshot_with_runtime(root, id, &runtime)
                .unwrap()
                .verification,
            "verified"
        );
        assert!(blockers().is_empty());
        std::thread::scope(|threads| {
            let busy = threads.spawn(blockers).join().unwrap();
            assert!(
                busy.iter()
                    .any(|reason| reason.contains("verification_publication_busy")),
                "{busy:?}"
            );
        });
    }
    assert!(blockers().is_empty());
    let summary = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let prior_time = read_json(&summary).unwrap()["preflightAt"].clone();
    while prior_time == now() {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let before = store.inspect().unwrap().events;
    exit_record_process(root, "evidence");
    let rejected = crate::publish_outcome(&store, id, 1, "checked");
    let incomplete = blockers();
    eprintln!(
        "provider projection={incomplete:?}, publication={:?}",
        rejected.as_ref().map(|event| &event.event_id)
    );
    assert!(
        incomplete
            .iter()
            .any(|s| s.contains("verification_publication_incomplete")),
        "{incomplete:?}"
    );
    assert!(
        rejected
            .unwrap_err()
            .to_string()
            .contains("verification_publication_incomplete")
    );
    assert_eq!(before, store.inspect().unwrap().events);
}

#[cfg(target_os = "linux")]
#[test]
fn already_started_outcome_read_keeps_its_precommit_view() {
    use std::sync::mpsc::sync_channel;
    let directory = repository();
    let root = directory.path();
    let id = "WI-PUBLICATION-READ";
    let runtime = publication_runtime();
    prepare_publication(root, id, &runtime);
    let (receipt, snapshot) = publication_receipt(root, id, &runtime);
    let read = || {
        crate::read_work_item_outcome(
            root,
            id,
            &runtime,
            "en",
            crate::OutcomeRenderView::Full,
            None,
        )
    };
    let before = read().unwrap();
    let (start, wait_start) = sync_channel(0);
    let (contended, wait_contended) = sync_channel(0);
    let during = std::thread::scope(|threads| {
        let runtime_ref = &runtime;
        let writer = threads.spawn(move || {
            wait_start.recv().unwrap();
            let lock = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(root.join(format!(".ai/locks/{id}.lifecycle.lock")))
                .unwrap();
            assert!(matches!(
                lock.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            ));
            contended.send(()).unwrap();
            record_verification_with_runtime(root, id, &receipt, runtime_ref, &snapshot).unwrap();
        });
        crate::lifecycle_lock_guard::ON_COMMITTED_READ.with(|hook| {
            hook.replace(Some(Box::new(move || {
                start.send(()).unwrap();
                wait_contended.recv().unwrap();
            })));
        });
        let during = read().unwrap();
        writer.join().unwrap();
        during
    });
    assert_eq!(during.input.outcome, before.input.outcome);
    assert_eq!(during.input.legacy_outcome, before.input.legacy_outcome);
    assert_eq!(during.input.assembly, before.input.assembly);
    assert_eq!(during.human_handoff, before.human_handoff);
    assert_eq!(during.collaboration, before.collaboration);
    let after = read().unwrap();
    assert_eq!(
        after.input.outcome.state,
        cockpit_protocol::OutcomeState::Verified
    );
    assert_ne!(
        during.input.assembly.unwrap().facts_digest,
        after.input.assembly.unwrap().facts_digest
    );
}

#[test]
fn consumed_retry_receipt_remains_valid_after_verification() {
    let directory = repository();
    let canonical_root = directory.path().canonicalize().unwrap();
    let root = canonical_root.as_path();
    let work_item_id = "WI-CONSUMED-RETRY";
    let prior_runtime = RuntimeContext {
        runtime_version: "0.2.113-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"prior-runtime-binary"),
    };
    let runtime = RuntimeContext {
        runtime_version: prior_runtime.runtime_version.clone(),
        protocol_version: prior_runtime.protocol_version,
        runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-binary"),
    };
    let fixture_directory = tempfile::tempdir().expect("native retry fixture directory");
    let fixture_source = fixture_directory.path().join("retry_exit.rs");
    let fixture_executable = fixture_directory
        .path()
        .join(format!("retry_exit{}", std::env::consts::EXE_SUFFIX));
    fs::write(&fixture_source, b"fn main() {}\n").expect("write native retry fixture");
    let compilation = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args([
            "--edition=2024",
            "--crate-name",
            "cockpit_lifecycle_retry_fixture",
        ])
        .arg(&fixture_source)
        .arg("-o")
        .arg(&fixture_executable)
        .current_dir(fixture_directory.path())
        .output()
        .expect("compile native retry fixture");
    assert!(compilation.status.success(), "{compilation:?}");
    start_work_item_with_options(
        root,
        work_item_id,
        "preserve a consumed retry receipt",
        "fresh read-only projections accept the exact completed retry",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["retry consumption is identity-bound".into()],
            required_evidence_classes: vec!["verification".into()],
            verification_commands: vec![
                fixture_executable
                    .to_str()
                    .expect("UTF-8 native retry fixture path")
                    .into(),
            ],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    preflight_work_item_with_runtime(root, &contract_path, &prior_runtime)
        .expect("preflight before the first verification");
    checkpoint_work_item(root, work_item_id).expect("checkpoint");

    let blocked = finish_work_item_with_runtime(root, work_item_id, &prior_runtime)
        .expect_err("finish without verification must persist a blocked Outcome");
    assert!(blocked.to_string().contains("verification"));

    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let contract: serde_json::Value = read_json(&contract_path).expect("Contract");
    let summary: serde_json::Value = read_json(&summary_path).expect("Summary");
    let outcome_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.outcome.json"));
    let outcome: serde_json::Value = read_json(&outcome_path).expect("blocked Outcome");
    let mut retry = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "retry",
        "workItemId": work_item_id,
        "repositoryId": repository_id(root).to_string(),
        "predecessorWorkItemId": work_item_id,
        "predecessorContractDigest": cockpit_protocol::digest_json(&contract)
            .expect("Contract digest")
            .to_string(),
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary)
            .expect("Summary digest")
            .to_string(),
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome)
            .expect("Outcome digest")
            .to_string(),
        "runtimeVersion": prior_runtime.runtime_version,
        "runtimeDigest": prior_runtime.runtime_digest.to_string(),
        "actor": "human:test",
        "authoritySource": "test",
        "reason": "retry the one failed lifecycle verification",
        "evidenceRefs": [],
        "policyRefs": [],
        "decidedAt": now(),
        "resumeCondition": "one replacement verification succeeds"
    });
    let events_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.events.jsonl"));
    if events_path.is_file() {
        retry["predecessorEventsDigest"] = serde_json::json!(
            Digest::sha256_bytes(&fs::read(&events_path).expect("Events bytes")).to_string()
        );
    }
    record_recovery_decision(root, work_item_id, &retry, &prior_runtime)
        .expect("record the exact one-time retry");
    amend_work_item_contract(
        root,
        work_item_id,
        &serde_json::json!({
            "sourcesAppend": [{
                "path": "src/revision.rs",
                "reason": "the replacement verification must bind the amended Contract"
            }]
        }),
        "bind the retry to the additive lifecycle Contract amendment",
    )
    .expect("append the authorized Contract amendment");

    let initial_snapshot = cockpit_git::GitRepository::discover(root)
        .expect("git repository")
        .snapshot()
        .expect("initial snapshot");
    require_verification_preconditions(root, work_item_id, &runtime, &initial_snapshot)
        .expect("the current retry admits its one replacement verification");
    let run = crate::declared_verification_fixture::run_declared_verification(
        root,
        work_item_id,
        &runtime,
        None,
    );
    assert_eq!(run.receipt.processes_spawned, 1);
    assert_eq!(run.receipt.nodes_reused, 0);
    assert_eq!(run.receipt.execution_records.len(), 1);
    assert_eq!(run.receipt.execution_records[0].exit_code, Some(0));
    let mut verification_receipt =
        serde_json::to_value(&run.receipt).expect("verification receipt JSON");
    verification_receipt["runtimeVersion"] = runtime.runtime_version.clone().into();
    verification_receipt["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    record_verification_with_runtime(
        root,
        work_item_id,
        &verification_receipt,
        &runtime,
        &run.final_snapshot,
    )
    .expect("successful retry must persist a green Outcome projection");

    let summary: serde_json::Value = read_json(&summary_path).expect("consumed Summary");
    assert_ne!(summary["recoveryRetryPending"], serde_json::json!(true));
    assert!(summary["recoveryRetryConsumed"].is_object());
    let outcome =
        outcome_v2_with_runtime(root, work_item_id, &runtime).expect("fresh Outcome query");
    assert_eq!(outcome.state, OutcomeState::Verified);
    assert_eq!(outcome.decision_state, Some(DecisionState::Green));
    let status = work_item_status_snapshot_with_runtime(root, work_item_id, &runtime)
        .expect("fresh status query");
    assert!(
        !status.blocking,
        "status must remain non-blocking: {status:?}"
    );
    assert!(
        !status
            .unknowns
            .iter()
            .any(|unknown| unknown == "recovery_decision_invalid"),
        "consumed retry must not become invalid in status: {status:?}"
    );

    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let original_evidence = fs::read(&evidence_path).unwrap();
    let original_summary = fs::read(&summary_path).unwrap();
    let exact_evidence: serde_json::Value = serde_json::from_slice(&original_evidence).unwrap();
    for field in [
        "repositorySnapshotDigest",
        "runtimeVersion",
        "runtimeDigest",
    ] {
        for malformed in [
            serde_json::Value::Null,
            serde_json::json!(7),
            serde_json::json!({}),
        ] {
            let mut changed_evidence = exact_evidence.clone();
            changed_evidence[field] = malformed.clone();
            let mut changed_summary = summary.clone();
            changed_summary["recoveryRetryConsumed"][field] = malformed;
            let changed_digest = cockpit_protocol::digest_json(&changed_evidence).unwrap();
            changed_summary["recoveryRetryConsumed"]["verificationEvidenceDigest"] =
                serde_json::json!(changed_digest.to_string());
            changed_summary["verificationRecoveryReconciled"] =
                serde_json::json!(changed_digest.to_string());
            fs::write(
                &evidence_path,
                serde_json::to_vec(&changed_evidence).unwrap(),
            )
            .unwrap();
            fs::write(&summary_path, serde_json::to_vec(&changed_summary).unwrap()).unwrap();
            let before_evidence = fs::read(&evidence_path).unwrap();
            let before_summary = fs::read(&summary_path).unwrap();
            let rejected = crate::historical_compatibility::load_recovery_decision(
                root,
                work_item_id,
                Some(&runtime),
            )
            .expect("stale consumed retry with no pending marker has no current receipt");
            assert!(
                rejected.is_none(),
                "malformed shared {field} bound a real consumed retry: {rejected:?}"
            );
            let projected = outcome_v2_with_runtime(root, work_item_id, &runtime)
                .expect("invalid verification remains a readable Outcome");
            assert_ne!(
                projected.state,
                OutcomeState::Verified,
                "malformed shared {field}"
            );
            assert_ne!(
                projected.decision_state,
                Some(DecisionState::Green),
                "malformed shared {field}"
            );
            assert_eq!(fs::read(&evidence_path).unwrap(), before_evidence);
            assert_eq!(fs::read(&summary_path).unwrap(), before_summary);
            fs::write(&evidence_path, &original_evidence).unwrap();
            fs::write(&summary_path, &original_summary).unwrap();
        }
    }
    assert!(
        crate::historical_compatibility::load_recovery_decision(root, work_item_id, Some(&runtime))
            .unwrap()
            .is_some()
    );

    fs::create_dir_all(root.join("src")).expect("source directory");
    fs::write(root.join("src/changed.rs"), "// new generation\n").expect("change source snapshot");
    let changed_snapshot = cockpit_git::GitRepository::discover(root)
        .expect("git repository")
        .snapshot()
        .expect("changed snapshot");
    let projection_error = refresh_active_outcome_after_recovery_verification(
        false,
        &acquire_lifecycle_lock(root, work_item_id).unwrap(),
        root,
        work_item_id,
        Some(&runtime),
        &changed_snapshot,
        &crate::snapshot_digest(&changed_snapshot).expect("changed snapshot digest"),
    )
    .expect_err("a changed source snapshot must keep the old verification blocked");
    let projection_message = projection_error.to_string();
    assert!(
        projection_message.contains("state=NotReady")
            && projection_message.contains("decision_state=Some(Yellow)")
            && projection_message.contains("evidence_stale")
            && projection_message.contains("current_snapshot=")
            && projection_message.contains("evidence_snapshot="),
        "recovery rejection must expose the computed projection state, not mask it: {projection_message}"
    );
    let second_attempt =
        require_verification_preconditions(root, work_item_id, &runtime, &changed_snapshot)
            .expect_err("consumed retry must not authorize a second stale-snapshot run");
    assert!(second_attempt.to_string().contains("preflight result"));

    let consumed_path = root.join(
        summary["recoveryRetryConsumed"]["decisionPath"]
            .as_str()
            .expect("consumed receipt path"),
    );
    fs::write(&consumed_path, b"{}\n").expect("tamper only the test receipt");
    let tampered = outcome_v2_with_runtime(root, work_item_id, &runtime)
        .expect("invalid receipt remains a visible Outcome");
    assert_eq!(tampered.decision_state, Some(DecisionState::Red));
    assert!(
        tampered
            .unknowns
            .iter()
            .any(|unknown| { unknown == "recovery_decision_invalid" })
    );
}

#[test]
fn refused_finish_without_verification_still_admits_first_verification() {
    let directory = repository();
    let root = directory.path();
    let work_item_id = "WI-FAILED-FINISH-VERIFY-GATE";
    let runtime = RuntimeContext {
        runtime_version: "0.2.113-test".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"failed-finish-verification-runtime"),
    };
    start_work_item_with_options(
        root,
        work_item_id,
        "require an executable exit after a refused finish",
        "first verification can satisfy the finish prerequisite without replacing prior execution",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec![
                "refused finish does not turn a first verification into a retry".into(),
            ],
            required_evidence_classes: vec!["verification".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    preflight_work_item_with_runtime(root, &contract_path, &runtime)
        .expect("preflight before checkpoint");
    checkpoint_work_item(root, work_item_id).expect("checkpoint");
    finish_work_item_with_runtime(root, work_item_id, &runtime)
        .expect_err("finish without verification must persist its failure");

    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let verification_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let summary_before = fs::read(&summary_path).expect("failed Summary bytes");
    let outcome_before = fs::read(&outcome_path).expect("failed Outcome bytes");
    let verification_before = fs::read(&verification_path).ok();
    let snapshot = cockpit_git::GitRepository::discover(root)
        .expect("git repository")
        .snapshot()
        .expect("current snapshot");
    let status = work_item_status_snapshot_with_runtime(root, work_item_id, &runtime)
        .expect("observe the refused finish without treating it as an execution");
    assert_eq!(status.lifecycle_phase, "checkpointed");
    assert!(
        status
            .unknowns
            .contains(&"prior_finish_diagnostic_unconfirmed".into())
    );
    assert!(status.safe_actions.contains(&"run_verification".into()));
    assert!(!status.safe_actions.contains(&"finish".into()));
    require_verification_preconditions(root, work_item_id, &runtime, &snapshot).expect(
        "missing verification was an unfulfilled prerequisite, not a failed execution to retry",
    );
    assert!(verification_before.is_none());
    assert_eq!(
        fs::read(&summary_path).expect("Summary after read-only admission"),
        summary_before,
        "read-only admission must not change Summary recovery markers"
    );
    assert_eq!(
        fs::read(&outcome_path).expect("Outcome after read-only admission"),
        outcome_before,
        "read-only admission must preserve the refused finish diagnostic"
    );
    assert_eq!(
        fs::read(&verification_path).ok(),
        verification_before,
        "admission alone must not manufacture verification evidence"
    );
}

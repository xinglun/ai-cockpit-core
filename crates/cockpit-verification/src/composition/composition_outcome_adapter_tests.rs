use super::*;
use cockpit_protocol::RuntimeCapabilityBinding;

pub(super) fn attempt() -> CompositionAttempt {
    let identity = Digest::sha256_bytes(b"composition outcome fixture");
    CompositionAttempt {
        schema_version: COMPOSITION_SCHEMA_VERSION,
        attempt_id: "outcome-adapter-fixture".into(),
        binding: CompositionBinding {
            schema_version: 1,
            repository_id: identity.clone(),
            binding_id: "outcome-adapter-fixture".into(),
            target_branch: "fixture".into(),
            target_sha: "0".repeat(40),
            participant_work_items: Vec::new(),
            participant_heads: Vec::new(),
            contract_digests: Vec::new(),
            verifier: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "fixture".into(),
                runtime_digest: identity,
                capability: "fixture".into(),
            },
        },
        identity: CompositionIdentity::default(),
        preconditions: Vec::new(),
        isolated_worktree: String::new(),
        text_conflicts: Vec::new(),
        execution_records: Vec::new(),
        processes_spawned: 0,
        reuse_decision: ReuseDecision {
            kind: ReuseDecisionKind::Unknown,
            reason: String::new(),
            predecessor_attempt_id: None,
        },
        passed: true,
        failure: None,
        execution_outcome: CompositionExecutionOutcome::Passed,
        execution_evidence_complete: true,
        supervisor_receipt: None,
        cleanup_disposition: CompositionCleanupDisposition::Retained,
        owner_termination_signal: None,
        cleanup: None,
        recorded_at_unix_nanos: 0,
        owner_pid: None,
        process_observation_schema_version: PROCESS_OBSERVATION_SCHEMA_VERSION,
        active_execution_node: None,
        active_process_group_id: None,
        active_process_group_identity: None,
        owned_tree_termination_unknown: false,
    }
}

#[test]
fn finish_notification_does_not_clear_validated_process_custody() {
    let directory = tempfile::tempdir().unwrap();
    let mut original = attempt();
    original.owner_pid = Some(33);
    original.active_execution_node = Some("fixture-node".into());
    original.active_process_group_id = Some(42);
    original.active_process_group_identity = Some(ProcessGroupLeaderIdentity {
        leader_pid: 42,
        leader_start_time_ticks: 85,
        process_group_id: 42,
        session_id: 43,
    });
    persist_attempt(directory.path(), &original).unwrap();
    let path = attempt_record_path(directory.path(), &original.attempt_id);
    let before = fs::read(&path).unwrap();
    assert!(
        update_active_process_record(
            directory.path(),
            &original.attempt_id,
            33,
            "fixture-node",
            44,
            false
        )
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(
        update_active_process_record(
            directory.path(),
            &original.attempt_id,
            33,
            "fixture-node",
            42,
            true
        )
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    let mut missing_group = original.clone();
    missing_group.active_process_group_id = None;
    persist_attempt(directory.path(), &missing_group).unwrap();
    let missing_group_bytes = fs::read(&path).unwrap();
    for active in [false, true] {
        assert!(
            update_active_process_record(
                directory.path(),
                &original.attempt_id,
                33,
                "fixture-node",
                42,
                active
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), missing_group_bytes);
    }
    fs::write(&path, &before).unwrap();
    for (owner, node) in [(34, "fixture-node"), (33, "fixture-nodf")] {
        assert!(
            update_active_process_record(
                directory.path(),
                &original.attempt_id,
                owner,
                node,
                42,
                false
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    let mut wrong_attempt = original.clone();
    wrong_attempt.attempt_id.push('x');
    let wrong_bytes = serde_json::to_vec(&wrong_attempt).unwrap();
    fs::write(&path, &wrong_bytes).unwrap();
    assert!(
        update_active_process_record(
            directory.path(),
            &original.attempt_id,
            33,
            "fixture-node",
            42,
            false
        )
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), wrong_bytes);
    fs::write(&path, &before).unwrap();
    update_active_process_record(
        directory.path(),
        &original.attempt_id,
        33,
        "fixture-node",
        42,
        false,
    )
    .unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        before,
        "finish notification is not terminal proof"
    );
}

pub(super) fn failed_record(
    spawned: bool,
    exit_code: Option<i32>,
    signal: Option<i32>,
    timed_out: bool,
) -> CompositionExecutionRecord {
    CompositionExecutionRecord {
        node_id: "fixture-node".into(),
        program: "controlled-fixture".into(),
        args: vec![],
        identity_digest: Digest::sha256_bytes(b"fixture identity"),
        spawned,
        reused: false,
        passed: false,
        exit_code,
        termination_signal: signal,
        stdout: String::new(),
        stderr: String::new(),
        output_digest: Digest::sha256_bytes(b"fixture output"),
        timed_out,
        predecessor_attempt_id: None,
    }
}

#[test]
fn started_without_terminal_result_stays_unknown_when_cleanup_is_cleaned() {
    for (label, record, expected) in [
        (
            "wait did not observe exit",
            failed_record(true, None, None, false),
            CompositionExecutionOutcome::Unknown,
        ),
        (
            "normal nonzero",
            failed_record(true, Some(7), None, false),
            CompositionExecutionOutcome::Failed,
        ),
        (
            "termination signal",
            failed_record(true, None, Some(15), false),
            CompositionExecutionOutcome::Failed,
        ),
        (
            "reported timeout",
            failed_record(true, None, None, true),
            CompositionExecutionOutcome::Failed,
        ),
        (
            "rejected launch",
            failed_record(false, None, None, false),
            CompositionExecutionOutcome::Failed,
        ),
    ] {
        let mut attempt = attempt();
        attempt.passed = false;
        attempt.failure = Some("command_failed:exit=None".into());
        attempt.processes_spawned = usize::from(record.spawned);
        attempt.execution_records.push(record);
        attempt.cleanup = Some(CompositionCleanup {
            attempted: true,
            removed: true,
            error: None,
        });
        set_cleanup_disposition(&mut attempt);
        set_execution_outcome(&mut attempt);
        assert_eq!(
            attempt.cleanup_disposition,
            CompositionCleanupDisposition::Cleaned,
            "{label}"
        );
        assert_eq!(attempt.execution_outcome, expected, "{label}");
        assert_eq!(
            attempt.execution_evidence_complete,
            expected != CompositionExecutionOutcome::Unknown,
            "{label}"
        );
        assert!(!attempt.is_coherent_successful_terminal(), "{label}");
    }
}

#[test]
fn runtime_record_uncertainty_is_not_a_conclusive_command_failure() {
    let mut record: VerificationExecutionRecord = serde_json::from_value(serde_json::json!({
        "nodeId": "fixture-node", "commandDigest": "fixture-digest",
        "spawned": false, "passed": false, "exitCode": null, "stdout": "", "stderr": "",
        "stdoutTruncated": false, "stderrTruncated": false, "timedOut": false, "elapsedMs": 1
    }))
    .unwrap();
    assert!(
        !runtime_result_unavailable(&record, false),
        "proven rejection before launch"
    );
    assert!(
        runtime_result_unavailable(&record, true),
        "an observed launch cannot be erased by a false result flag"
    );
    record.spawned = true;
    assert!(runtime_result_unavailable(&record, false));
    record.cleanup_uncertainty = Some(crate::CleanupUncertainty {
        phase: "fixture".into(),
        reason: "exit unresolved".into(),
        remaining_pids: Vec::new(),
        remaining_pids_truncated: false,
    });
    record.command_result = Some(ObservedCommandResult::Unknown);
    assert!(runtime_result_unavailable(&record, false));
    record.command_result = Some(ObservedCommandResult::Failed);
    record.exit_code = Some(7);
    assert!(
        !runtime_result_unavailable(&record, false),
        "nonzero result remains observed"
    );
    record.exit_code = None;
    record.termination_signal = Some(15);
    assert!(
        !runtime_result_unavailable(&record, false),
        "signal result remains observed"
    );
    record.termination_signal = None;
    record.timed_out = true;
    record.command_result = Some(ObservedCommandResult::Unknown);
    assert!(
        !runtime_result_unavailable(&record, false),
        "reported timeout remains observed"
    );
}

#[test]
fn only_unmixed_descendant_fallback_can_enter_managed_reconciliation() {
    let phase = crate::FALLBACK_DESCENDANT_CLEANUP_UNCONFIRMED;
    let classify = |phase: &str, pids: &[u32], truncated| {
        matches!(
            node_cleanup_uncertainty(&crate::CleanupUncertainty {
                phase: phase.into(),
                reason: "fixture observation".into(),
                remaining_pids: pids.to_vec(),
                remaining_pids_truncated: truncated,
            }),
            NodeCleanupUncertainty::DescendantFallback(_)
        )
    };
    assert!(classify(phase, &[], false));
    assert!(!classify(phase, &[42], false));
    assert!(!classify(phase, &[], true));
    assert!(!classify(
        "fallback_direct_child_reap_unconfirmed",
        &[],
        false
    ));
    assert!(!classify("fallback_capture_pipe_owner_unknown", &[], false));
    assert!(!classify(
        &format!("{phase};fallback_executor_observation_unconfirmed"),
        &[],
        false,
    ));
}

#[test]
fn known_failure_keeps_uncertain_cleanup_in_a_separate_axis() {
    const REASON: &str = "fixture owned process termination unconfirmed";
    for record in [
        failed_record(true, Some(7), None, false),
        failed_record(true, None, Some(15), false),
        failed_record(true, None, None, true),
    ] {
        let mut attempt = attempt();
        attempt.owner_pid = Some(33);
        attempt.active_execution_node = Some(record.node_id.clone());
        let fingerprint = ProcessGroupLeaderIdentity {
            leader_pid: 42,
            leader_start_time_ticks: 85,
            process_group_id: 42,
            session_id: 43,
        };
        let mut cleanup_uncertainty = None;
        assert!(!accept_node_execution(
            &mut attempt,
            NodeExecution {
                record,
                result_unavailable: false,
                cleanup_uncertainty: Some(NodeCleanupUncertainty::Other(REASON.into())),
                custody: Some(NodeProcessCustody {
                    group_id: 42,
                    identity: Some(fingerprint.clone()),
                }),
            },
            &mut cleanup_uncertainty,
            &mut LiveExecutionRecordsDigest::default(),
        ));
        attempt.passed = false;
        set_execution_outcome(&mut attempt);
        retain_uncertain_cleanup(&mut attempt, cleanup_uncertainty.unwrap().reason());
        assert_eq!(
            attempt.execution_outcome,
            CompositionExecutionOutcome::Failed
        );
        assert!(attempt.execution_evidence_complete);
        assert_eq!(
            attempt.cleanup_disposition,
            CompositionCleanupDisposition::Retained
        );
        assert_eq!(
            attempt.cleanup.as_ref().unwrap().error.as_deref(),
            Some(REASON)
        );
        assert!(attempt.owned_tree_termination_unknown);
        assert_eq!(attempt.owner_pid, Some(33));
        assert_eq!(
            attempt.active_execution_node.as_deref(),
            Some("fixture-node")
        );
        assert_eq!(attempt.active_process_group_id, Some(42));
        assert_eq!(attempt.active_process_group_identity, Some(fingerprint));
    }
}

#[test]
fn unresolved_success_never_completes_execution_evidence() {
    for mark_unresolved in [
        (|attempt: &mut CompositionAttempt| attempt.owner_termination_signal = Some(15))
            as fn(&mut CompositionAttempt),
        |attempt| attempt.active_execution_node = Some("fixture-node".into()),
        |attempt| attempt.active_process_group_id = Some(42),
        |attempt| attempt.failure = Some("in_progress".into()),
        |attempt| {
            attempt.failure = Some("verifier_process_state_unknown:fixture".into());
        },
    ] {
        let mut attempt = attempt();
        mark_unresolved(&mut attempt);
        set_execution_outcome(&mut attempt);
        assert!(attempt.passed, "the input success bit was not cleared");
        assert_eq!(
            attempt.execution_outcome,
            CompositionExecutionOutcome::Unknown
        );
        assert!(!attempt.execution_evidence_complete);
        assert_eq!(
            attempt.cleanup_disposition,
            CompositionCleanupDisposition::Retained
        );
    }

    let mut passed = attempt();
    passed.execution_outcome = CompositionExecutionOutcome::Unknown;
    passed.execution_evidence_complete = false;
    set_execution_outcome(&mut passed);
    assert_eq!(
        passed.execution_outcome,
        CompositionExecutionOutcome::Passed
    );
    assert!(passed.execution_evidence_complete);
    retain_uncertain_cleanup(&mut passed, "owned descendants not proven stopped".into());
    assert_eq!(
        passed.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert!(!passed.execution_evidence_complete);
    assert!(passed.owned_tree_termination_unknown);
    assert_eq!(
        passed.cleanup_disposition,
        CompositionCleanupDisposition::Retained
    );

    let mut failed = attempt();
    failed.passed = false;
    failed.failure = Some("fixture verification failed".into());
    set_execution_outcome(&mut failed);
    assert_eq!(
        failed.execution_outcome,
        CompositionExecutionOutcome::Failed
    );
    assert!(failed.execution_evidence_complete);

    let mut no_result = attempt();
    no_result.passed = false;
    set_execution_outcome(&mut no_result);
    assert_eq!(
        no_result.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert!(!no_result.execution_evidence_complete);
}

#[test]
fn no_worktree_refusal_requires_exact_whitelist_and_absent_effects() {
    let mut record = attempt();
    record.passed = false;
    record.execution_outcome = CompositionExecutionOutcome::Failed;
    record.execution_evidence_complete = true;
    record.cleanup_disposition = CompositionCleanupDisposition::Cleaned;
    record.cleanup = Some(CompositionCleanup {
        attempted: false,
        removed: true,
        error: None,
    });
    for reason in [
        "required_checks_empty",
        "invalid_composition_command_graph",
        "unbound_runtime_environment_override",
        "precondition_failed:",
        "precondition_failed:実行不可",
        "unsafe_deferred_cleanup_retry:",
        "unsafe_deferred_cleanup_retry:未確認",
    ] {
        record.failure = Some(reason.into());
        assert!(is_no_worktree_refusal(&record), "{reason}");
    }
    for reason in [
        "required_checks_empty_extra",
        "invalid_composition_command_graph:",
        "precondition_failed",
        "precondition_failure:",
        "xunsafe_deferred_cleanup_retry:",
        "precondition_failed：",
    ] {
        record.failure = Some(reason.into());
        assert!(!is_no_worktree_refusal(&record), "{reason}");
    }
    record.failure = Some("required_checks_empty".into());
    record.active_process_group_id = Some(42);
    assert!(!is_no_worktree_refusal(&record));
    record.active_process_group_id = None;
    record.isolated_worktree = "/retained-worktree".into();
    assert!(!is_no_worktree_refusal(&record));
    record.isolated_worktree.clear();
    record.cleanup.as_mut().unwrap().attempted = true;
    assert!(!is_no_worktree_refusal(&record));
}

#[test]
fn raw_outcome_unknown_reasons_and_exact_terminal_node_are_not_interchangeable() {
    let mut record = attempt();
    let mut complete = failed_record(true, Some(0), None, false);
    complete.passed = true;
    record.execution_records.push(complete.clone());
    record.active_execution_node = Some("fixture-node".into());
    record.active_process_group_id = Some(42);
    set_execution_outcome(&mut record);
    assert_eq!(
        record.execution_outcome,
        CompositionExecutionOutcome::Passed
    );
    record.active_execution_node = Some("other-node".into());
    set_execution_outcome(&mut record);
    assert_eq!(
        record.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert!(!record.execution_evidence_complete);
    record.active_execution_node = Some("fixture-node".into());
    record.execution_records[0].reused = true;
    set_execution_outcome(&mut record);
    assert_eq!(
        record.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    record.execution_records[0].reused = false;
    record.active_process_group_id = None;
    record.active_execution_node = None;
    for reason in [
        "in_progress",
        "verifier_process_state_unknown:",
        "verifier_process_state_unknown:未確認",
        "composition_execution_result_unknown:実行",
    ] {
        record.failure = Some(reason.into());
        set_execution_outcome(&mut record);
        assert_eq!(
            record.execution_outcome,
            CompositionExecutionOutcome::Unknown,
            "{reason}"
        );
        assert!(!record.execution_evidence_complete);
    }
    record.failure = Some("verifier_process_state_unknown".into());
    record.passed = false;
    set_execution_outcome(&mut record);
    assert_eq!(
        record.execution_outcome,
        CompositionExecutionOutcome::Failed
    );
    assert!(record.execution_evidence_complete);
}

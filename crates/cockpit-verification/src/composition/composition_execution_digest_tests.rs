use super::composition_outcome_adapter_tests::{attempt, failed_record};
use super::*;

fn supervised_attempt() -> CompositionAttempt {
    let mut attempt = attempt();
    let fingerprint = CompositionProcessIdentity {
        process_id: 41,
        start_time_ticks: None,
        process_group_id: None,
        session_id: None,
    };
    let digest = Digest::sha256_bytes(b"execution digest fixture");
    attempt.supervisor_receipt = Some(CompositionSupervisorReceipt {
        schema_version: 1,
        backend: CompositionSupervisorBackend::UnixProcessGroup,
        attempt_id: attempt.attempt_id.clone(),
        run_nonce: "fixture".into(),
        generation: 1,
        registered_scope: None,
        owner: fingerprint.clone(),
        supervisor: fingerprint,
        linux_boot_id: None,
        environment_digest: digest.clone(),
        runtime_version: attempt.binding.verifier.runtime_version.clone(),
        runtime_digest: attempt.binding.verifier.runtime_digest.clone(),
        repository_id: attempt.binding.repository_id.clone(),
        target_sha: attempt.binding.target_sha.clone(),
        snapshot_digest: digest.clone(),
        command_plan_digest: digest.clone(),
        input_environment_digest: digest,
        execution_records_digest: execution_records_digest(&[]),
        descendants_reaped_to_echild: false,
    });
    attempt
}

fn assert_persisted_digest(
    root: &Path,
    attempt: &CompositionAttempt,
    expected: &[CompositionExecutionRecord],
) {
    persist_attempt(root, attempt).unwrap();
    let stored: CompositionAttempt =
        serde_json::from_slice(&fs::read(attempt_record_path(root, &attempt.attempt_id)).unwrap())
            .unwrap();
    let wire_bytes = serde_json::to_vec(expected).unwrap();
    assert_eq!(stored.execution_records, expected);
    assert_eq!(
        stored.supervisor_receipt.unwrap().execution_records_digest,
        Digest::sha256_bytes(&wire_bytes),
    );
}

#[test]
fn live_prefix_encodes_each_row_once_and_preserves_every_persisted_receipt() {
    let root = tempfile::tempdir().unwrap();
    let mut attempt = supervised_attempt();
    let mut succeeded = failed_record(true, Some(0), None, false);
    succeeded.passed = true;
    succeeded.args = vec!["path with spaces".into(), "quote \" and slash \\".into()];
    succeeded.stdout = "中\n🙂\r\t\0".into();
    let mut reused = succeeded.clone();
    reused.node_id = "reused".into();
    reused.spawned = false;
    reused.reused = true;
    reused.predecessor_attempt_id = Some("previous-attempt".into());
    let mut failed = failed_record(true, Some(7), None, false);
    failed.node_id = "nonzero".into();
    let mut signaled = failed_record(true, None, Some(15), false);
    signaled.node_id = "signaled".into();
    let mut timeout = failed_record(true, None, None, true);
    timeout.node_id = "timed-out".into();
    let mut unknown = failed_record(true, None, None, false);
    unknown.node_id = "unknown".into();
    unknown.stderr = "no terminal observation".into();
    let expected = [succeeded, reused, failed, signaled, timeout, unknown];
    assert_eq!(
        execution_records_digest(&[]).as_str(),
        "sha256:4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945"
    );
    assert_eq!(
        execution_records_digest(&expected[..1]).as_str(),
        "sha256:e8cf8c04b49fd66b29cb818aec8a891f0127d488a987acec63487dd003104409"
    );
    assert_persisted_digest(root.path(), &attempt, &[]);
    let mut writer = LiveExecutionRecordsDigest::default();
    EXECUTION_DIGEST_ENCODING_WORK.with(|work| work.set((0, 0)));
    for (index, record) in expected.iter().enumerate() {
        writer.append(&mut attempt, record.clone());
        assert_persisted_digest(root.path(), &attempt, &expected[..=index]);
    }
    let expected_bytes = expected
        .iter()
        .map(|record| serde_json::to_vec(record).unwrap().len())
        .sum();
    assert_eq!(
        EXECUTION_DIGEST_ENCODING_WORK.with(std::cell::Cell::get),
        (expected.len(), expected_bytes),
        "the live digest writer must encode each row only once",
    );
}

#[test]
fn live_prefix_reloads_exact_rows_and_inactive_writer_does_no_digest_work() {
    let root = tempfile::tempdir().unwrap();
    let mut attempt = supervised_attempt();
    let mut writer = LiveExecutionRecordsDigest::default();
    let first = failed_record(true, Some(7), None, false);
    let second = failed_record(true, None, Some(15), false);
    writer.append(&mut attempt, first);
    let mut restored = {
        let bytes = serde_json::to_vec_pretty(&attempt).unwrap();
        serde_json::from_slice::<CompositionAttempt>(&bytes).unwrap()
    };
    restored.execution_records[0].stdout = "independently bound alternate prefix".into();
    restored
        .supervisor_receipt
        .as_mut()
        .unwrap()
        .execution_records_digest = execution_records_digest(&restored.execution_records);
    let expected = [restored.execution_records[0].clone(), second.clone()];
    writer.append(&mut restored, second.clone());
    assert_persisted_digest(root.path(), &restored, &expected);

    let mut cold_writer = LiveExecutionRecordsDigest::default();
    let mut cold = attempt;
    cold_writer.append(&mut cold, second.clone());
    assert_persisted_digest(root.path(), &cold, &cold.execution_records);

    let mut unsupervised = super::composition_outcome_adapter_tests::attempt();
    EXECUTION_DIGEST_ENCODING_WORK.with(|work| work.set((0, 0)));
    writer.append(&mut unsupervised, second.clone());
    assert_eq!(unsupervised.execution_records, [second]);
    assert!(writer.prefix.is_none());
    assert_eq!(
        EXECUTION_DIGEST_ENCODING_WORK.with(std::cell::Cell::get),
        (0, 0)
    );
}

#[test]
fn unknown_execution_publishes_exact_prefix_without_releasing_custody() {
    let root = tempfile::tempdir().unwrap();
    let mut attempt = supervised_attempt();
    let mut writer = LiveExecutionRecordsDigest::default();
    attempt.active_execution_node = Some("fixture-node".into());
    attempt.owner_pid = Some(41);
    let fingerprint = ProcessGroupLeaderIdentity {
        leader_pid: 42,
        leader_start_time_ticks: 85,
        process_group_id: 42,
        session_id: 43,
    };
    let record = failed_record(true, None, None, false);
    let mut cleanup_uncertainty = None;
    assert!(!accept_node_execution(
        &mut attempt,
        NodeExecution {
            record: record.clone(),
            result_unavailable: true,
            cleanup_uncertainty: Some(NodeCleanupUncertainty::Other(
                "no terminal observation".into()
            )),
            custody: Some(NodeProcessCustody {
                group_id: 42,
                identity: Some(fingerprint.clone()),
            }),
        },
        &mut cleanup_uncertainty,
        &mut writer,
    ));
    attempt.passed = false;
    set_execution_outcome(&mut attempt);
    retain_uncertain_cleanup(&mut attempt, cleanup_uncertainty.unwrap().reason());
    assert_eq!(
        attempt.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert_eq!(
        attempt.cleanup_disposition,
        CompositionCleanupDisposition::Retained
    );
    assert_eq!(
        attempt.active_process_group_identity.as_ref(),
        Some(&fingerprint)
    );
    assert_persisted_digest(root.path(), &attempt, &[record]);
    let path = attempt_record_path(root.path(), &attempt.attempt_id);
    let before = fs::read(&path).unwrap();
    update_active_process_record(
        root.path(),
        &attempt.attempt_id,
        41,
        "fixture-node",
        42,
        false,
    )
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn scoped_child_receipt_requires_matching_initial_registration() {
    let mut child = supervised_attempt();
    let owner = "WI-B".to_owned();
    let provider = "WI-A".to_owned();
    child.binding.participant_work_items = vec![provider.clone(), owner.clone()];
    child.binding.participant_heads = vec![child.binding.target_sha.clone(); 2];
    child.binding.contract_digests = vec![child.binding.repository_id.clone(); 2];
    child.binding.verifier.capability = cockpit_protocol::COLLABORATION_CAPABILITY.into();
    let receipt = child.supervisor_receipt.as_mut().unwrap();
    receipt.registered_scope = Some(CompositionRegisteredScope {
        owner_work_item_id: owner.clone(),
        participant_generations: BTreeMap::from([
            (provider.clone(), receipt.generation),
            (owner, receipt.generation),
        ]),
    });
    let registration = receipt.clone();
    let attempt_id = child.attempt_id.clone();
    let matched = |actual: CompositionAttempt, registrations| {
        CompositionParentCatalog::from_native_observations(vec![actual], Vec::new())
            .unwrap()
            .with_native_registrations(registrations)
            .unwrap()
            .view_for_attempt(&attempt_id)
            .unwrap()
            .parent_context_valid
    };
    assert!(matched(child.clone(), vec![registration.clone()]));
    assert!(!matched(child.clone(), Vec::new()));
    let child_scope = child
        .supervisor_receipt
        .as_mut()
        .unwrap()
        .registered_scope
        .as_mut()
        .unwrap();
    child_scope.participant_generations.insert(provider, 2);
    assert!(!matched(child, vec![registration]));
}

#[test]
fn timed_out_node_custody_rejects_different_node_group_and_session() {
    let mut exact = supervised_attempt();
    exact.execution_outcome = CompositionExecutionOutcome::Failed;
    exact
        .execution_records
        .push(failed_record(true, None, None, true));
    exact.active_execution_node = Some("fixture-node".into());
    exact.active_process_group_id = Some(42);
    exact.active_process_group_identity = Some(ProcessGroupLeaderIdentity {
        leader_pid: 42,
        leader_start_time_ticks: 85,
        process_group_id: 42,
        session_id: 43,
    });
    let receipt = exact.supervisor_receipt.as_mut().unwrap();
    receipt.supervisor.process_group_id = Some(41);
    receipt.supervisor.session_id = Some(43);
    assert!(current_timed_out_node_custody_matches_supervisor(&exact));

    let mut another_node = exact.clone();
    another_node.active_execution_node = Some("another-node".into());
    assert!(!current_timed_out_node_custody_matches_supervisor(
        &another_node
    ));

    let mut another_group = exact.clone();
    another_group.active_process_group_id = Some(41);
    assert!(!current_timed_out_node_custody_matches_supervisor(
        &another_group
    ));

    let mut another_session = exact.clone();
    another_session
        .supervisor_receipt
        .as_mut()
        .unwrap()
        .supervisor
        .session_id = Some(44);
    assert!(!current_timed_out_node_custody_matches_supervisor(
        &another_session
    ));

    let mut supervisor_group = exact.clone();
    supervisor_group
        .supervisor_receipt
        .as_mut()
        .unwrap()
        .supervisor
        .process_group_id = Some(42);
    assert!(!current_timed_out_node_custody_matches_supervisor(
        &supervisor_group
    ));

    let mut unobserved_supervisor_group = exact.clone();
    unobserved_supervisor_group
        .supervisor_receipt
        .as_mut()
        .unwrap()
        .supervisor
        .process_group_id = None;
    assert!(!current_timed_out_node_custody_matches_supervisor(
        &unobserved_supervisor_group
    ));

    let mut unobserved_leader = exact.clone();
    unobserved_leader
        .active_process_group_identity
        .as_mut()
        .unwrap()
        .leader_start_time_ticks = 0;
    assert!(!current_timed_out_node_custody_matches_supervisor(
        &unobserved_leader
    ));
}

use super::*;
use cockpit_protocol::CompositionBinding;
use cockpit_verification::composition::{
    CompositionCleanup, CompositionCommand, CompositionExecutionRecord, CompositionIdentity,
    ReuseDecision, ReuseDecisionKind,
};
use cockpit_verification::{
    CompositionParentCatalog, CompositionParentCleanup, CompositionParentEvent,
    CompositionParentIdentity, CompositionParentObservation,
};

fn native_catalog_fixture_root() -> tempfile::TempDir {
    let parent = std::env::temp_dir()
        .canonicalize()
        .expect("canonical native catalog fixture parent");
    tempfile::tempdir_in(parent).expect("native catalog fixture root")
}

fn digest(text: &str) -> Digest {
    Digest::sha256_bytes(text.as_bytes())
}

fn fixture(nonce: &str, timestamp: u128) -> (CompositionParentIdentity, CompositionAttempt) {
    let binding = CompositionBinding {
        schema_version: 1,
        repository_id: digest("fixture-repository"),
        binding_id: "fixture".into(),
        target_branch: "main".into(),
        target_sha: "a".repeat(40),
        participant_work_items: vec!["WI-PARENT-FIXTURE".into()],
        participant_heads: vec!["b".repeat(40)],
        contract_digests: vec![digest("contract")],
        verifier: RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            runtime_digest: digest("synthetic-fixture-runtime"),
            capability: cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY.into(),
        },
    };
    let command = CompositionCommand {
        node_id: "node".into(),
        program: "true".into(),
        args: Vec::new(),
        depends_on: Vec::new(),
        environment: Default::default(),
        input_paths: Vec::new(),
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    };
    let input = CompositionInput {
        repository_root: "/synthetic/repository".into(),
        state_dir: "/synthetic/state".into(),
        binding: binding.clone(),
        identity: CompositionIdentity::default(),
        commands: vec![command],
        reusable_node_ids: Vec::new(),
        preconditions: Vec::new(),
        timeout_seconds: 1,
    };
    let attempt_id = new_supervised_composition_attempt_id(&input, nonce);
    let owner = cockpit_verification::CompositionProcessIdentity {
        process_id: 100,
        start_time_ticks: Some(10),
        process_group_id: Some(100),
        session_id: Some(100),
    };
    let supervisor = cockpit_verification::CompositionProcessIdentity {
        process_id: 200,
        start_time_ticks: Some(20),
        process_group_id: Some(100),
        session_id: Some(100),
    };
    let mut receipt = CompositionSupervisorReceipt {
        schema_version: 1,
        backend: CompositionSupervisorBackend::LinuxSubreaper,
        attempt_id: attempt_id.clone(),
        run_nonce: nonce.into(),
        generation: 1,
        registered_scope: None,
        owner: owner.clone(),
        supervisor: supervisor.clone(),
        linux_boot_id: Some("fixture-boot".into()),
        environment_digest: digest("environment"),
        runtime_version: binding.verifier.runtime_version.clone(),
        runtime_digest: binding.verifier.runtime_digest.clone(),
        repository_id: binding.repository_id.clone(),
        target_sha: binding.target_sha.clone(),
        snapshot_digest: digest("tree"),
        command_plan_digest: cockpit_verification::composition_commands_digest(&input.commands),
        input_environment_digest: input.command_environment_digest(),
        execution_records_digest: execution_records_digest(&[]),
        descendants_reaped_to_echild: false,
    };
    let identity = CompositionParentIdentity {
        attempt_id: attempt_id.clone(),
        run_nonce: nonce.into(),
        binding: binding.clone(),
        launch_input_identity: input.identity.clone(),
        generation: 1,
        owner,
        child_pid: supervisor.process_id,
        observed_supervisor: Some(supervisor),
        registered_receipt: Some(receipt.clone()),
        command_plan_digest: receipt.command_plan_digest.clone(),
        input_environment_digest: receipt.input_environment_digest.clone(),
        attempt_started_at_unix_nanos: timestamp,
    };
    let records = vec![CompositionExecutionRecord {
        node_id: "node".into(),
        program: "true".into(),
        args: Vec::new(),
        identity_digest: digest("node-identity"),
        spawned: true,
        reused: false,
        passed: true,
        exit_code: Some(0),
        termination_signal: None,
        stdout: "saved-child-output".into(),
        stderr: "saved-child-stderr".into(),
        output_digest: digest("output"),
        timed_out: false,
        predecessor_attempt_id: None,
    }];
    receipt.execution_records_digest = execution_records_digest(&records);
    receipt.descendants_reaped_to_echild = true;
    let mut execution_identity = input.identity;
    execution_identity.command_digest = receipt.command_plan_digest.clone();
    let child = CompositionAttempt {
        schema_version: 3,
        attempt_id,
        binding,
        identity: execution_identity,
        preconditions: Vec::new(),
        isolated_worktree: "/synthetic/owned-worktree".into(),
        text_conflicts: Vec::new(),
        execution_records: records,
        processes_spawned: 1,
        reuse_decision: ReuseDecision {
            kind: ReuseDecisionKind::Execute,
            reason: "synthetic fixture".into(),
            predecessor_attempt_id: None,
        },
        passed: true,
        failure: None,
        execution_outcome: CompositionExecutionOutcome::Passed,
        execution_evidence_complete: true,
        supervisor_receipt: Some(receipt),
        cleanup_disposition: CompositionCleanupDisposition::Cleaned,
        owner_termination_signal: None,
        cleanup: Some(CompositionCleanup {
            attempted: true,
            removed: true,
            error: None,
        }),
        recorded_at_unix_nanos: timestamp + 1,
        owner_pid: Some(200),
        process_observation_schema_version: 1,
        active_execution_node: None,
        active_process_group_id: None,
        active_process_group_identity: None,
        owned_tree_termination_unknown: false,
    };
    (identity, child)
}

fn failure(identity: &CompositionParentIdentity, phase: &str) -> CompositionParentObservation {
    CompositionParentObservation::new(
        identity.clone(),
        CompositionParentEvent::Failure {
            phase: phase.into(),
            diagnostic: format!("injected-{phase}"),
            release_may_have_been_delivered: true,
        },
        identity.attempt_started_at_unix_nanos + 2,
    )
    .expect("typed synthetic failure")
}

fn cleanup(
    identity: &CompositionParentIdentity,
    failure: &CompositionParentObservation,
) -> CompositionParentObservation {
    CompositionParentObservation::new(
        identity.clone(),
        CompositionParentEvent::Cleanup {
            failure_observation_id: failure.observation_id.clone(),
            facts: CompositionParentCleanup {
                child_reaped: Some(true),
                exit_code: Some(0),
                termination_signal: None,
                actions: Vec::new(),
                diagnostic: None,
            },
        },
        identity.attempt_started_at_unix_nanos + 3,
    )
    .expect("typed synthetic cleanup")
}

fn child_record_name(attempt_id: &str) -> String {
    let encoded = attempt_id
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("composition-{encoded}.json")
}

fn write_child(store: &NativeCompositionParentStore, child: &CompositionAttempt) -> Vec<u8> {
    let bytes = serde_json::to_vec_pretty(child).expect("child bytes");
    store
        .compositions
        .write(child_record_name(&child.attempt_id), &bytes)
        .expect("synthetic child record");
    bytes
}

fn capacity_launch(binding_id: String) -> CompositionSupervisorLaunch {
    let (identity, _) = fixture("capacity-nonce", 10);
    let mut binding = identity.binding;
    binding.binding_id = binding_id;
    let input = CompositionInput {
        repository_root: "/synthetic/repository".into(),
        state_dir: "/synthetic/state".into(),
        binding,
        identity: identity.launch_input_identity,
        commands: vec![CompositionCommand {
            node_id: "node".into(),
            program: "true".into(),
            args: Vec::new(),
            depends_on: Vec::new(),
            environment: Default::default(),
            input_paths: Vec::new(),
            covered_scenarios: Vec::new(),
            covered_constraints: Vec::new(),
        }],
        reusable_node_ids: Vec::new(),
        preconditions: Vec::new(),
        timeout_seconds: 1,
    };
    CompositionSupervisorLaunch {
        repository_root: input.repository_root.clone(),
        work_item_id: "WI-PARENT-FIXTURE".into(),
        generation: 1,
        registered_scope: None,
        attempt_id: new_supervised_composition_attempt_id(&input, "capacity-nonce"),
        run_nonce: "capacity-nonce".into(),
        owner: identity.owner,
        runtime_version: input.binding.verifier.runtime_version.clone(),
        runtime_digest: input.binding.verifier.runtime_digest.clone(),
        input,
    }
}

#[test]
fn oversized_parent_identity_is_rejected_before_the_spawn_boundary() {
    let launch = capacity_launch("b".repeat(150_000));
    let bytes = encode_composition_frame(&launch, MAX_COMPOSITION_LAUNCH_BYTES)
        .expect("counterexample fits the independent 8MiB launch limit");
    assert!(bytes.len() < MAX_COMPOSITION_LAUNCH_BYTES);
    let identity = composition_parent_identity(&launch, 200, 10);
    let event = CompositionParentObservation::new(
        identity,
        CompositionParentEvent::Failure {
            phase: "take_pipe".into(),
            diagnostic: "original".into(),
            release_may_have_been_delivered: false,
        },
        11,
    )
    .expect("the original binding shape does not reject this ID");
    assert!(
        serde_json::to_vec_pretty(&event)
            .expect("untruncated record")
            .len()
            > MAX_COMPOSITION_PARENT_RECORD_BYTES as usize
    );
    let spawned = std::cell::Cell::new(false);
    let error = with_composition_parent_capacity(&launch, || {
        spawned.set(true);
        Ok(())
    })
    .expect_err("must reject before the same guard used by the real spawn");
    assert!(!spawned.get());
    assert!(error.contains("before spawn"), "{error}");
    assert_eq!(launch.input.binding.binding_id, "b".repeat(150_000));
}

#[test]
fn admitted_parent_identity_keeps_the_original_spawn_and_full_event_budget() {
    let launch = capacity_launch("normal-binding".into());
    let before = serde_json::to_vec(&launch).expect("original launch");
    let calls = std::cell::Cell::new(0);
    let value = with_composition_parent_capacity(&launch, || {
        calls.set(calls.get() + 1);
        Ok(71)
    })
    .expect("ordinary identity leaves the reserved failure and cleanup capacity");
    assert_eq!(value, 71);
    assert_eq!(calls.get(), 1);
    assert_eq!(
        serde_json::to_vec(&launch).expect("unchanged launch"),
        before
    );
    let (identity, _) = fixture("event-capacity", 10);
    let event = CompositionParentObservation::new(
        identity,
        CompositionParentEvent::Failure {
            phase: "ready_read".into(),
            diagnostic: "\0".repeat(9_000),
            release_may_have_been_delivered: true,
        },
        11,
    )
    .expect("original failure observation");
    validate_composition_parent_event_capacity(&event.facts.event)
        .expect("JSON-expanded event is within the 64KiB encoded budget");
    assert!(
        serde_json::to_vec_pretty(&event)
            .expect("full record")
            .len()
            <= MAX_COMPOSITION_PARENT_RECORD_BYTES as usize
    );
}

#[test]
fn oversized_diagnostics_are_explicit_publication_failures_without_truncation() {
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .expect("open")
        .expect("store");
    let (identity, _) = fixture("event-capacity", 10);
    let original = "\0".repeat(12_000);
    for event in [
        CompositionParentEvent::Failure {
            phase: "ready_read".into(),
            diagnostic: original.clone(),
            release_may_have_been_delivered: true,
        },
        CompositionParentEvent::Cleanup {
            failure_observation_id: digest("failure"),
            facts: CompositionParentCleanup {
                child_reaped: Some(false),
                exit_code: None,
                termination_signal: None,
                actions: vec!["SIGINT(pid=200)".into()],
                diagnostic: Some(original.clone()),
            },
        },
    ] {
        let observation = CompositionParentObservation::new(identity.clone(), event, 11)
            .expect("full typed observation is still available in memory");
        let error = store
            .publish(&observation)
            .expect_err("encoded event is too large");
        assert!(
            error.contains("event exceeds its encoded byte limit"),
            "{error}"
        );
        match &observation.facts.event {
            CompositionParentEvent::Failure { diagnostic, .. } => {
                assert_eq!(diagnostic, &original)
            }
            CompositionParentEvent::Cleanup { facts, .. } => {
                assert_eq!(facts.diagnostic.as_ref(), Some(&original))
            }
        }
        assert!(
            store
                .observations
                .as_ref()
                .expect("directory")
                .entries()
                .expect("entries")
                .next()
                .is_none(),
            "no truncated observation may be published"
        );
    }
}

fn publish_child_during_read(directory: &Dir, name: &str, bytes: &[u8]) {
    directory.write(".pending-child.tmp", bytes).unwrap();
    directory
        .rename(".pending-child.tmp", directory, name)
        .unwrap();
}

#[test]
fn outcome_catalog_rechecks_child_published_after_listing() {
    for coarse_timestamps in [false, true] {
        assert_child_published_after_listing(coarse_timestamps);
    }
}

fn assert_child_published_after_listing(coarse_timestamps: bool) {
    struct RestoreToken(Option<DirectoryChangeToken>);
    impl Drop for RestoreToken {
        fn drop(&mut self) {
            DIRECTORY_CHANGE_TOKEN_OVERRIDE.with(|token| token.set(self.0));
        }
    }

    let _restore = coarse_timestamps.then(|| {
        RestoreToken(
            DIRECTORY_CHANGE_TOKEN_OVERRIDE
                .with(|token| token.replace(Some(DirectoryChangeToken([0; 4])))),
        )
    });
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .unwrap()
        .unwrap();
    let (_, older) = fixture("older", 1);
    write_child(&store, &older);
    let (_, next) = fixture("newer", 10);
    let expected = next.attempt_id.clone();
    let filename = child_record_name(&expected);
    let mut publication = Some(serde_json::to_vec(&next).unwrap());
    AFTER_CHILD_CATALOG_READ.with_borrow_mut(|pending| {
        *pending = Some(Box::new(move |directory| {
            if let Some(bytes) = publication.take() {
                publish_child_during_read(directory, &filename, &bytes);
            }
        }));
    });
    let observed = latest_composition_attempt(root.path(), "WI-PARENT-FIXTURE");
    AFTER_CHILD_CATALOG_READ.with_borrow_mut(|pending| *pending = None);
    assert_eq!(
        observed.unwrap().unwrap().attempt_id,
        expected,
        "coarse timestamp fixture: {coarse_timestamps}"
    );
}

#[test]
fn outcome_catalog_does_not_discard_malformed_committed_child() {
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .unwrap()
        .unwrap();
    let (_, older) = fixture("older", 1);
    write_child(&store, &older);
    let mut publish = true;
    AFTER_CHILD_CATALOG_READ.with_borrow_mut(|pending| {
        *pending = Some(Box::new(move |directory| {
            if std::mem::take(&mut publish) {
                publish_child_during_read(directory, "new-child.json", b"not-json");
            }
        }));
    });
    let observed = latest_composition_attempt(root.path(), "WI-PARENT-FIXTURE");
    AFTER_CHILD_CATALOG_READ.with_borrow_mut(|pending| *pending = None);
    assert!(observed.unwrap_err().to_string().contains("expected ident"));
}

#[test]
fn outcome_catalog_continuous_writes_stay_unknown_with_recheck() {
    let root = tempfile::tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "--quiet", "--initial-branch=main"])
            .current_dir(root.path())
            .status()
            .unwrap()
            .success()
    );
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: 1,
        runtime_digest: digest("synthetic-fixture-runtime"),
    };
    let repository = GitRepository::discover(root.path()).unwrap();
    let coordination = CoordinationStore::open(
        &repository,
        RuntimeCapabilityBinding {
            schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
            runtime_version: runtime.runtime_version.clone(),
            runtime_digest: runtime.runtime_digest.clone(),
            capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
        },
    )
    .unwrap();
    let store = NativeCompositionParentStore::open(coordination.root(), true)
        .unwrap()
        .unwrap();
    let (_, older) = fixture("older", 1);
    write_child(&store, &older);

    let reads = std::rc::Rc::new(std::cell::Cell::new(0));
    let observed_reads = reads.clone();
    AFTER_CHILD_CATALOG_READ.with_borrow_mut(|pending| {
        *pending = Some(Box::new(move |directory| {
            let count = observed_reads.get() + 1;
            observed_reads.set(count);
            directory
                .write(format!(".pending-{count}.tmp"), b"not published")
                .unwrap();
        }));
    });
    let outcome = collaboration_outcome_projection(root.path(), "WI-PARENT-FIXTURE", &runtime);
    AFTER_CHILD_CATALOG_READ.with_borrow_mut(|pending| *pending = None);
    assert_eq!(reads.get(), 3);
    assert_eq!(outcome.state, "unknown");
    assert_eq!(outcome.composition_state, "unknown");
    assert_eq!(
        outcome.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert!(!outcome.execution_evidence_complete);
    assert!(outcome.reusable_checks.is_empty());
    assert_eq!(outcome.next_action, COMPOSITION_CATALOG_RECHECK);
    assert!(!outcome.human_decision_required);
}

#[test]
fn bound_execution_result_survives_deferred_cleanup_but_is_not_reusable() {
    let (_, mut child) = fixture("cleanup-deferred", 1);
    child.passed = false;
    child.failure = Some("composition_cleanup_deferred".into());
    child.cleanup = Some(cockpit_verification::composition::CompositionCleanup {
        attempted: true,
        removed: false,
        error: Some("fixture_injected_cleanup_failure".into()),
    });
    child.cleanup_disposition = CompositionCleanupDisposition::Deferred;
    let facts = composition_facts(&child, "unknown".into());
    assert_eq!(facts.execution_outcome, CompositionExecutionOutcome::Passed);
    assert!(facts.execution_evidence_complete);
    assert_eq!(facts.cleanup_state, "deferred");
    assert_eq!(facts.composition_state, "passed");
    assert!(!child.is_coherent_successful_terminal());
    let mut tampered = child.clone();
    tampered.execution_records[0].stdout.push_str("tampered");
    assert_eq!(
        composition_facts(&tampered, "unknown".into()).composition_state,
        "unknown"
    );
    child.owned_tree_termination_unknown = true;
    assert_eq!(
        composition_facts(&child, "unknown".into()).composition_state,
        "unknown"
    );
}

#[test]
fn unknown_composition_without_supervisor_receipt_does_not_offer_tracking() {
    let (_, mut attempt) = fixture("held-without-receipt", 10);
    attempt.supervisor_receipt = None;
    attempt.execution_outcome = CompositionExecutionOutcome::Unknown;
    let view = cockpit_verification::CompositionParentView {
        attempt_id: attempt.attempt_id.clone(),
        binding: attempt.binding.clone(),
        recorded_at_unix_nanos: attempt.recorded_at_unix_nanos,
        child_attempt: Some(attempt),
        parent_failures: Vec::new(),
        parent_cleanup: Vec::new(),
        parent_context_valid: true,
    };
    let (next, human) = composition_recovery_guidance(&view, None, None, false);
    assert!(!human, "{next}");
    assert!(!next.contains("track-unknown-composition"), "{next}");
    assert!(next.contains("will not repeat"), "{next}");
    assert!(next.contains("Independent work can continue"), "{next}");
    assert!(next.contains("next normal Outcome read"), "{next}");
}

#[test]
fn durable_parent_fault_distinguishes_no_dispatch_from_unknown_execution() {
    for release_may_have_been_delivered in [false, true] {
        let root = native_catalog_fixture_root();
        let store = NativeCompositionParentStore::open(root.path(), true)
            .expect("open")
            .expect("store");
        let (identity, _) = fixture("parent-fault-no-child", 10);
        let fault = CompositionParentObservation::new(
            identity.clone(),
            CompositionParentEvent::Failure {
                phase: "reply_eof".into(),
                diagnostic: "injected supervisor EOF before durable child result".into(),
                release_may_have_been_delivered,
            },
            12,
        )
        .expect("fault");
        store.publish(&fault).expect("record fault");
        store
            .publish(&cleanup(&identity, &fault))
            .expect("record reaped child");
        let view = latest_composition_attempt(root.path(), "WI-PARENT-FIXTURE")
            .expect("re-read original Work Item")
            .expect("durable fault");
        assert!(view.child_attempt.is_none());
        let (next, human) = composition_recovery_guidance(&view, None, None, false);
        assert!(!human, "{next}");
        assert!(next.contains(&identity.attempt_id), "{next}");
        if release_may_have_been_delivered {
            assert!(next.contains("will not repeat"), "{next}");
            assert!(!next.contains("normal composition invocation"), "{next}");
        } else {
            assert!(next.contains("normal composition invocation"), "{next}");
        }
    }
}

#[test]
fn saved_success_then_each_parent_failure_stays_unknown_in_both_consumers() {
    for phase in [
        "reply_eof",
        "reply_partial",
        "reply_trailing",
        "worker_nonzero",
        "abort_mismatch",
        "missing_attempt",
        "ownership_mismatch",
    ] {
        let root = native_catalog_fixture_root();
        let store = NativeCompositionParentStore::open(root.path(), true)
            .expect("open")
            .expect("store");
        let (identity, child) = fixture("first-nonce", 10);
        let original = write_child(&store, &child);
        let observation = failure(&identity, phase);
        store.publish(&observation).expect("append known failure");
        store
            .publish(&cleanup(&identity, &observation))
            .expect("append real cleanup separately");
        let catalog =
            load_native_composition_parent_catalog(root.path()).expect("shared cap reader");
        let kernel = catalog
            .latest_for_binding(&child.binding)
            .expect("kernel latest");
        let projection = latest_composition_attempt(root.path(), "WI-PARENT-FIXTURE")
            .expect("projection")
            .expect("latest");
        for view in [kernel, projection] {
            assert!(!view.parent_context_valid, "{phase} became reusable");
            let raw = view.child_attempt.expect("retained raw execution");
            assert!(raw.passed);
            assert_eq!(raw.execution_outcome, CompositionExecutionOutcome::Passed);
            assert_eq!(raw.execution_records, child.execution_records);
            assert_eq!(
                raw.cleanup_disposition,
                CompositionCleanupDisposition::Cleaned
            );
            assert!(
                raw.supervisor_receipt
                    .as_ref()
                    .expect("receipt")
                    .descendants_reaped_to_echild
            );
            assert!(
                !raw.owned_tree_termination_unknown,
                "do not falsify known tree facts"
            );
            assert_eq!(serde_json::to_vec_pretty(&raw).expect("same raw"), original);
        }
    }
}

#[test]
fn late_child_write_cannot_erase_parent_failure_or_fall_back_to_older_success() {
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .expect("open")
        .expect("store");
    let (_, older) = fixture("older", 1);
    write_child(&store, &older);
    let (identity, later) = fixture("later", 10);
    store
        .publish(&failure(&identity, "partial"))
        .expect("failure before child publication");
    assert_eq!(
        store
            .catalog()
            .expect("view")
            .latest_for_work_item("WI-PARENT-FIXTURE")
            .expect("latest")
            .attempt_id,
        later.attempt_id
    );
    let original = write_child(&store, &later);
    let view = store
        .catalog()
        .expect("view")
        .latest_for_binding(&later.binding)
        .expect("latest");
    assert_eq!(view.attempt_id, later.attempt_id);
    assert!(!view.parent_context_valid);
    assert_eq!(
        serde_json::to_vec_pretty(&view.child_attempt.expect("raw")).expect("bytes"),
        original
    );
}

#[test]
fn exact_observation_is_idempotent_and_new_nonce_supersedes_without_rewriting_old() {
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .expect("open")
        .expect("store");
    let (identity, child) = fixture("first", 10);
    let original = write_child(&store, &child);
    let event = failure(&identity, "worker_exit");
    store.publish(&event).expect("first");
    store.publish(&event).expect("idempotent");
    store.publish(&cleanup(&identity, &event)).expect("cleanup");
    let (_, next) = fixture("fresh-new-nonce", 20);
    write_child(&store, &next);
    let catalog = store.catalog().expect("catalog");
    let selected = catalog.latest_for_binding(&next.binding).expect("latest");
    assert_eq!(selected.attempt_id, next.attempt_id);
    assert!(selected.parent_context_valid);
    let old = catalog.view_for_attempt(&child.attempt_id).expect("old");
    assert!(!old.parent_context_valid);
    assert_eq!(
        serde_json::to_vec_pretty(&old.child_attempt.expect("raw")).expect("bytes"),
        original
    );
}

#[test]
fn corrupt_conflicting_or_nonregular_observations_never_fall_back_to_success() {
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .expect("open")
        .expect("store");
    let (identity, child) = fixture("first", 10);
    write_child(&store, &child);
    let observation = failure(&identity, "eof");
    let name = format!(
        "{}.json",
        observation
            .observation_id
            .to_string()
            .strip_prefix("sha256:")
            .expect("digest")
    );
    let records = store.observations.as_ref().expect("records");
    records
        .write(&name, b"malformed")
        .expect("real conflicting destination");
    assert!(store.publish(&observation).is_err());
    assert!(store.catalog().is_err());
    records
        .remove_file(&name)
        .expect("fixture-owned fault file");
    records.create_dir(&name).expect("nonregular fixture");
    assert!(store.catalog().is_err());
}

#[test]
fn observation_binding_tamper_and_orphan_cleanup_are_rejected() {
    let (identity, child) = fixture("first", 10);
    let event = failure(&identity, "partial");
    let mut tampered = event.clone();
    tampered.facts.identity.run_nonce = "foreign".into();
    assert!(
        CompositionParentCatalog::from_native_observations(vec![child.clone()], vec![tampered])
            .is_err()
    );
    let orphan = cleanup(&identity, &event);
    assert!(
        CompositionParentCatalog::from_native_observations(vec![child.clone()], vec![orphan])
            .is_err()
    );
    let mut foreign = identity.clone();
    foreign.owner.process_id += 1;
    foreign
        .registered_receipt
        .as_mut()
        .expect("bound receipt")
        .owner = foreign.owner.clone();
    let conflict = failure(&foreign, "exit");
    assert!(
        CompositionParentCatalog::from_native_observations(vec![child], vec![event, conflict])
            .is_err()
    );
}

#[test]
fn failed_parent_ancestor_also_blocks_a_reused_descendant_view() {
    let (identity, first) = fixture("first", 10);
    let (_, mut next) = fixture("next", 20);
    next.execution_records[0].spawned = false;
    next.execution_records[0].reused = true;
    next.execution_records[0].predecessor_attempt_id = Some(first.attempt_id.clone());
    next.processes_spawned = 0;
    next.supervisor_receipt
        .as_mut()
        .expect("receipt")
        .execution_records_digest = execution_records_digest(&next.execution_records);
    let catalog = CompositionParentCatalog::from_native_observations(
        vec![first, next.clone()],
        vec![failure(&identity, "exit")],
    )
    .expect("catalog");
    let view = catalog.latest_for_binding(&next.binding).expect("latest");
    assert!(!view.parent_context_valid);
    assert!(
        view.child_attempt.expect("raw").passed,
        "do not forge old Unknown"
    );
}

#[cfg(unix)]
#[test]
fn publication_failure_retains_in_memory_facts_and_never_claims_durable_unknown() {
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .expect("store")
        .expect("present");
    let (mut identity, mut raw) = fixture("publication-fault", 10);
    let mut fixture_child = super::composition_unix_channel_tests::FixtureChild::new("normal");
    let child = &mut fixture_child.child;
    let pid = child.id();
    let status =
        match finish_composition_child_until(child, Instant::now() + Duration::from_secs(1)) {
            Ok(status) => status,
            Err(error) => {
                let cleanup =
                    cleanup_owned_composition_child(child, Instant::now() + Duration::from_secs(2));
                panic!("fixture did not exit: {error}; {cleanup:?}");
            }
        };
    fixture_child.reaped = true;
    identity.child_pid = pid;
    identity
        .observed_supervisor
        .as_mut()
        .expect("synthetic identity")
        .process_id = pid;
    identity
        .registered_receipt
        .as_mut()
        .expect("synthetic receipt")
        .supervisor
        .process_id = pid;
    raw.supervisor_receipt
        .as_mut()
        .expect("receipt")
        .supervisor
        .process_id = pid;
    raw.owner_pid = Some(pid);
    let original = write_child(&store, &raw);
    BEFORE_PARENT_OBSERVATION_PUBLISH.with_borrow_mut(|pending| {
        *pending = Some(Box::new(|directory, name| {
            directory
                .write(name, b"conflicting fixture-owned bytes")
                .expect("publication conflict injection");
        }));
    });
    let error = record_failed_parent_operation(
        root.path(),
        &mut fixture_child.child,
        identity,
        "worker_nonzero",
        true,
        Some(status),
        recovery_error("injected parent terminal failure".into()),
    );
    let CollaborationExecutionError::ParentObservationPublication {
        observations,
        message,
    } = error
    else {
        panic!("publication failure was not preserved");
    };
    assert!(message.contains("failure observation publication failed"));
    assert_eq!(observations.len(), 2);
    assert!(
        observations
            .iter()
            .all(|observation| !observation.facts.passed)
    );
    assert!(
        matches!(&observations[1].facts.event, CompositionParentEvent::Cleanup { facts, .. }
        if facts.child_reaped == Some(true) && facts.actions.is_empty())
    );
    assert!(
        store.catalog().is_err(),
        "conflicting/orphan facts cannot expose old success"
    );
    let bytes = store
        .compositions
        .read(format!(
            "composition-{}.json",
            raw.attempt_id
                .bytes()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ))
        .expect("old raw remains");
    assert_eq!(bytes, original);
}

#[cfg(unix)]
#[test]
fn fifo_observation_is_rejected_without_waiting_for_a_peer() {
    use std::os::unix::ffi::OsStrExt;
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .expect("open")
        .expect("store");
    let path = store.path.join("parent-observations/fifo.json");
    let cpath = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("path");
    assert_eq!(unsafe { libc::mkfifo(cpath.as_ptr(), 0o600) }, 0);
    let started = Instant::now();
    assert!(store.catalog().is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[cfg(unix)]
#[test]
fn observation_directory_replacement_is_not_a_successful_publication() {
    let root = native_catalog_fixture_root();
    let store = NativeCompositionParentStore::open(root.path(), true)
        .expect("open")
        .expect("store");
    let (identity, _) = fixture("first", 10);
    let path = store.path.join("parent-observations");
    fs::rename(&path, store.path.join("retained-original-observations"))
        .expect("retain fixture original");
    fs::create_dir(&path).expect("replacement");
    assert!(store.publish(&failure(&identity, "publication")).is_err());
}

#[test]
fn supervisor_registration_staging_name_is_portable_without_changing_the_receipt_name() {
    let directory = Path::new("fixture/supervisors");
    let path = supervisor_registration_path(directory, "composition-sha256:attempt");
    let nonce = new_composition_run_nonce();
    let temporary = supervisor_registration_staging_path(&path, &nonce);
    let hex = nonce.strip_prefix("sha256:").unwrap();
    let digest = Digest::sha256_bytes(b"composition-sha256:attempt");
    let stem = digest.as_str().replacen(':', "-", 1);
    assert_eq!(
        temporary,
        directory.join(format!("{stem}.sha256-{hex}.tmp"))
    );
    assert_eq!(path, directory.join(format!("{stem}.json")));
}

#[test]
fn composition_snapshot_accepts_exact_commit_bytes_but_not_a_tree_as_target() {
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(repo.path())
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_ascii_end()
            .to_owned()
    };
    git(&["init", "--quiet"]);
    git(&[
        "-c",
        "user.name=Synthetic",
        "-c",
        "user.email=synthetic@example.invalid",
        "-c",
        "commit.gpgSign=false",
        "commit",
        "--allow-empty",
        "--quiet",
        "-m",
        "fixture",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let tree = git(&["rev-parse", "HEAD^{tree}"]);
    let (_, attempt) = fixture("snapshot-identity", 100);
    let mut input = CompositionInput {
        repository_root: repo.path().into(),
        state_dir: repo.path().join("unused"),
        binding: attempt.binding,
        identity: CompositionIdentity::default(),
        commands: Vec::new(),
        reusable_node_ids: Vec::new(),
        preconditions: Vec::new(),
        timeout_seconds: 1,
    };
    let deadline = || Instant::now() + Duration::from_secs(5);
    input.binding.target_sha = head.clone();
    assert_eq!(
        target_snapshot_digest(&input, deadline()).unwrap(),
        digest(&tree)
    );
    input.binding.target_sha = tree;
    assert!(
        target_snapshot_digest(&input, deadline()).is_err(),
        "tree object is not a commit"
    );
    input.binding.target_sha = "a".repeat(head.len());
    assert!(
        target_snapshot_digest(&input, deadline()).is_err(),
        "missing object"
    );
    git(&[
        "-c",
        "user.name=Synthetic",
        "-c",
        "user.email=synthetic@example.invalid",
        "tag",
        "--no-sign",
        "-a",
        "fixture",
        "-m",
        "fixture",
    ]);
    input.binding.target_sha = git(&["rev-parse", "refs/tags/fixture"]);
    assert!(
        target_snapshot_digest(&input, deadline()).is_err(),
        "tag object is not a commit"
    );
    input.binding.target_sha = head;
    let expired = Instant::now();
    assert!(matches!(
        GitRepository::commit_tree_oid_until(repo.path(), &input.binding.target_sha, expired),
        Err(cockpit_git::GitError::CommandTimeout { timeout_ms: 0 })
    ));
    let (identity, _) = fixture("snapshot-validation", 100);
    let ready_supervisor = identity.observed_supervisor.unwrap();
    let launch = CompositionSupervisorLaunch {
        repository_root: input.repository_root.clone(),
        work_item_id: "WI-PARENT-FIXTURE".into(),
        generation: identity.generation,
        registered_scope: None,
        input: input.clone(),
        owner: identity.owner,
        attempt_id: identity.attempt_id,
        run_nonce: identity.run_nonce,
        runtime_version: input.binding.verifier.runtime_version.clone(),
        runtime_digest: input.binding.verifier.runtime_digest.clone(),
    };
    let ready = CompositionSupervisorReady {
        schema_version: 1,
        supervisor: ready_supervisor,
        runtime_version: launch.runtime_version.clone(),
        runtime_digest: launch.runtime_digest.clone(),
    };
    assert!(build_supervisor_receipt(&input, &launch, &ready, &[], expired).is_err());
    assert!(!input.state_dir.exists());
    let receipt = build_supervisor_receipt(&input, &launch, &ready, &[], deadline()).unwrap();
    persist_supervisor_registration(&input.state_dir, &receipt).unwrap();
    let expected = read_supervisor_registration(&input.state_dir, &receipt.attempt_id).unwrap();
    assert_eq!(expected.as_ref(), Some(&receipt));
    let directory = input.state_dir.join("supervisors");
    let entries: Vec<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(
        entries,
        [supervisor_registration_path(
            &directory,
            &receipt.attempt_id
        )]
    );
    let check_release = |snapshot_deadline| {
        validate_supervisor_release(
            &launch,
            &receipt,
            &ready.supervisor,
            receipt.backend,
            snapshot_deadline,
        )
    };
    check_release(deadline()).unwrap();
    assert!(check_release(expired).is_err());
    assert_eq!(
        read_supervisor_registration(&input.state_dir, &receipt.attempt_id).unwrap(),
        expected
    );
    let state_entries = fs::read_dir(&input.state_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(state_entries, [std::ffi::OsString::from("supervisors")]);
}

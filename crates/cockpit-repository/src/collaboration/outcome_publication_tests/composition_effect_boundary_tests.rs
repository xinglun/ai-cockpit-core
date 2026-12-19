use super::*;
use crate::mac_case_trace::{Case, Outcome, Role, Stage, Trace};

#[test]
fn cross_wi_composition_effect_rechecks_identity_and_budget() {
    let trace = Trace::new(Case::CompositionIdentity, Role::Parent);
    let _fixture = trace.call(Stage::FixtureLock, exclusive_composition_git_fixture);
    use std::cell::{Cell, RefCell};

    std::thread_local! {
        static STAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
        static EXPIRE: Cell<bool> = const { Cell::new(false) };
    }
    fn observe(stage: &str, instant: Instant) -> Instant {
        match stage {
            "refresh" => {
                STAGES.with_borrow_mut(|s| s.push("refresh".into()));
                DEADLINE.set(Some(instant));
                instant
            }
            "identity" => {
                STAGES.with_borrow_mut(|s| s.push("identity".into()));
                instant
            }
            "final_clock" => {
                STAGES.with_borrow_mut(|s| s.push("final_clock".into()));
                let deadline = DEADLINE.get().unwrap();
                if EXPIRE.get() { deadline } else { instant }
            }
            "fresh_projection"
            | "drift_recorded_or_checked"
            | "fresh_after_drift"
            | "pending_drift_observed" => {
                STAGES.with_borrow_mut(|s| s.push(stage.into()));
                instant
            }
            _ => panic!("unexpected observation stage: {stage}"),
        }
    }

    trace.enter(Stage::FixtureSetup);
    let root = repository();
    let git = GitRepository::discover(root.path()).unwrap();
    let mut provider = registration_with_checks(
        root.path(),
        "WI-PROVIDER",
        true,
        false,
        vec!["true provider".into()],
    );
    let mut consumer = registration_with_checks(
        root.path(),
        "WI-CONSUMER",
        false,
        true,
        vec!["true consumer".into()],
    );
    provider.runtime.capability = cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY.into();
    consumer.runtime = provider.runtime.clone();
    consumer.declaration.consumed_outcomes[0].verification_required = false;
    let store = CoordinationStore::open(&git, provider.runtime.clone()).unwrap();
    store.register(provider.clone()).unwrap();
    store.register(consumer.clone()).unwrap();
    publish_outcome(&store, "WI-PROVIDER", 1, "api").expect("publish typed synthetic Outcome");
    let input = CompositionInput {
        repository_root: root.path().into(),
        state_dir: store.root().join("compositions"),
        binding: cockpit_protocol::CompositionBinding {
            schema_version: 1,
            repository_id: consumer.repository_id.clone(),
            binding_id: "deterministic-process-effect".into(),
            target_branch: "main".into(),
            target_sha: consumer.head.clone(),
            participant_work_items: vec![
                provider.work_item_id.clone(),
                consumer.work_item_id.clone(),
            ],
            participant_heads: vec![provider.head.clone(), consumer.head.clone()],
            contract_digests: vec![
                provider.contract_digest.clone(),
                consumer.contract_digest.clone(),
            ],
            verifier: consumer.runtime.clone(),
        },
        identity: Default::default(),
        commands: ["provider", "consumer"]
            .into_iter()
            .map(|id| cockpit_verification::composition::CompositionCommand {
                node_id: id.into(),
                program: "true".into(),
                args: vec![id.into()],
                depends_on: Vec::new(),
                environment: Default::default(),
                input_paths: Vec::new(),
                covered_scenarios: Vec::new(),
                covered_constraints: Vec::new(),
            })
            .collect(),
        reusable_node_ids: Vec::new(),
        preconditions: Vec::new(),
        timeout_seconds: 1,
    };
    let scope = composition_registered_scope::observe_scope(
        &input.binding,
        "WI-CONSUMER",
        [&provider, &consumer],
    )
    .unwrap();
    trace.returned(Stage::FixtureSetup, Outcome::Ok);
    let mut iteration = 0;
    for modeled_effect in ["spawn", "accept_result"] {
        for case in [
            "current",
            "expired",
            "foreign_head",
            "stale_generation",
            "unknown_target",
        ] {
            iteration += 1;
            let boundary = trace.iteration(iteration);
            let expire = case == "expired";
            let mut tested = input.clone();
            let mut tested_scope = scope.clone();
            let expected_identity_error = match case {
                "foreign_head" => {
                    tested.binding.target_sha = "0".repeat(40);
                    Some("composition_target_head_mismatch")
                }
                "stale_generation" => {
                    tested_scope
                        .participant_generations
                        .insert("WI-PROVIDER".into(), 2);
                    Some("composition_registered_generation_changed")
                }
                "unknown_target" => {
                    tested.binding.target_branch = "absent-branch".into();
                    Some("composition_target_head_unknown")
                }
                _ => None,
            };
            EXPIRE.set(expire);
            STAGES.with_borrow_mut(Vec::clear);
            composition_supervision::COMPOSITION_OPERATION_OBSERVER.set(Some(observe));
            boundary.enter(Stage::Admitted);
            let result = with_admitted_composition_operation(
                &store,
                "WI-CONSUMER",
                1,
                CollaborationAction {
                    kind: CollaborationActionKind::Composition,
                    consumer_work_item_id: "WI-CONSUMER".into(),
                    outcomes: vec![ProviderOutcomeKey {
                        provider_work_item_id: "WI-PROVIDER".into(),
                        outcome_id: "api".into(),
                    }],
                },
                || {
                    validate_composition_identity_for_process_start(
                        &store,
                        "WI-CONSUMER",
                        1,
                        &tested,
                        &tested_scope,
                    )
                },
                || {
                    STAGES.with_borrow_mut(|s| s.push(modeled_effect.into()));
                    Ok(())
                },
            );
            composition_supervision::COMPOSITION_OPERATION_OBSERVER.set(None);
            boundary.returned(
                Stage::Admitted,
                if result.is_ok() {
                    Outcome::Ok
                } else {
                    Outcome::Err
                },
            );
            boundary.enter(Stage::Postcheck);
            let stages = STAGES.with_borrow(Clone::clone);
            let mut expected_stages = vec![
                "refresh",
                "fresh_projection",
                "drift_recorded_or_checked",
                "fresh_after_drift",
                "pending_drift_observed",
                "identity",
            ];
            if let Some(expected) = expected_identity_error {
                let failure = result.unwrap_err();
                assert!(failure.contains(expected), "{case}: {failure}");
                assert_eq!(stages, expected_stages);
            } else if expire {
                assert!(result.unwrap_err().contains("observation budget exhausted"));
                expected_stages.push("final_clock");
                assert_eq!(stages, expected_stages);
            } else {
                result.unwrap();
                expected_stages.extend(["final_clock", modeled_effect]);
                assert_eq!(stages, expected_stages);
            }
            boundary.returned(Stage::Postcheck, Outcome::Ok);
        }
    }
}

#[test]
fn unknown_only_prepare_refuses_before_launching_supervisor() {
    let _fixture = exclusive_composition_git_fixture();
    let root = repository();
    let git = GitRepository::discover(root.path()).unwrap();
    let entry = registration_with_checks(root.path(), "WI-SOLO", false, false, vec!["true".into()]);
    let store = CoordinationStore::open(&git, entry.runtime.clone()).unwrap();
    store.register(entry.clone()).unwrap();
    let requests = store.root().join("requests");
    fs::create_dir_all(&requests).unwrap();
    fs::write(requests.join("corrupt-fixture.json"), "not-json").unwrap();
    let state = store.root().join("compositions");
    let input = CompositionInput {
        repository_root: root.path().into(),
        state_dir: state.clone(),
        binding: cockpit_protocol::CompositionBinding {
            schema_version: 1,
            repository_id: entry.repository_id.clone(),
            binding_id: "unknown-only-admission-fixture".into(),
            target_branch: "main".into(),
            target_sha: entry.head.clone(),
            participant_work_items: vec![entry.work_item_id.clone()],
            participant_heads: vec![entry.head.clone()],
            contract_digests: vec![entry.contract_digest.clone()],
            verifier: entry.runtime.clone(),
        },
        identity: Default::default(),
        commands: Vec::new(),
        reusable_node_ids: Vec::new(),
        preconditions: Vec::new(),
        timeout_seconds: 1,
    };
    let result = run_admitted_composition_with_supervisor_executable(
        &store,
        "WI-SOLO",
        1,
        input,
        &root.path().join("must-not-be-resolved"),
        &[],
        CompositionLaunchOptions {
            environment: &[],
            retry_attempt: None,
        },
    );
    match result {
        Err(CollaborationExecutionError::Blocked {
            blockers, unknowns, ..
        }) => {
            assert!(blockers.is_empty());
            assert_eq!(unknowns.len(), 1);
        }
        _ => panic!("unknown-only admission did not refuse before resolving the absent supervisor"),
    }
    match fs::read_dir(&state) {
        Ok(mut entries) => assert!(entries.next().is_none()),
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
    }
}

fn report_composition_drift_admission_failure(phase: &str, error: &str) {
    use std::io::Write as _;

    if std::env::var_os("COCKPIT_MAC_FIXTURE_TRACE").as_deref() != Some(std::ffi::OsStr::new("v1"))
    {
        return;
    }
    let _ = writeln!(
        std::io::stderr().lock(),
        "{}",
        composition_drift_admission_failure_frame(phase, error),
    );
}

fn composition_drift_admission_failure_frame(phase: &str, error: &str) -> String {
    #[derive(Debug)]
    enum ErrorKind {
        AdmissionIo,
        AdmissionInvalidRecord,
        AdmissionOther,
        NotAdmitted,
        IdentityChanged,
        IdentityObservation,
        BudgetExhausted,
        CoordinationIo,
        CoordinationOther,
    }
    const RECOVERY: &str = "coordination record requires recovery: ";
    const ADMISSION: &str = "composition process-start admission failed: ";
    const IO: &str = "coordination store I/O failed at ";
    let phase = match phase {
        "initial" => "initial",
        "record" => "record",
        "post_record" => "post_record",
        "pending" => "pending",
        "before_identity" => "before_identity",
        "identity" => "identity",
        "final_clock" => "final_clock",
        _ => "unobserved",
    };
    let kind = if let Some(error) = error.strip_prefix(RECOVERY) {
        if let Some(inner) = error.strip_prefix(ADMISSION) {
            if inner.starts_with(IO) {
                ErrorKind::AdmissionIo
            } else if inner.starts_with("coordination record at ")
                && inner.contains(" is malformed: ")
            {
                ErrorKind::AdmissionInvalidRecord
            } else {
                ErrorKind::AdmissionOther
            }
        } else if error.starts_with("composition process start is not admitted: ") {
            ErrorKind::NotAdmitted
        } else if error.starts_with("composition identity changed before process start: ") {
            ErrorKind::IdentityChanged
        } else if error
            == "composition process-start observation budget exhausted; recheck Outcome before retrying"
        {
            ErrorKind::BudgetExhausted
        } else if phase == "identity" {
            ErrorKind::IdentityObservation
        } else {
            ErrorKind::CoordinationOther
        }
    } else if error.starts_with(IO) {
        ErrorKind::CoordinationIo
    } else {
        ErrorKind::CoordinationOther
    };
    format!(
        "cockpit_mac_case_v1 CompositionDrift Iteration(1) CurrentAdmissionFailure classified {phase}:{kind:?}"
    )
}

#[test]
fn composition_drift_history_does_not_reverify_unrelated_worktrees_in_strict_subreads() {
    let trace = Trace::new(Case::CompositionDrift, Role::Parent);
    let _fixture = trace.call(Stage::FixtureLock, exclusive_composition_git_fixture);
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    #[derive(Clone)]
    struct ScenarioPaths {
        provider: PathBuf,
        recovery_directory: PathBuf,
    }
    thread_local! {
        static PHASE: Cell<&'static str> = const { Cell::new("") };
        static CASE: Cell<&'static str> = const { Cell::new("") };
        static PATHS: RefCell<Option<ScenarioPaths>> = const { RefCell::new(None) };
        static OBSERVATIONS: RefCell<Vec<(&'static str, String)>> = const { RefCell::new(Vec::new()) };
    }
    fn record_registration(id: &str) {
        OBSERVATIONS.with_borrow_mut(|observations| observations.push((PHASE.get(), id.into())));
    }
    fn observe_stage(stage: &str, instant: Instant) -> Instant {
        let phase = match stage {
            "refresh" => "initial",
            "fresh_projection" => "record",
            "drift_recorded_or_checked" => "post_record",
            "fresh_after_drift" => "pending",
            "pending_drift_observed" => "before_identity",
            "identity" => "identity",
            "final_clock" => "final_clock",
            _ => panic!("unexpected composition stage: {stage}"),
        };
        PHASE.set(phase);
        if phase == "pending" {
            PATHS.with_borrow(|paths| {
                let paths = paths.as_ref().unwrap();
                match CASE.get() {
                    "provider_head_changed" => {
                        git(
                            &paths.provider,
                            &["commit", "--allow-empty", "-qm", "new provider HEAD"],
                        );
                    }
                    "provider_contract_changed" => {
                        let contract = paths
                            .provider
                            .join(".ai/work-items/active/WI-PROVIDER.contract.json");
                        let mut json: serde_json::Value =
                            serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
                        json["verification"] =
                            serde_json::json!([{"check":"true changed","required":true}]);
                        fs::write(contract, serde_json::to_vec(&json).unwrap()).unwrap();
                    }
                    "recovery_directory_error" => {
                        fs::remove_dir(&paths.recovery_directory).unwrap();
                        fs::write(&paths.recovery_directory, b"not a directory").unwrap();
                    }
                    "malformed_recovery" => {
                        fs::write(paths.recovery_directory.join("foreign.json"), b"{").unwrap();
                    }
                    _ => {}
                }
            });
        }
        instant
    }

    let mut iteration = 0;
    for case in [
        "current",
        "provider_head_changed",
        "provider_contract_changed",
        "recovery_directory_error",
        "malformed_recovery",
    ] {
        iteration += 1;
        let boundary = trace.iteration(iteration);
        boundary.enter(Stage::FixtureSetup);
        let root = repository();
        let worktrees = tempfile::tempdir().unwrap();
        let provider_path = worktrees.path().join("provider");
        let consumer_path = worktrees.path().join("consumer");
        let unrelated_path = worktrees.path().join("unrelated");
        for (path, branch) in [
            (&provider_path, "provider"),
            (&consumer_path, "consumer"),
            (&unrelated_path, "unrelated"),
        ] {
            git(
                root.path(),
                &[
                    "worktree",
                    "add",
                    "-qb",
                    branch,
                    path.to_str().unwrap(),
                    "main",
                ],
            );
            crate::attach(path).unwrap();
        }
        let git = GitRepository::discover(root.path()).unwrap();
        let mut provider = registration_with_checks(
            &provider_path,
            "WI-PROVIDER",
            true,
            false,
            vec!["true provider".into()],
        );
        let mut consumer = registration_with_checks(
            &consumer_path,
            "WI-CONSUMER",
            false,
            true,
            vec!["true consumer".into()],
        );
        let mut unrelated = registration_with_checks(
            &unrelated_path,
            "WI-UNRELATED",
            true,
            false,
            vec!["true unrelated".into()],
        );
        provider.runtime.capability = cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY.into();
        consumer.runtime = provider.runtime.clone();
        unrelated.runtime = provider.runtime.clone();
        consumer.declaration.consumed_outcomes[0].verification_required = false;
        assert_eq!(provider.repository_id, consumer.repository_id);
        assert_eq!(unrelated.repository_id, consumer.repository_id);
        let store = CoordinationStore::open(&git, provider.runtime.clone()).unwrap();
        for entry in [&provider, &consumer, &unrelated] {
            store.register(entry.clone()).unwrap();
        }
        publish_outcome(&store, "WI-PROVIDER", 1, "api").unwrap();
        publish_outcome(&store, "WI-UNRELATED", 1, "api").unwrap();
        let input = CompositionInput {
            repository_root: consumer_path.clone(),
            state_dir: store.root().join("compositions"),
            binding: cockpit_protocol::CompositionBinding {
                schema_version: 1,
                repository_id: consumer.repository_id.clone(),
                binding_id: "provider-history-drift-boundary".into(),
                target_branch: "main".into(),
                target_sha: consumer.head.clone(),
                participant_work_items: vec![
                    provider.work_item_id.clone(),
                    consumer.work_item_id.clone(),
                ],
                participant_heads: vec![provider.head.clone(), consumer.head.clone()],
                contract_digests: vec![
                    provider.contract_digest.clone(),
                    consumer.contract_digest.clone(),
                ],
                verifier: consumer.runtime.clone(),
            },
            identity: Default::default(),
            commands: ["provider", "consumer"]
                .into_iter()
                .map(|id| cockpit_verification::composition::CompositionCommand {
                    node_id: id.into(),
                    program: "true".into(),
                    args: vec![id.into()],
                    depends_on: Vec::new(),
                    environment: Default::default(),
                    input_paths: Vec::new(),
                    covered_scenarios: Vec::new(),
                    covered_constraints: Vec::new(),
                })
                .collect(),
            reusable_node_ids: Vec::new(),
            preconditions: Vec::new(),
            timeout_seconds: 1,
        };
        let scope = composition_registered_scope::observe_scope(
            &input.binding,
            "WI-CONSUMER",
            [&provider, &consumer, &unrelated],
        )
        .unwrap();
        PHASE.set("");
        CASE.set(case);
        PATHS.set(Some(ScenarioPaths {
            provider: provider_path,
            recovery_directory: store.root().join("recoveries"),
        }));
        OBSERVATIONS.with_borrow_mut(Vec::clear);
        crate::coordination_store::TEST_REGISTRATION_FACT_OBSERVER.set(Some(record_registration));
        composition_supervision::COMPOSITION_OPERATION_OBSERVER.set(Some(observe_stage));
        let mut effects = 0;
        boundary.returned(Stage::FixtureSetup, Outcome::Ok);
        boundary.enter(Stage::Admitted);
        let result = with_admitted_composition_operation(
            &store,
            "WI-CONSUMER",
            1,
            CollaborationAction {
                kind: CollaborationActionKind::Composition,
                consumer_work_item_id: "WI-CONSUMER".into(),
                outcomes: vec![ProviderOutcomeKey {
                    provider_work_item_id: "WI-PROVIDER".into(),
                    outcome_id: "api".into(),
                }],
            },
            || {
                validate_composition_identity_for_process_start(
                    &store,
                    "WI-CONSUMER",
                    1,
                    &input,
                    &scope,
                )
            },
            || {
                effects += 1;
                Ok(())
            },
        );
        composition_supervision::COMPOSITION_OPERATION_OBSERVER.set(None);
        crate::coordination_store::TEST_REGISTRATION_FACT_OBSERVER.set(None);
        boundary.returned(
            Stage::Admitted,
            if result.is_ok() {
                Outcome::Ok
            } else {
                Outcome::Err
            },
        );
        boundary.enter(Stage::Postcheck);
        let observations = OBSERVATIONS.with_borrow(Clone::clone);
        if case == "current" {
            if let Err(error) = &result {
                let phase = PHASE.get();
                report_composition_drift_admission_failure(phase, error);
            }
            assert!(result.is_ok(), "{case}: {result:?}");
            assert_eq!(effects, 1);
            for phase in ["initial", "post_record", "identity"] {
                assert!(
                    observations
                        .iter()
                        .any(|(site, id)| *site == phase && id == "WI-UNRELATED"),
                    "global observation lost at {phase}: {observations:?}"
                );
            }
            for phase in ["record", "pending"] {
                assert!(
                    observations
                        .iter()
                        .any(|(site, id)| *site == phase && id == "WI-PROVIDER"),
                    "provider not observed at {phase}: {observations:?}"
                );
                assert!(
                    !observations
                        .iter()
                        .any(|(site, id)| *site == phase && id != "WI-PROVIDER"),
                    "strict provider history subread performed unrelated live worktree observations at {phase}: {observations:?}"
                );
            }
            fs::write(
                std::path::Path::new(&provider.worktree_path).join("Cargo.toml"),
                "[package]\nname = \"drift-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
            )
            .unwrap();
            let request = EnvironmentDriftRequest {
                schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
                work_item_id: provider.work_item_id.clone(),
                expected_generation: provider.generation,
            };
            let recorded = store.record_environment_drift(&request).unwrap().unwrap();
            let mut later_id = recorded.clone();
            later_id.event_id = "zz-candidate-history-tie".into();
            later_id.environment_change.as_mut().unwrap().event_id = later_id.event_id.clone();
            let events = store.root().join("events");
            fs::write(
                events.join("tie-fixture.json"),
                serde_json::to_vec(&later_id).unwrap(),
            )
            .unwrap();
            let mut unrelated_later_sequence = later_id.clone();
            unrelated_later_sequence.work_item_id = unrelated.work_item_id.clone();
            unrelated_later_sequence.event_id = "zz-unrelated-history".into();
            let binding = unrelated_later_sequence
                .environment_change
                .as_mut()
                .unwrap();
            binding.event_id = unrelated_later_sequence.event_id.clone();
            binding.sequence += 1;
            binding.current_environment_digest =
                Digest::sha256_bytes(b"unrelated test environment");
            fs::write(
                events.join("unrelated-fixture.json"),
                serde_json::to_vec(&unrelated_later_sequence).unwrap(),
            )
            .unwrap();
            fs::write(events.join("malformed-fixture.json"), b"{").unwrap();
            assert_eq!(
                store.record_environment_drift(&request).unwrap().as_ref(),
                Some(&later_id),
            );
            assert!(!store.environment_drift_pending(&request).unwrap());
            store
                .with_locked_coordination(|locked| {
                    assert_eq!(
                        locked.record_composition_provider_drift(&request)?.as_ref(),
                        Some(&later_id),
                    );
                    assert!(!locked.composition_provider_drift_pending(&request)?);
                    Ok(())
                })
                .unwrap();
            assert!(
                !events
                    .join("environment-drift-WI-PROVIDER-1-2.json")
                    .exists()
            );
        } else {
            let error = result.expect_err(case);
            assert_eq!(effects, 0, "{case}: {error}");
            match case {
                "provider_head_changed" | "provider_contract_changed" => assert!(
                    error.contains("environment provider registration is missing"),
                    "{case}: {error}"
                ),
                "recovery_directory_error" => assert!(
                    error.contains("coordination store I/O failed"),
                    "{case}: {error}"
                ),
                "malformed_recovery" => assert!(
                    error.contains("coordination_unknown:") && error.contains("foreign.json"),
                    "{case}: {error}"
                ),
                _ => unreachable!(),
            }
        }
        boundary.returned(Stage::Postcheck, Outcome::Ok);
    }
}

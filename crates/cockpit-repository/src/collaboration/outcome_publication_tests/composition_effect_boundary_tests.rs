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

fn report_composition_drift_admission_failure(
    phase: &str,
    error: &str,
    timing: CurrentAdmissionTiming,
) {
    use std::io::Write as _;

    if std::env::var_os("COCKPIT_MAC_FIXTURE_TRACE").as_deref() != Some(std::ffi::OsStr::new("v1"))
    {
        return;
    }
    let frame = composition_drift_admission_failure_frame(phase, error);
    let _ = writeln!(std::io::stderr().lock(), "{frame}");
    if frame.ends_with(" identity:IdentityObservation") {
        report_composition_admission_timing(timing.finish());
    }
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

const COMPOSITION_IDENTITY_BLOCKER_CODES: &[&str] = &[
    "coordination_unknown",
    "registration_head_refresh_required",
    "composition_registered_generation_changed",
    "registration_missing",
    "generation_mismatch",
    "composition_integration_owner_mismatch",
    "composition_integration_owner_registration_missing",
    "composition_integration_owner_declaration_mismatch",
    "composition_repository_common_directory_mismatch",
    "composition_repository_identity_mismatch",
    "composition_target_branch_mismatch",
    "composition_target_head_mismatch",
    "composition_target_head_unknown",
    "composition_participant_coverage_incomplete",
    "composition_participant_duplicate",
    "composition_participant_missing",
    "composition_participant_head_mismatch",
    "composition_participant_contract_mismatch",
    "composition_dependency_closure_incomplete",
    "composition_order_mismatch",
    "required_check_declaration_missing",
    "required_check_identity_unresolvable",
    "required_check_identity_ambiguous",
    "required_check_coverage_invalid",
    "required_checks_empty",
    "required_check_identity_invalid",
    "required_check_program_missing",
    "composition_dependency_order_invalid",
    "composition_command_identity_ambiguous",
    "required_check_set_incomplete",
    "required_check_environment_unbound",
    "composition_scenario_label_unbound",
    "composition_constraint_label_unbound",
    "required_check_identity_mismatch",
    "required_scenario_uncovered",
    "compatibility_constraint_uncovered",
    "reusable_node_missing",
    "target_ref_deadline",
    "unclassified",
];

fn composition_identity_blocker_mask(blockers: &[String]) -> u64 {
    let mut mask = 0;
    for blocker in blockers {
        let (code, detail) = blocker.split_once(':').unwrap_or((blocker, ""));
        let code = if code == "composition_target_head_unknown"
            && detail
                .trim_start()
                .starts_with("git command exceeded its bounded deadline of ")
        {
            "target_ref_deadline"
        } else {
            code
        };
        let ordinal = COMPOSITION_IDENTITY_BLOCKER_CODES
            .iter()
            .position(|known| *known == code)
            .unwrap_or(COMPOSITION_IDENTITY_BLOCKER_CODES.len() - 1);
        mask |= 1 << ordinal;
    }
    mask
}

fn report_composition_identity_blockers(mask: u64, entry: &str, exit: &str) {
    use std::io::Write as _;

    if std::env::var_os("COCKPIT_MAC_FIXTURE_TRACE").as_deref() != Some(std::ffi::OsStr::new("v1"))
    {
        return;
    }
    let _ = writeln!(
        std::io::stderr().lock(),
        "cockpit_mac_case_v1 CompositionDrift Iteration(1) IdentityBlockers classified {mask:016x}:{entry}:{exit}",
    );
}

#[derive(Clone, Copy)]
struct CurrentAdmissionTiming {
    start: Option<Instant>,
    next: usize,
    elapsed_ms: [u16; 7],
    topology: &'static str,
    ambiguous_topology: bool,
}
impl CurrentAdmissionTiming {
    const CAP: u128 = 3001;
    const EMPTY: Self = Self {
        start: None,
        next: 0,
        elapsed_ms: [0; 7],
        topology: "unobserved",
        ambiguous_topology: false,
    };

    fn enter(&mut self, deadline: Instant, actual_deadline: Option<Instant>) {
        self.start = (Some(deadline) == actual_deadline)
            .then(|| deadline.checked_sub(COMPOSITION_GIT_BUDGET))
            .flatten();
        self.next = usize::from(self.start.is_some());
    }

    fn sample(&mut self, ordinal: usize, now: Instant) {
        if self.next != ordinal {
            self.start = None;
        }
        if let Some(elapsed) = self
            .start
            .and_then(|start| now.checked_duration_since(start))
        {
            let ms = elapsed.as_millis().min(Self::CAP) as u16;
            if ms >= self.elapsed_ms[ordinal - 1] {
                self.elapsed_ms[ordinal] = ms;
                self.next += 1;
                return;
            }
        }
        self.start = None;
    }

    fn topology_error(&mut self, kind: &'static str) {
        if self.topology == "unobserved" {
            self.topology = kind;
        } else {
            self.ambiguous_topology = true;
        }
    }

    fn finish(self) -> Option<([u16; 7], &'static str)> {
        (self.start.is_some() && self.next == 7).then(|| {
            let kind = if self.ambiguous_topology {
                "unobserved"
            } else {
                self.topology
            };
            (self.elapsed_ms, kind)
        })
    }
}

fn report_composition_admission_timing(data: Option<([u16; 7], &'static str)>) {
    use std::io::Write;
    if std::env::var_os("COCKPIT_MAC_FIXTURE_TRACE").as_deref() != Some(std::ffi::OsStr::new("v1"))
    {
        return;
    }
    let value = match data {
        Some(([a, b, c, d, e, f, g], topology)) => {
            format!("{a}:{b}:{c}:{d}:{e}:{f}:{g}:{topology}")
        }
        None => "incomplete".to_owned(),
    };
    let _ = writeln!(
        std::io::stderr().lock(),
        "cockpit_mac_case_v1 CompositionDrift Iteration(1) AdmissionBudget classified {value}"
    );
}

fn write_composition_identity_substep(mut output: impl std::io::Write, ordinal: u8, outcome: &str) {
    let _ = writeln!(
        output,
        "cockpit_mac_case_v1 CompositionDrift Iteration(1) IdentitySubstep {outcome} {ordinal}"
    );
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
        static IDENTITY_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
        static IDENTITY_BLOCKERS: Cell<Option<(u64, &'static str, &'static str)>> =
            const { Cell::new(None) };
        static IDENTITY_ENTRY: Cell<&'static str> = const { Cell::new("unobserved") };
        static CONTRACT_ORDINAL: Cell<u8> = const { Cell::new(3) };
        static CURRENT_TIMING: Cell<CurrentAdmissionTiming> = const { Cell::new(CurrentAdmissionTiming::EMPTY) };
        static PATHS: RefCell<Option<ScenarioPaths>> = const { RefCell::new(None) };
        static OBSERVATIONS: RefCell<Vec<(&'static str, String)>> = const { RefCell::new(Vec::new()) };
    }
    fn record_registration(id: &str) {
        OBSERVATIONS.with_borrow_mut(|observations| observations.push((PHASE.get(), id.into())));
    }
    fn deadline_band(deadline: Option<Instant>) -> &'static str {
        let Some(deadline) = deadline else {
            return "unobserved";
        };
        match deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
        {
            0 => "lt1",
            1..=100 => "le100",
            101..=500 => "le500",
            _ => "gt500",
        }
    }
    fn observe_identity_blockers(blockers: &[String]) {
        let exit = deadline_band(IDENTITY_DEADLINE.get());
        IDENTITY_BLOCKERS.set(Some((
            composition_identity_blocker_mask(blockers),
            IDENTITY_ENTRY.get(),
            exit,
        )));
    }
    fn observe_identity_substep(
        step: crate::collaboration::CompositionIdentityTestStep,
        outcome: &'static str,
    ) {
        use crate::collaboration::CompositionIdentityTestStep::*;
        if CASE.get() != "current" || PHASE.get() != "identity" {
            return;
        }
        let ordinal = match step {
            InspectCollaboration => 1,
            DiscoverWorktree => 2,
            ObserveCommonDir => 3,
            ReadContract => {
                if outcome == "entered" {
                    CONTRACT_ORDINAL.set(CONTRACT_ORDINAL.get().saturating_add(1));
                }
                CONTRACT_ORDINAL.get()
            }
        };
        if ordinal <= 5 {
            write_composition_identity_substep(std::io::stderr().lock(), ordinal, outcome);
        }
    }
    fn observe_consumer_topology_error(id: &str, error: &cockpit_git::GitError) {
        if id == "WI-CONSUMER" && CASE.get() == "current" && PHASE.get() == "identity" {
            let mut trace = CURRENT_TIMING.get();
            trace.topology_error(match error {
                cockpit_git::GitError::CommandTimeout { .. } => "git_timeout",
                _ => "git_other",
            });
            CURRENT_TIMING.set(trace);
        }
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
        if CASE.get() == "current" {
            let mut trace = CURRENT_TIMING.get();
            match phase {
                "initial" => trace.enter(instant, cockpit_git::inherited_observation_deadline()),
                "record" => trace.sample(1, instant),
                "post_record" => trace.sample(2, instant),
                "pending" => trace.sample(3, instant),
                "before_identity" => trace.sample(4, instant),
                "identity" if Some(instant) == cockpit_git::inherited_observation_deadline() => {
                    trace.sample(5, Instant::now());
                }
                "identity" => trace.start = None,
                _ => {}
            }
            CURRENT_TIMING.set(trace);
        }
        if phase == "identity" {
            IDENTITY_DEADLINE.set(Some(instant));
            IDENTITY_ENTRY.set(deadline_band(Some(instant)));
        }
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
        IDENTITY_DEADLINE.set(None);
        IDENTITY_BLOCKERS.set(None);
        IDENTITY_ENTRY.set("unobserved");
        CURRENT_TIMING.set(CurrentAdmissionTiming::EMPTY);
        CONTRACT_ORDINAL.set(3);
        CASE.set(case);
        PATHS.set(Some(ScenarioPaths {
            provider: provider_path,
            recovery_directory: store.root().join("recoveries"),
        }));
        OBSERVATIONS.with_borrow_mut(Vec::clear);
        crate::coordination_store::TEST_REGISTRATION_FACT_OBSERVER.set(Some(record_registration));
        crate::coordination_store::TEST_REGISTRATION_TOPOLOGY_ERROR_OBSERVER
            .set((case == "current").then_some(observe_consumer_topology_error));
        composition_supervision::COMPOSITION_OPERATION_OBSERVER.set(Some(observe_stage));
        crate::collaboration::TEST_COMPOSITION_IDENTITY_STEP.set(
            (case == "current"
                && std::env::var_os("COCKPIT_MAC_FIXTURE_TRACE").as_deref()
                    == Some(std::ffi::OsStr::new("v1")))
            .then_some(observe_identity_substep),
        );
        crate::collaboration::TEST_COMPOSITION_IDENTITY_BLOCKERS
            .set((case == "current").then_some(observe_identity_blockers));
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
        crate::collaboration::TEST_COMPOSITION_IDENTITY_BLOCKERS.set(None);
        crate::coordination_store::TEST_REGISTRATION_FACT_OBSERVER.set(None);
        crate::coordination_store::TEST_REGISTRATION_TOPOLOGY_ERROR_OBSERVER.set(None);
        crate::collaboration::TEST_COMPOSITION_IDENTITY_STEP.set(None);
        if case == "current" {
            let mut trace = CURRENT_TIMING.get();
            trace.sample(6, Instant::now());
            CURRENT_TIMING.set(trace);
        }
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
                report_composition_drift_admission_failure(phase, error, CURRENT_TIMING.get());
            }
            if let Some((mask, entry, exit)) = IDENTITY_BLOCKERS.get() {
                report_composition_identity_blockers(mask, entry, exit);
                if mask != 0 && result.is_err() {
                    if let Some(data) = CURRENT_TIMING.get().finish() {
                        report_composition_admission_timing(Some(data));
                    }
                }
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

use super::*;

#[test]
fn admitted_composition_rejects_invalid_command_dependencies_before_launch() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let marker = root.path().join("invalid-dependency-marker");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].depends_on = vec!["missing-upstream".into()];
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let result = run_admitted_composition(&store, "WI-CONSUMER", 1, input);

    assert!(
        result.is_err(),
        "invalid dependency graph must be rejected by admission"
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("composition_dependency_order_invalid")
    );
    assert!(!marker.exists(), "invalid graph must not launch the check");
}

#[test]
fn missing_one_of_two_required_scenarios_blocks_composition() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("missing-scenario-marker");
    let mut work = declaration(root.path(), &[], &[]);
    work.composition_verification.required_scenarios =
        vec!["api-contract".into(), "docs-contract".into()];
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, work))
        .expect("register consumer");

    let mut input = composition_input(root.path(), &marker);
    input.commands[0].covered_scenarios = vec!["api-contract".into()];
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let result = run_admitted_composition(&store, "WI-CONSUMER", 1, input);

    assert!(
        result.is_err(),
        "one missing required scenario must fail closed"
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("required_scenario_uncovered:docs-contract")
    );
    assert!(
        !marker.exists(),
        "missing scenario coverage must reject before spawning the required check"
    );
}

#[test]
fn missing_one_of_two_required_checks_blocks_before_spawn() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("missing-required-check-marker");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display()), "true".into()],
    );
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");

    let mut input = composition_input(root.path(), &marker);
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let error = run_admitted_composition(&store, "WI-CONSUMER", 1, input)
        .expect_err("omitting a required check must fail closed")
        .to_string();

    assert!(
        error.contains("required_check_set_incomplete:expected=2:actual=1"),
        "the exact missing required-check count must be actionable: {error}"
    );
    assert!(
        !marker.exists(),
        "incomplete required-check coverage must reject before spawning any check"
    );
}

#[test]
fn caller_labels_cannot_forge_required_contract_checks() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("forged-check-marker");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display()), "true".into()],
    );
    let mut work = declaration(root.path(), &[], &[]);
    work.composition_verification.required_scenarios = vec!["api-contract".into()];
    work.composition_verification.compatibility_constraints = vec!["stable-api".into()];
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, work))
        .expect("register consumer");

    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "sh".into();
    input.commands[0].args = vec!["-c".into(), format!("touch {}", marker.display())];
    input.commands[0].covered_scenarios = vec!["api-contract".into()];
    input.commands[0].covered_constraints = vec!["stable-api".into()];
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let result = run_admitted_composition(&store, "WI-CONSUMER", 1, input);

    assert!(
        result.is_err(),
        "caller-supplied labels and a shell command must not replace registered Contract checks"
    );
    assert!(
        !marker.exists(),
        "forged check must be rejected before spawn"
    );
}

#[test]
fn caller_coverage_labels_cannot_attach_scenarios_to_an_unrelated_required_check() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("forged-coverage-marker");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display()), "true".into()],
    );
    let mut work = declaration(root.path(), &[], &[]);
    work.composition_verification.required_scenarios = vec!["api-compat".into()];
    work.composition_verification.compatibility_constraints = vec!["stable-api".into()];
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, work))
        .expect("register consumer");

    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "touch".into();
    input.commands[0].args = vec![marker.to_string_lossy().into_owned()];
    let mut unrelated_required_check = input.commands[0].clone();
    unrelated_required_check.node_id = "unrelated-required-check".into();
    unrelated_required_check.program = "true".into();
    unrelated_required_check.args.clear();
    unrelated_required_check.covered_scenarios = vec!["api-compat".into()];
    unrelated_required_check.covered_constraints = vec!["stable-api".into()];
    input.commands.push(unrelated_required_check);
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let result = run_admitted_composition(&store, "WI-CONSUMER", 1, input);

    assert!(
        result.is_err(),
        "a matching required command must not inherit caller-invented scenario or constraint coverage"
    );
    assert!(
        !marker.exists(),
        "unbound coverage labels must block before the required command starts"
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn contract_bound_check_scenario_and_constraint_coverage_is_admitted() {
    let root = repository();
    let store = store(root.path());
    declare_required_check_coverage(
        root.path(),
        "WI-CONSUMER",
        "true",
        &["api-compat"],
        &["stable-api"],
    );
    let mut work = declaration(root.path(), &[], &[]);
    work.composition_verification.required_scenarios = vec!["api-compat".into()];
    work.composition_verification.compatibility_constraints = vec!["stable-api".into()];
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, work))
        .expect("register consumer");

    let mut input = composition_input(root.path(), &root.path().join("unused-marker"));
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.commands[0].covered_scenarios = vec!["api-compat".into()];
    input.commands[0].covered_constraints = vec!["stable-api".into()];
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let result = run_admitted_composition(&store, "WI-CONSUMER", 1, input);

    assert!(
        result.is_ok(),
        "a digest-bound Contract check may cover exactly its declared scenarios and constraints: {result:?}"
    );
}

#[test]
fn required_check_environment_overlay_is_rejected_when_unbound_by_contract() {
    let root = repository();
    let store = store(root.path());
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &["printenv COCKPIT_REQUIRED_CHECK_RESULT".into()],
    );
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");

    let mut input = composition_input(root.path(), &root.path().join("unused-marker"));
    input.commands[0].program = "printenv".into();
    input.commands[0].args = vec!["COCKPIT_REQUIRED_CHECK_RESULT".into()];
    input.commands[0]
        .environment
        .insert("COCKPIT_REQUIRED_CHECK_RESULT".into(), "forged-pass".into());
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let error = run_admitted_composition(&store, "WI-CONSUMER", 1, input)
        .expect_err("an undeclared environment overlay must not redefine a required check");

    assert!(
        error
            .to_string()
            .contains("required_check_environment_unbound"),
        "the rejection should identify the unbound environment: {error}"
    );
    assert!(
        !store.root().join("compositions").exists(),
        "an unbound environment must be rejected before an attempt or check process starts"
    );
}

#[test]
fn composition_rejects_a_missing_required_contract_check_before_spawn() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("partial-check-marker");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display()), "true".into()],
    );
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");

    let mut input = composition_input(root.path(), &marker);
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let result = run_admitted_composition(&store, "WI-CONSUMER", 1, input);

    assert!(
        result.is_err(),
        "one exact command cannot cover two required Contract checks"
    );
    assert!(
        !marker.exists(),
        "partial check set must be rejected before spawn"
    );
}

#[test]
fn admitted_composition_rejects_a_different_clone_even_with_matching_repository_id() {
    let root = repository();
    let clone = tempfile::tempdir().expect("separate clone directory");
    let marker = clone.path().join("must-not-run");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display())],
    );
    let declaration = declaration(root.path(), &[], &[]);
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration.clone(),
        ))
        .expect("register integration owner");
    run(
        root.path(),
        &[
            "clone",
            "-q",
            "--no-local",
            "--config",
            "core.autocrlf=false",
            root.path().to_str().unwrap(),
            clone.path().to_str().unwrap(),
        ],
    );
    let head = |path: &Path| {
        let output = Command::new("git")
            .args(["rev-parse", "--verify", "HEAD^{commit}"])
            .current_dir(path)
            .output()
            .expect("read fixture HEAD");
        assert!(output.status.success());
        output.stdout
    };
    assert_eq!(head(root.path()), head(clone.path()));
    assert_ne!(
        fs::canonicalize(root.path().join(".git")).unwrap(),
        fs::canonicalize(clone.path().join(".git")).unwrap()
    );
    assert!(!clone.path().join(".git/objects/info/alternates").exists());
    assert_eq!(
        fs::read(root.path().join("README.md")).unwrap(),
        fs::read(clone.path().join("README.md")).unwrap()
    );
    fs::create_dir_all(clone.path().join(".ai")).expect("clone identity directory");
    fs::copy(
        root.path().join(".ai/cockpit.toml"),
        clone.path().join(".ai/cockpit.toml"),
    )
    .expect("copy the same repository identity to the separate clone");
    let stale_target = GitRepository::discover(clone.path())
        .expect("discover clone")
        .topology()
        .expect("clone topology")
        .head
        .expect("clone head");

    fs::write(root.path().join("advanced-target.txt"), "advanced\n")
        .expect("advance integration target");
    run(root.path(), &["add", "advanced-target.txt"]);
    run(
        root.path(),
        &["commit", "-qm", "advance integration target"],
    );
    store
        .register(registration(root.path(), "WI-CONSUMER", 2, declaration))
        .expect("refresh registered target head");
    run(
        root.path(),
        &[
            "-C",
            clone.path().to_str().unwrap(),
            "fetch",
            "-q",
            root.path().to_str().unwrap(),
            "main",
        ],
    );

    let mut input = composition_input(root.path(), &marker);
    input.repository_root = clone.path().to_path_buf();
    input.binding.target_sha = stale_target;
    input.commands[0].program = "touch".into();
    input.commands[0].args = vec![marker.to_string_lossy().into_owned()];
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let result = run_admitted_composition(&store, "WI-CONSUMER", 2, input);

    assert!(
        matches!(&result, Err(error) if error.to_string().contains("composition_repository_common_directory_mismatch")),
        "composition must bind the execution repository to the registered coordination store: {result:?}"
    );
    assert!(
        !marker.exists(),
        "a separate clone must be rejected before a composition command is spawned"
    );
}

#[test]
fn non_integration_owner_cannot_start_composition() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("non-owner-marker");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display())],
    );
    let mut owner_declaration = declaration(root.path(), &[], &[]);
    owner_declaration
        .integration_responsibility
        .responsible_work_item_id = "WI-INTEGRATION".into();
    store
        .register(registration(
            root.path(),
            "WI-INTEGRATION",
            1,
            owner_declaration,
        ))
        .expect("register integration owner");
    let mut consumer_declaration = declaration(root.path(), &[], &[]);
    consumer_declaration
        .integration_responsibility
        .responsible_work_item_id = "WI-INTEGRATION".into();
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            consumer_declaration,
        ))
        .expect("register non-owner consumer");

    let admission =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("query non-owner composition admission");
    assert!(
        !admission.allowed,
        "the admission projection must reject a non-owner before execution"
    );
    assert!(
        admission
            .blockers
            .iter()
            .any(|blocker| blocker.starts_with("composition_integration_owner_mismatch:"))
    );

    let mut input = composition_input(root.path(), &marker);
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let result = run_admitted_composition(&store, "WI-CONSUMER", 1, input);

    assert!(
        result.is_err(),
        "only the declared integration owner may compose"
    );
    assert!(
        !marker.exists(),
        "non-owner composition must be rejected before spawn"
    );
}

#[test]
fn composition_rejects_duplicate_extra_and_unresolvable_check_identities() {
    let duplicate_root = repository();
    let duplicate_store = store(duplicate_root.path());
    let duplicate_marker = duplicate_root.path().join("duplicate-check-marker");
    declare_required_checks(
        duplicate_root.path(),
        "WI-CONSUMER",
        &[
            format!("touch {}", duplicate_marker.display()),
            "true".into(),
        ],
    );
    duplicate_store
        .register(registration(
            duplicate_root.path(),
            "WI-CONSUMER",
            1,
            declaration(duplicate_root.path(), &[], &[]),
        ))
        .expect("register duplicate-check consumer");
    let mut duplicate_input = composition_input(duplicate_root.path(), &duplicate_marker);
    let mut duplicate = duplicate_input.commands[0].clone();
    duplicate.node_id = "duplicate-marker".into();
    duplicate_input.commands.push(duplicate);
    duplicate_input.identity.command_digest =
        composition_commands_digest(&duplicate_input.commands);
    let duplicate_result =
        run_admitted_composition(&duplicate_store, "WI-CONSUMER", 1, duplicate_input);
    assert!(
        duplicate_result.is_err(),
        "duplicate command identities must block"
    );
    assert!(
        !duplicate_marker.exists(),
        "duplicate command set must not spawn"
    );

    let extra_root = repository();
    let extra_store = store(extra_root.path());
    let extra_marker = extra_root.path().join("extra-check-marker");
    declare_required_checks(
        extra_root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", extra_marker.display())],
    );
    extra_store
        .register(registration(
            extra_root.path(),
            "WI-CONSUMER",
            1,
            declaration(extra_root.path(), &[], &[]),
        ))
        .expect("register extra-check consumer");
    let mut extra_input = composition_input(extra_root.path(), &extra_marker);
    extra_input.commands.push(CompositionCommand {
        node_id: "undeclared-extra".into(),
        program: "true".into(),
        args: Vec::new(),
        depends_on: Vec::new(),
        environment: Default::default(),
        input_paths: Vec::new(),
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    });
    extra_input.identity.command_digest = composition_commands_digest(&extra_input.commands);
    let extra_result = run_admitted_composition(&extra_store, "WI-CONSUMER", 1, extra_input);
    assert!(
        extra_result.is_err(),
        "extra commands must not exceed required checks"
    );
    assert!(!extra_marker.exists(), "extra command set must not spawn");

    let ambiguous_root = repository();
    let ambiguous_store = store(ambiguous_root.path());
    let ambiguous_marker = ambiguous_root.path().join("ambiguous-check-marker");
    declare_required_checks(
        ambiguous_root.path(),
        "WI-CONSUMER",
        &[format!("sh -c \"touch {}\"", ambiguous_marker.display())],
    );
    ambiguous_store
        .register(registration(
            ambiguous_root.path(),
            "WI-CONSUMER",
            1,
            declaration(ambiguous_root.path(), &[], &[]),
        ))
        .expect("register ambiguous-check consumer");
    let mut ambiguous_input = composition_input(ambiguous_root.path(), &ambiguous_marker);
    ambiguous_input.commands[0].program = "sh".into();
    ambiguous_input.commands[0].args =
        vec!["-c".into(), format!("touch {}", ambiguous_marker.display())];
    ambiguous_input.identity.command_digest =
        composition_commands_digest(&ambiguous_input.commands);
    let ambiguous_result =
        run_admitted_composition(&ambiguous_store, "WI-CONSUMER", 1, ambiguous_input);
    assert!(
        ambiguous_result.is_err(),
        "quoted Contract checks are ambiguous"
    );
    assert!(
        !ambiguous_marker.exists(),
        "unresolvable check must not spawn"
    );
}

// Composition reads Git under one fixed budget and refuses when a loaded host
// exhausts it. Retry only that refusal so the asserted rule is still reached.
fn refusal_within_git_budget<T, E: std::fmt::Display>(
    mut run: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let mut result = run();
    for _ in 0..4 {
        match &result {
            Err(error) if error.to_string().contains("bounded deadline") => result = run(),
            _ => break,
        }
    }
    result
}

#[test]
fn composition_requires_the_dependency_closure_in_declared_order() {
    let root = repository();
    let store = store(root.path());
    let provider = registration(
        root.path(),
        "WI-PROVIDER",
        1,
        declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]),
    );
    let mut consumer_declaration = declaration(
        root.path(),
        &[],
        &[("WI-PROVIDER", "api", OutcomeStage::ComposableHead)],
    );
    consumer_declaration
        .integration_responsibility
        .composition_order = vec!["WI-PROVIDER".into(), "WI-CONSUMER".into()];
    let consumer = registration(root.path(), "WI-CONSUMER", 1, consumer_declaration);
    store.register(provider.clone()).expect("register provider");
    store.register(consumer.clone()).expect("register consumer");

    let mut input = composition_input(root.path(), &root.path().join("unused-marker"));
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let missing = refusal_within_git_budget(|| {
        run_admitted_composition(&store, "WI-CONSUMER", 1, input.clone())
    })
    .expect_err("provider dependency must be represented");
    assert!(
        missing
            .to_string()
            .contains("composition_dependency_closure_incomplete")
    );

    input.binding.participant_work_items = vec!["WI-CONSUMER".into(), "WI-PROVIDER".into()];
    input.binding.participant_heads = vec![consumer.head, provider.head];
    input.binding.contract_digests = vec![consumer.contract_digest, provider.contract_digest];
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let wrong_order = refusal_within_git_budget(|| {
        run_admitted_composition(&store, "WI-CONSUMER", 1, input.clone())
    })
    .expect_err("declared composition order must be honored");
    assert!(
        wrong_order
            .to_string()
            .contains("composition_order_mismatch")
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn feature_worktree_can_compose_against_the_declared_main_target() {
    let root = repository();
    let main_head = GitRepository::discover(root.path())
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    run(root.path(), &["checkout", "-qb", "feature/consumer"]);
    fs::write(root.path().join("feature.txt"), "feature\n").expect("feature file");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "feature"]);
    let feature_head = GitRepository::discover(root.path())
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    let marker = root.path().join("feature-composition-marker");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display())],
    );
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register feature worktree");

    let mut input = composition_input(root.path(), &marker);
    input.binding.target_branch = "main".into();
    input.binding.target_sha = main_head.clone();
    input.binding.participant_heads = vec![feature_head.clone()];
    input.identity.command_digest = composition_commands_digest(&input.commands);
    input
        .preconditions
        .push(CompositionPrecondition::satisfied("fixture-information"));
    let attempt = run_admitted_composition(&store, "WI-CONSUMER", 1, input)
        .expect("feature worktree may target main");

    assert_eq!(
        attempt.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed,
        "feature-to-main execution failed: {attempt:?}"
    );
    assert!(attempt.execution_evidence_complete);
    assert_eq!(attempt.processes_spawned, 1);
    assert_eq!(attempt.execution_records.len(), 1);
    assert_eq!(attempt.execution_records[0].node_id, "marker");
    assert!(attempt.execution_records[0].spawned);
    assert!(!attempt.execution_records[0].reused);
    assert!(attempt.execution_records[0].passed);
    assert_eq!(attempt.execution_records[0].exit_code, Some(0));
    assert!(marker.is_file());
    assert!(attempt.text_conflicts.is_empty());
    assert_eq!(
        attempt.preconditions,
        vec![
            CompositionPrecondition::satisfied("registration-identity-observed"),
            CompositionPrecondition::satisfied("composition-target-observed"),
            CompositionPrecondition::satisfied("required-checks-covered"),
        ]
    );
    assert_eq!(attempt.binding.target_branch, "main");
    assert_eq!(attempt.binding.target_sha, main_head);
    assert_eq!(attempt.binding.participant_heads, vec![feature_head]);
    let composition_state = match attempt.cleanup_disposition {
        cockpit_verification::CompositionCleanupDisposition::Cleaned => {
            assert!(
                attempt.passed,
                "feature-to-main composition failed: {attempt:?}"
            );
            assert!(attempt.is_coherent_successful_terminal());
            "passed"
        }
        cockpit_verification::CompositionCleanupDisposition::Deferred => {
            assert_eq!(attempt.schema_version, 3);
            assert_eq!(attempt.process_observation_schema_version, 1);
            assert!(!attempt.passed);
            assert_eq!(
                attempt.failure.as_deref(),
                Some("composition_cleanup_deferred")
            );
            assert!(!attempt.owned_tree_termination_unknown);
            assert!(attempt.owner_termination_signal.is_none());
            assert!(attempt.active_execution_node.is_none());
            assert!(attempt.active_process_group_id.is_none());
            assert!(attempt.active_process_group_identity.is_none());
            let receipt = attempt
                .supervisor_receipt
                .as_ref()
                .expect("deferred cleanup requires a bound supervisor receipt");
            assert_eq!(receipt.schema_version, 1);
            assert_eq!(
                receipt.backend,
                cockpit_verification::CompositionSupervisorBackend::LinuxSubreaper
            );
            assert_eq!(receipt.attempt_id, attempt.attempt_id);
            assert!(!receipt.run_nonce.is_empty());
            assert_eq!(receipt.generation, 1);
            assert_eq!(receipt.repository_id, attempt.binding.repository_id);
            assert_eq!(receipt.target_sha, attempt.binding.target_sha);
            assert_eq!(
                receipt.runtime_version,
                attempt.binding.verifier.runtime_version
            );
            assert_eq!(
                receipt.runtime_digest,
                attempt.binding.verifier.runtime_digest
            );
            assert_eq!(receipt.command_plan_digest, attempt.identity.command_digest);
            assert!(receipt.owner.process_id > 0);
            assert!(receipt.owner.start_time_ticks.is_some());
            assert!(receipt.owner.process_group_id.is_some());
            assert!(receipt.owner.session_id.is_some());
            assert!(receipt.supervisor.start_time_ticks.is_some());
            assert!(receipt.supervisor.process_group_id.is_some());
            assert!(receipt.supervisor.session_id.is_some());
            assert_eq!(attempt.owner_pid, Some(receipt.supervisor.process_id));
            assert!(
                receipt
                    .linux_boot_id
                    .as_deref()
                    .is_some_and(|id| !id.is_empty())
            );
            assert!(receipt.descendants_reaped_to_echild);
            let cleanup = attempt.cleanup.as_ref().expect("deferred cleanup evidence");
            assert!(!cleanup.attempted);
            assert!(!cleanup.removed);
            let error = cleanup.error.as_deref().expect("external observer error");
            assert!(
                error.starts_with("verifier_process_state_unknown:cannot inspect process ")
                    && [" working directory", " file descriptors", " open files"]
                        .iter()
                        .any(|suffix| error.ends_with(suffix)),
                "unexpected observer error: {error}"
            );
            let worktree = Path::new(&attempt.isolated_worktree);
            assert!(worktree.is_dir(), "deferred worktree must remain on disk");
            let worktrees = Command::new("git")
                .args(["worktree", "list", "--porcelain"])
                .current_dir(root.path())
                .output()
                .expect("inspect retained worktree registration");
            assert!(worktrees.status.success());
            assert!(
                String::from_utf8_lossy(&worktrees.stdout)
                    .lines()
                    .any(|line| line == format!("worktree {}", worktree.display())),
                "deferred worktree registration must remain"
            );
            "unknown"
        }
        other => panic!("unexpected feature-to-main cleanup disposition: {other:?}"),
    };
    let projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert_eq!(projection.composition_state, composition_state);
    assert_eq!(
        projection.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed
    );
    assert!(projection.execution_evidence_complete);
    assert_eq!(projection.cleanup_disposition, attempt.cleanup_disposition);
    assert_eq!(
        projection.cleanup_state,
        if composition_state == "unknown" {
            "deferred"
        } else {
            "cleaned"
        }
    );
    if composition_state == "unknown" {
        assert!(projection.reusable_checks.is_empty());
    }
    assert_eq!(projection.target_merge_state, "not_merged");
    assert_eq!(projection.composition_applicability, "current");

    run(root.path(), &["checkout", "-q", "main"]);
    fs::write(root.path().join("main-advance.txt"), "advanced\n").expect("advance main");
    run(root.path(), &["add", "main-advance.txt"]);
    run(root.path(), &["commit", "-qm", "advance main"]);
    run(root.path(), &["checkout", "-q", "feature/consumer"]);
    let stale_projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert_eq!(stale_projection.composition_state, composition_state);
    assert_eq!(stale_projection.composition_applicability, "stale");
    assert_eq!(stale_projection.target_merge_state, "not_merged");
}

fn register_provider_and_consumer(store: &CoordinationStore, root: &Path, stage: OutcomeStage) {
    store
        .register(registration(
            root,
            "WI-PROVIDER",
            1,
            declaration(root, &[("api", stage)], &[]),
        ))
        .unwrap();
    store
        .register(registration(
            root,
            "WI-CONSUMER",
            1,
            declaration(root, &[], &[("WI-PROVIDER", "api", stage)]),
        ))
        .unwrap();
}

#[test]
fn composable_head_satisfies_dependency_without_provider_closure() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let admission =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .unwrap();
    assert!(admission.allowed);
    assert!(admission.blockers.is_empty());
}

#[test]
fn observed_environment_drift_is_persisted_and_denies_composition_before_spawn() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let marker = root.path().join("unexpected-process-started");
    fs::write(
        root.path().join("Cargo.toml"),
        "[package]\nname = \"collaboration-fixture\"\nversion = \"0.9.0\"\n",
    )
    .expect("change current dependency input after registration");

    let queried =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("read-only admission query");
    assert!(
        !queried.allowed,
        "unrecorded drift must fail closed in queries"
    );
    assert!(
        queried
            .unknowns
            .iter()
            .any(|unknown| { unknown == "environment_drift_unrecorded:WI-PROVIDER" })
    );
    assert!(
        store
            .inspect()
            .expect("inspect before explicit refresh")
            .events
            .is_empty(),
        "a query must not persist the event it reports"
    );

    let result = run_admitted_composition(
        &store,
        "WI-CONSUMER",
        1,
        composition_input(root.path(), &marker),
    );

    assert!(
        matches!(
            result,
            Err(cockpit_repository::CollaborationExecutionError::Blocked { .. })
        ),
        "stale provider environment must block before composition: {result:?}"
    );
    assert!(
        !marker.exists(),
        "no verification process may start on stale input"
    );
    let events = store.inspect().expect("read shared drift event").events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].source, "runtime-observed-environment-drift");
    assert_eq!(events[0].outcome_ids, ["api"]);
}

#[test]
fn impact_blocks_only_affected_consumers_and_unrelated_work_continues() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    store
        .register(registration(
            root.path(),
            "WI-UNRELATED",
            1,
            declaration(
                root.path(),
                &[("other", OutcomeStage::InterfaceStable)],
                &[],
            ),
        ))
        .unwrap();
    publish_outcome(&store, "WI-PROVIDER", 1, "api").unwrap();
    assert!(
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"),)
            .unwrap()
            .allowed
    );
    report_impact(&store, impact(root.path(), "WI-PROVIDER", 1, "impact-1")).unwrap();
    let consumer =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .unwrap();
    let unrelated = admit_collaboration_action(
        &store,
        "WI-UNRELATED",
        1,
        composition_action("WI-UNRELATED"),
    )
    .unwrap();
    assert!(!consumer.allowed);
    assert!(consumer.affected);
    assert!(unrelated.allowed);
    assert!(!unrelated.affected);
}

#[test]
fn report_impact_rejects_outcome_publication_events() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-PROVIDER",
            1,
            declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]),
        ))
        .expect("register provider");

    let mut event = impact(root.path(), "WI-PROVIDER", 1, "misrouted-publication");
    event.kind = CoordinationEventKind::OutcomePublished;
    event.evidence_refs = vec!["target/outcome.json".into()];
    event.outcome_ids = vec!["api".into()];
    let result = report_impact(&store, event);

    assert!(
        matches!(&result, Err(CoordinationError::RecoveryRequired(message)) if message.contains("publish_outcome")),
        "OutcomePublished must go through the identity- and evidence-validating publisher: {result:?}"
    );
}

#[test]
fn verification_dependency_rejects_empty_json_then_accepts_a_bound_runtime_receipt() {
    let root = repository();
    let store = store(root.path());
    let mut provider = declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]);
    provider.provided_outcomes[0].evidence_refs =
        vec![".ai/evidence/WI-PROVIDER.verification.json".into()];
    let mut consumer = declaration(
        root.path(),
        &[],
        &[("WI-PROVIDER", "api", OutcomeStage::ComposableHead)],
    );
    consumer.consumed_outcomes[0].verification_required = true;
    let evidence_path = root
        .path()
        .join(".ai/evidence/WI-PROVIDER.verification.json");
    fs::create_dir_all(evidence_path.parent().unwrap()).expect("evidence directory");
    fs::write(&evidence_path, "{}\n").expect("untyped placeholder evidence");
    store
        .register(registration(root.path(), "WI-PROVIDER", 1, provider))
        .expect("register provider");
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, consumer))
        .expect("register consumer");

    let empty_evidence =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("admission");
    assert!(!empty_evidence.allowed);
    assert!(
        empty_evidence
            .blockers
            .iter()
            .any(|blocker| blocker == "dependency_evidence_missing:WI-PROVIDER:api")
    );

    record_typed_verification(root.path(), "WI-PROVIDER");
    publish_verification_outcome(&store, root.path(), "WI-PROVIDER", 1, "api");
    let bound_evidence =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("admission after a real Runtime receipt");
    assert!(
        bound_evidence.allowed,
        "valid bound receipt should satisfy dependency"
    );

    let mut changed_bytes = fs::read(&evidence_path).expect("read published verification evidence");
    changed_bytes.extend_from_slice(b" \n");
    fs::write(&evidence_path, changed_bytes).expect("mutate published evidence bytes");
    let mutated_evidence =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("admission after evidence mutation");
    assert!(
        mutated_evidence
            .blockers
            .iter()
            .any(|blocker| blocker == "dependency_evidence_missing:WI-PROVIDER:api"),
        "a publication must not survive a byte-level evidence change: {:?}",
        mutated_evidence.blockers
    );

    publish_outcome(&store, "WI-PROVIDER", 1, "api")
        .expect("the current generation must be able to republish its new evidence bytes");
    let publications = store.inspect().expect("inspect append-only publications");
    assert_eq!(
        publications.events.len(),
        2,
        "republishing must preserve the old event and append a new exact binding"
    );
    let rebound_evidence =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("admission after republishing current evidence");
    assert!(
        rebound_evidence.allowed,
        "the newest exact evidence binding must satisfy the dependency: {:?}",
        rebound_evidence.blockers
    );
}

#[test]
fn outcome_publication_rejects_missing_verification_receipt_before_appending_event() {
    let root = repository();
    let store = store(root.path());
    let mut provider = declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]);
    provider.provided_outcomes[0].evidence_refs =
        vec![".ai/evidence/WI-PROVIDER.verification.json".into()];
    let mut consumer = declaration(
        root.path(),
        &[],
        &[("WI-PROVIDER", "api", OutcomeStage::ComposableHead)],
    );
    consumer.consumed_outcomes[0].verification_required = true;
    let evidence_path = root
        .path()
        .join(".ai/evidence/WI-PROVIDER.verification.json");
    fs::create_dir_all(evidence_path.parent().unwrap()).expect("evidence directory");
    fs::write(&evidence_path, "{}\n").expect("untyped evidence");
    store
        .register(registration(root.path(), "WI-PROVIDER", 1, provider))
        .expect("register provider");
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, consumer))
        .expect("register consumer");

    let result = publish_outcome(&store, "WI-PROVIDER", 1, "api");

    assert!(
        matches!(&result, Err(CoordinationError::RecoveryRequired(message)) if message.contains("verification receipt")),
        "untyped evidence must not be published to a verification-required consumer: {result:?}"
    );
    assert!(
        store.inspect().unwrap().events.is_empty(),
        "rejected publication must not append an event"
    );
}

#[cfg(unix)]
#[test]
fn outcome_publication_rejects_parent_symlink_escape() {
    use std::os::unix::fs::symlink;

    let root = repository();
    let store = store(root.path());
    let outside = tempfile::tempdir().expect("outside evidence directory");
    fs::write(outside.path().join("outcome.json"), "outside evidence\n")
        .expect("write outside evidence");

    let evidence_dir = root.path().join(".ai/evidence");
    fs::create_dir_all(&evidence_dir).expect("registered evidence directory");
    fs::write(evidence_dir.join("outcome.json"), "registered evidence\n")
        .expect("write initial in-tree evidence");
    let mut provider = declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]);
    provider.provided_outcomes[0].evidence_refs = vec![".ai/evidence/outcome.json".into()];
    store
        .register(registration(root.path(), "WI-PROVIDER", 1, provider))
        .expect("register provider against in-tree evidence");

    let evidence_backup = root.path().join(".ai/evidence-before-symlink");
    fs::rename(&evidence_dir, &evidence_backup).expect("preserve original evidence directory");
    symlink(outside.path(), &evidence_dir).expect("link evidence parent outside worktree");

    let result = publish_outcome(&store, "WI-PROVIDER", 1, "api");

    assert!(
        result.is_err(),
        "publication must reject evidence reached through a parent symlink: {result:?}"
    );
    assert!(
        store.inspect().unwrap().events.is_empty(),
        "rejected outside evidence must not append an OutcomePublished event"
    );

    fs::remove_file(&evidence_dir).expect("remove parent symlink");
    fs::rename(&evidence_backup, &evidence_dir).expect("restore original evidence directory");
    fs::remove_file(evidence_dir.join("outcome.json")).expect("remove in-tree evidence leaf");
    symlink(
        outside.path().join("outcome.json"),
        evidence_dir.join("outcome.json"),
    )
    .expect("link evidence leaf outside worktree");
    let final_symlink_result = publish_outcome(&store, "WI-PROVIDER", 1, "api");
    assert!(
        final_symlink_result.is_err(),
        "publication must continue rejecting a final evidence symlink"
    );
    assert!(
        store.inspect().unwrap().events.is_empty(),
        "rejected final symlink must not append an OutcomePublished event"
    );
}

#[test]
fn outcome_publication_rejects_malformed_and_identity_mismatched_receipts() {
    let root = repository();
    let store = store(root.path());
    let mut provider = declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]);
    provider.provided_outcomes[0].evidence_refs =
        vec![".ai/evidence/WI-PROVIDER.verification.json".into()];
    let mut consumer = declaration(
        root.path(),
        &[],
        &[("WI-PROVIDER", "api", OutcomeStage::ComposableHead)],
    );
    consumer.consumed_outcomes[0].verification_required = true;
    let evidence_path = root
        .path()
        .join(".ai/evidence/WI-PROVIDER.verification.json");
    let provider_registration = registration(root.path(), "WI-PROVIDER", 1, provider);
    let consumer_registration = registration(root.path(), "WI-CONSUMER", 1, consumer);
    fs::create_dir_all(evidence_path.parent().unwrap()).expect("evidence directory");
    fs::write(&evidence_path, b"{\"protocolVersion\":").expect("malformed receipt");
    let registered_evidence = Path::new(&provider_registration.worktree_path)
        .join(".ai/evidence/WI-PROVIDER.verification.json");
    assert!(
        registered_evidence.is_file(),
        "{}",
        registered_evidence.display()
    );
    store
        .register(provider_registration)
        .expect("register provider");
    store
        .register(consumer_registration)
        .expect("register consumer");

    assert!(
        publish_outcome(&store, "WI-PROVIDER", 1, "api").is_err(),
        "malformed evidence must not be published"
    );
    assert!(store.inspect().unwrap().events.is_empty());

    record_typed_verification(root.path(), "WI-PROVIDER");
    let valid_bytes = fs::read(&evidence_path).expect("valid verification receipt");
    let valid: serde_json::Value =
        serde_json::from_slice(&valid_bytes).expect("valid verification JSON");
    let invalid_fields = vec![
        ("workItemId", serde_json::json!("WI-OTHER")),
        (
            "repositoryId",
            serde_json::json!(digest("other-repository").to_string()),
        ),
        (
            "repositorySnapshotDigest",
            serde_json::json!(digest("other-head").to_string()),
        ),
        (
            "contractDigest",
            serde_json::json!(digest("other-contract").to_string()),
        ),
        ("runtimeVersion", serde_json::json!("0.2.105")),
        (
            "runtimeDigest",
            serde_json::json!(digest("other-runtime").to_string()),
        ),
        ("passed", serde_json::json!(false)),
        ("captureMode", serde_json::json!("legacy_untyped")),
        ("receipt", serde_json::Value::Null),
    ];
    for (field, replacement) in invalid_fields {
        let mut mismatched = valid.clone();
        mismatched[field] = replacement;
        fs::write(
            &evidence_path,
            serde_json::to_vec(&mismatched).expect("serialize mismatched receipt"),
        )
        .expect("write mismatched receipt");
        assert!(
            publish_outcome(&store, "WI-PROVIDER", 1, "api").is_err(),
            "receipt field {field} must be bound before publication"
        );
        assert!(
            store.inspect().unwrap().events.is_empty(),
            "rejected field {field} must leave no OutcomePublished event"
        );
    }
    fs::write(&evidence_path, valid_bytes).expect("restore valid evidence");
    publish_outcome(&store, "WI-PROVIDER", 1, "api").expect("publish valid bound receipt");
    assert_eq!(store.inspect().unwrap().events.len(), 1);
}

#[test]
fn verification_dependency_requires_current_generation_publication_binding() {
    let root = repository();
    let store = store(root.path());
    let mut provider = declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]);
    provider.provided_outcomes[0].evidence_refs =
        vec![".ai/evidence/WI-PROVIDER.verification.json".into()];
    let mut consumer = declaration(
        root.path(),
        &[],
        &[("WI-PROVIDER", "api", OutcomeStage::ComposableHead)],
    );
    consumer.consumed_outcomes[0].verification_required = true;
    let evidence_path = root
        .path()
        .join(".ai/evidence/WI-PROVIDER.verification.json");
    fs::create_dir_all(evidence_path.parent().unwrap()).expect("evidence directory");
    fs::write(&evidence_path, "{}\n").expect("initial placeholder evidence");
    store
        .register(registration(
            root.path(),
            "WI-PROVIDER",
            1,
            provider.clone(),
        ))
        .expect("register first provider generation");
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, consumer))
        .expect("register consumer");

    record_typed_verification(root.path(), "WI-PROVIDER");
    publish_verification_outcome(&store, root.path(), "WI-PROVIDER", 1, "api");
    let first_generation =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .unwrap();
    assert!(
        first_generation.allowed,
        "current receipt publication should satisfy evidence"
    );

    store
        .register(registration(root.path(), "WI-PROVIDER", 2, provider))
        .expect("advance provider registration generation");
    let next_generation =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .unwrap();

    assert!(
        next_generation
            .blockers
            .iter()
            .any(|blocker| blocker == "dependency_evidence_missing:WI-PROVIDER:api"),
        "generation-1 publication must not make the old receipt current for generation 2: {:?}",
        next_generation.blockers
    );
}

#[cfg(unix)]
#[test]
fn dependency_inspection_rejects_published_evidence_through_parent_symlink() {
    use std::os::unix::fs::symlink;

    let root = repository();
    let store = store(root.path());
    let mut provider = declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]);
    provider.provided_outcomes[0].evidence_refs =
        vec![".ai/evidence/WI-PROVIDER.verification.json".into()];
    let mut consumer = declaration(
        root.path(),
        &[],
        &[("WI-PROVIDER", "api", OutcomeStage::ComposableHead)],
    );
    consumer.consumed_outcomes[0].verification_required = true;
    let evidence_dir = root.path().join(".ai/evidence");
    let evidence_path = evidence_dir.join("WI-PROVIDER.verification.json");
    fs::create_dir_all(&evidence_dir).expect("evidence directory");
    fs::write(&evidence_path, "placeholder\n").expect("initial receipt placeholder");
    store
        .register(registration(root.path(), "WI-PROVIDER", 1, provider))
        .expect("register provider");
    store
        .register(registration(root.path(), "WI-CONSUMER", 1, consumer))
        .expect("register consumer");

    record_typed_verification(root.path(), "WI-PROVIDER");
    publish_verification_outcome(&store, root.path(), "WI-PROVIDER", 1, "api");
    let before =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("inspect valid published evidence");
    assert!(
        before.allowed,
        "valid current receipt should admit: {before:?}"
    );

    let outside = tempfile::tempdir().expect("outside evidence directory");
    let receipt_bytes = fs::read(&evidence_path).expect("read current Runtime receipt");
    fs::write(
        outside.path().join("WI-PROVIDER.verification.json"),
        receipt_bytes,
    )
    .expect("copy receipt outside registered worktree");
    let evidence_backup = root.path().join(".ai/evidence-before-symlink");
    fs::rename(&evidence_dir, &evidence_backup).expect("preserve original evidence directory");
    symlink(outside.path(), &evidence_dir).expect("link evidence parent outside worktree");

    let after =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("inspect after evidence parent substitution");
    assert!(
        !after.allowed
            && (after
                .blockers
                .iter()
                .any(|blocker| blocker == "dependency_evidence_missing:WI-PROVIDER:api")
                || (after
                    .blockers
                    .iter()
                    .any(|blocker| blocker == "dependency_missing:WI-PROVIDER:api")
                    && after.unknowns.iter().any(
                        |unknown| unknown.contains("evidence parent is not safely contained")
                    ))),
        "outside evidence must remain blocked and the safely detected parent escape must be visible: {after:?}"
    );
}

#[test]
fn ordinary_single_work_item_verification_remains_serial_without_coordination_state() {
    let root = repository();
    let _contract = contract_digest(root.path(), "WI-SERIAL-ONLY");
    let contract_path = root
        .path()
        .join(".ai/work-items/active/WI-SERIAL-ONLY.contract.json");
    let preflight = preflight_work_item(root.path(), &contract_path).expect("preflight");
    assert_ne!(preflight.state, cockpit_core::DecisionState::Red);
    checkpoint_work_item(root.path(), "WI-SERIAL-ONLY").expect("checkpoint");
    let receipt = execute_bounded(vec![native_verification_receipt_command("serial-gate")], 1)
        .expect("serial verification execution");
    assert!(receipt.passed);
    assert_eq!(receipt.processes_spawned, 1);
    assert_eq!(receipt.max_concurrent_processes, 1);
    let receipt = serde_json::to_value(receipt).expect("serialize receipt");
    record_verification(
        root.path(),
        "WI-SERIAL-ONLY",
        &receipt,
        env!("CARGO_PKG_VERSION"),
        &runtime_digest(),
    )
    .expect("record ordinary verification");
    assert!(
        !GitRepository::discover(root.path())
            .unwrap()
            .topology()
            .unwrap()
            .common_dir
            .join(".ai-cockpit/coordination/v1")
            .exists(),
        "ordinary serial verification must not require collaboration storage"
    );
}

#[test]
fn merged_target_stage_requires_actual_target_ancestry() {
    let root = repository();
    let main_head = GitRepository::discover(root.path())
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    run(root.path(), &["checkout", "-qb", "feature/provider"]);
    fs::write(root.path().join("provider.txt"), "not merged\n").expect("provider file");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "provider head"]);
    let provider_head = GitRepository::discover(root.path())
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-PROVIDER",
            1,
            declaration(root.path(), &[("api", OutcomeStage::MergedTarget)], &[]),
        ))
        .expect("register provider");
    let consumer_declaration = declaration(
        root.path(),
        &[],
        &[("WI-PROVIDER", "api", OutcomeStage::MergedTarget)],
    );
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            consumer_declaration,
        ))
        .expect("register consumer");
    assert_ne!(provider_head, main_head);

    let admission =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("admission");
    assert!(!admission.allowed);
    assert!(
        admission
            .blockers
            .iter()
            .any(|blocker| blocker == "outcome_merge_fact_missing:WI-PROVIDER:api")
    );

    run(root.path(), &["checkout", "-q", "main"]);
    run(
        root.path(),
        &[
            "merge",
            "--no-ff",
            "-m",
            "merge provider for MergedTarget acceptance",
            "feature/provider",
        ],
    );
    run(root.path(), &["checkout", "-q", "feature/provider"]);
    let merged =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .expect("admission after actual target merge");
    assert!(
        merged.allowed,
        "a provider head in the actual main ancestry satisfies MergedTarget: {:?}",
        merged.blockers
    );
}

#[test]
fn selected_outcome_admission_ignores_unselected_outcome_merge_blocker() {
    let root = repository();
    let main_head = GitRepository::discover(root.path())
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    run(root.path(), &["checkout", "-qb", "feature/provider"]);
    fs::write(root.path().join("provider.txt"), "provider change\n").expect("provider file");
    run(root.path(), &["add", "provider.txt"]);
    run(root.path(), &["commit", "-qm", "provider change"]);
    let provider_head = GitRepository::discover(root.path())
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    assert_ne!(provider_head, main_head);

    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-PROVIDER",
            1,
            declaration(
                root.path(),
                &[
                    ("api", OutcomeStage::ComposableHead),
                    ("docs", OutcomeStage::MergedTarget),
                ],
                &[],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(
                root.path(),
                &[],
                &[
                    ("WI-PROVIDER", "api", OutcomeStage::ComposableHead),
                    ("WI-PROVIDER", "docs", OutcomeStage::ComposableHead),
                ],
            ),
        ))
        .unwrap();

    let api = admit_collaboration_action(
        &store,
        "WI-CONSUMER",
        1,
        outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "api")]),
    )
    .unwrap();

    assert!(
        api.allowed,
        "unselected docs merge fact must not block api: {:?}",
        api.blockers
    );
    assert!(
        !api.blockers
            .iter()
            .any(|blocker| blocker.starts_with("outcome_merge_fact_")),
        "only the selected api outcome may contribute dependency blockers"
    );
}

#[test]
fn same_work_item_admission_filters_impact_by_consumed_outcome() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-PROVIDER",
            1,
            declaration(
                root.path(),
                &[
                    ("api", OutcomeStage::ComposableHead),
                    ("docs", OutcomeStage::ComposableHead),
                ],
                &[],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(
                root.path(),
                &[],
                &[
                    ("WI-PROVIDER", "api", OutcomeStage::ComposableHead),
                    ("WI-PROVIDER", "docs", OutcomeStage::ComposableHead),
                ],
            ),
        ))
        .unwrap();
    let mut api_changed = impact(root.path(), "WI-PROVIDER", 1, "impact-api");
    api_changed.outcome_ids = vec!["api".into()];
    report_impact(&store, api_changed).unwrap();

    let api = admit_collaboration_action(
        &store,
        "WI-CONSUMER",
        1,
        outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "api")]),
    )
    .unwrap();
    let docs = admit_collaboration_action(
        &store,
        "WI-CONSUMER",
        1,
        outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "docs")]),
    )
    .unwrap();

    assert!(!api.allowed, "the impacted outcome remains blocked");
    assert!(api.affected);
    assert!(
        docs.allowed,
        "an unaffected outcome in the same WI can proceed"
    );
    assert!(!docs.affected);
}

#[test]
fn action_dependency_selection_is_provider_scoped() {
    let root = repository();
    let store = store(root.path());
    for provider in ["WI-PROVIDER-A", "WI-PROVIDER-B"] {
        store
            .register(registration(
                root.path(),
                provider,
                1,
                declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]),
            ))
            .expect("register provider with shared outcome ID");
    }
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(
                root.path(),
                &[],
                &[
                    ("WI-PROVIDER-A", "api", OutcomeStage::ComposableHead),
                    ("WI-PROVIDER-B", "api", OutcomeStage::ComposableHead),
                ],
            ),
        ))
        .expect("register consumer of both provider/outcome pairs");

    let mut provider_a_impact = impact(root.path(), "WI-PROVIDER-A", 1, "impact-provider-a-api");
    provider_a_impact.outcome_ids = vec!["api".into()];
    report_impact(&store, provider_a_impact).expect("publish provider A impact");

    let provider_b_only = admit_collaboration_action(
        &store,
        "WI-CONSUMER",
        1,
        outcome_action("WI-CONSUMER", &[("WI-PROVIDER-B", "api")]),
    )
    .expect("admit action selecting provider B only");
    assert!(
        provider_b_only.allowed,
        "Provider A's impact must not cross-block Provider B's identical outcome ID: {:?}",
        provider_b_only.blockers
    );
    assert!(
        !provider_b_only
            .blockers
            .iter()
            .any(|blocker| blocker == "dependency_impact:WI-PROVIDER-A:api"),
        "a provider-B-only action must not consume provider A's invalidation"
    );

    let provider_a_only = admit_collaboration_action(
        &store,
        "WI-CONSUMER",
        1,
        outcome_action("WI-CONSUMER", &[("WI-PROVIDER-A", "api")]),
    )
    .expect("admit action selecting provider A only");
    assert!(
        provider_a_only
            .blockers
            .iter()
            .any(|blocker| blocker == "dependency_impact:WI-PROVIDER-A:api"),
        "selecting Provider A must retain Provider A's impact blocker: {:?}",
        provider_a_only.blockers
    );
}

#[test]
fn impact_propagates_through_three_dependency_levels_only() {
    let root = repository();
    let store = store(root.path());
    let head = GitRepository::discover(root.path())
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-A",
            1,
            declaration(root.path(), &[("base", OutcomeStage::ComposableHead)], &[]),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-B",
            1,
            declaration(
                root.path(),
                &[("build", OutcomeStage::ComposableHead)],
                &[("WI-A", "base", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-C",
            1,
            declaration(
                root.path(),
                &[("package", OutcomeStage::ComposableHead)],
                &[("WI-B", "build", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-D",
            1,
            declaration(
                root.path(),
                &[],
                &[("WI-C", "package", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-UNRELATED",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .unwrap();

    let mut invalidation = impact(root.path(), "WI-A", 1, "impact-three-levels");
    invalidation.outcome_ids = vec!["base".into()];
    report_impact(&store, invalidation).unwrap();

    let projection = collaboration_projection(&store).unwrap();
    for work_item_id in ["WI-B", "WI-C", "WI-D"] {
        assert!(
            projection
                .affected_work_items
                .iter()
                .any(|id| id == work_item_id),
            "transitive consumer {work_item_id} must be marked affected: {projection:?}"
        );
        assert!(
            !admit_collaboration_action(&store, work_item_id, 1, composition_action(work_item_id))
                .unwrap()
                .allowed,
            "transitive consumer {work_item_id} must be blocked"
        );
    }
    assert!(
        admit_collaboration_action(
            &store,
            "WI-UNRELATED",
            1,
            composition_action("WI-UNRELATED")
        )
        .unwrap()
        .allowed
    );
    assert_eq!(head.len(), 40, "fixture starts from a real committed head");
}

#[test]
fn removing_provider_output_preserves_transitive_invalidation() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-A",
            1,
            declaration(root.path(), &[("base", OutcomeStage::ComposableHead)], &[]),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-B",
            1,
            declaration(
                root.path(),
                &[("build", OutcomeStage::ComposableHead)],
                &[("WI-A", "base", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-C",
            1,
            declaration(
                root.path(),
                &[("package", OutcomeStage::ComposableHead)],
                &[("WI-B", "build", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-D",
            1,
            declaration(
                root.path(),
                &[],
                &[("WI-C", "package", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-UNRELATED",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .unwrap();

    store
        .register(registration(
            root.path(),
            "WI-A",
            2,
            declaration(root.path(), &[], &[]),
        ))
        .expect("new provider generation may remove a published output");

    let projection = collaboration_projection(&store).unwrap();
    let invalidation = projection
        .events
        .iter()
        .find(|event| event.event_id == "auto-impact-WI-A-2")
        .expect("provider identity change persists an invalidation event");
    assert_eq!(
        invalidation.outcome_ids,
        vec!["base"],
        "the event must retain the removed output identity"
    );
    for work_item_id in ["WI-B", "WI-C", "WI-D"] {
        assert!(
            !admit_collaboration_action(&store, work_item_id, 1, composition_action(work_item_id))
                .unwrap()
                .allowed,
            "removed output must invalidate transitive consumer {work_item_id}"
        );
    }
    assert!(
        admit_collaboration_action(
            &store,
            "WI-UNRELATED",
            1,
            composition_action("WI-UNRELATED")
        )
        .unwrap()
        .allowed,
        "unrelated work remains admissible"
    );

    store
        .register(registration(
            root.path(),
            "WI-A",
            3,
            declaration(root.path(), &[], &[]),
        ))
        .expect("provider may advance again after removing its output");
    let later_projection = collaboration_projection(&store).unwrap();
    let historical_invalidation = later_projection
        .events
        .iter()
        .find(|event| event.event_id == "auto-impact-WI-A-2")
        .expect("removed-output invalidation remains readable after another generation");
    assert_eq!(
        historical_invalidation.outcome_ids,
        vec!["base"],
        "advancing the provider must not erase the removed output from its historical invalidation"
    );
    for work_item_id in ["WI-B", "WI-C", "WI-D"] {
        assert!(
            !admit_collaboration_action(&store, work_item_id, 1, composition_action(work_item_id))
                .unwrap()
                .allowed,
            "historical removed-output invalidation must continue through {work_item_id}"
        );
    }
}

#[test]
fn legacy_impact_without_outcome_ids_still_invalidates_transitive_consumers() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-A",
            1,
            declaration(root.path(), &[("base", OutcomeStage::ComposableHead)], &[]),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-B",
            1,
            declaration(
                root.path(),
                &[("build", OutcomeStage::ComposableHead)],
                &[("WI-A", "base", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-C",
            1,
            declaration(
                root.path(),
                &[("package", OutcomeStage::ComposableHead)],
                &[("WI-B", "build", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-D",
            1,
            declaration(
                root.path(),
                &[],
                &[("WI-C", "package", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-UNRELATED",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .unwrap();

    report_impact(&store, impact(root.path(), "WI-A", 1, "legacy-impact-WI-A")).unwrap();
    let legacy_event_path = store.root().join("events/legacy-impact-WI-A.json");
    let mut legacy_event: serde_json::Value =
        serde_json::from_slice(&fs::read(&legacy_event_path).expect("legacy event bytes"))
            .expect("legacy event JSON");
    assert_eq!(legacy_event["outcomeIds"], serde_json::json!([]));
    legacy_event
        .as_object_mut()
        .expect("legacy event object")
        .remove("outcomeIds");
    fs::write(
        &legacy_event_path,
        serde_json::to_vec_pretty(&legacy_event).expect("serialize old event shape"),
    )
    .expect("write old event shape without outcomeIds");

    store
        .register(registration(
            root.path(),
            "WI-A",
            2,
            declaration(root.path(), &[], &[]),
        ))
        .expect("provider generation removes the old output");
    recover_impact(&store, "auto-impact-WI-A-2", "WI-B", 1)
        .expect("isolate the pre-existing legacy event from the new explicit event");

    for work_item_id in ["WI-C", "WI-D"] {
        assert!(
            !admit_collaboration_action(&store, work_item_id, 1, composition_action(work_item_id))
                .unwrap()
                .allowed,
            "legacy all-outcomes impact must invalidate transitive consumer {work_item_id} after the provider removes its output"
        );
    }
    assert!(
        admit_collaboration_action(
            &store,
            "WI-UNRELATED",
            1,
            composition_action("WI-UNRELATED")
        )
        .unwrap()
        .allowed,
        "a legacy provider impact must not block unrelated work"
    );
}

#[test]
fn recovered_impact_is_consumed_for_the_matching_consumer_generation() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    report_impact(
        &store,
        impact(root.path(), "WI-PROVIDER", 1, "impact-recovery"),
    )
    .unwrap();
    assert!(
        !admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"),)
            .unwrap()
            .allowed
    );

    recover_impact(&store, "impact-recovery", "WI-CONSUMER", 1).unwrap();
    let admission =
        admit_collaboration_action(&store, "WI-CONSUMER", 1, composition_action("WI-CONSUMER"))
            .unwrap();
    assert!(admission.allowed);
    assert!(!admission.affected);
}

#[test]
fn tampered_recovery_identity_cannot_suppress_invalidation() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let mut event = impact(root.path(), "WI-PROVIDER", 1, "impact-recovery-validation");
    event.outcome_ids = vec!["api".into()];
    report_impact(&store, event).expect("publish invalidation");
    recover_impact(&store, "impact-recovery-validation", "WI-CONSUMER", 1)
        .expect("record valid recovery");

    let recovery_path = store
        .root()
        .join("recoveries/recovery-impact-recovery-validation-WI-CONSUMER-1.json");
    let valid: serde_json::Value =
        serde_json::from_slice(&fs::read(&recovery_path).expect("recovery bytes"))
            .expect("recovery JSON");
    for (field, replacement) in [
        ("schemaVersion", serde_json::json!(99)),
        (
            "repositoryId",
            serde_json::json!(format!("sha256:{}", "a".repeat(64))),
        ),
        ("consumptionId", serde_json::json!("recovery-copied")),
        ("eventId", serde_json::json!("other-impact")),
        ("providerWorkItemId", serde_json::json!("WI-OTHER")),
        ("providerGeneration", serde_json::json!(2)),
        ("currentProviderGeneration", serde_json::json!(Some(2))),
        ("currentProviderHead", serde_json::json!("foreign-head")),
        (
            "currentProviderContractDigest",
            serde_json::json!(format!("sha256:{}", "b".repeat(64))),
        ),
        ("consumerWorkItemId", serde_json::json!("WI-OTHER")),
        ("consumerGeneration", serde_json::json!(2)),
    ] {
        let mut tampered = valid.clone();
        tampered[field] = replacement;
        fs::write(
            &recovery_path,
            serde_json::to_vec_pretty(&tampered).expect("serialize tampered recovery"),
        )
        .expect("write tampered recovery");

        let inspection = store.inspect().expect("inspect tampered recovery");
        assert!(
            !inspection.unknowns.is_empty(),
            "tampered {field} must be reported as unknown"
        );
        assert!(
            inspection.recoveries.is_empty(),
            "tampered {field} must not enter the trusted projection"
        );
        let admission = admit_collaboration_action(
            &store,
            "WI-CONSUMER",
            1,
            outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "api")]),
        )
        .expect("admission remains queryable");
        assert!(
            !admission.allowed,
            "tampered {field} must not suppress the provider invalidation"
        );
        assert!(
            admission
                .blockers
                .iter()
                .any(|blocker| blocker.starts_with("dependency_impact:")),
            "tampered {field} must preserve the dependency impact blocker"
        );
        fs::write(
            &recovery_path,
            serde_json::to_vec_pretty(&valid).expect("serialize valid recovery"),
        )
        .expect("restore original recovery for next case");
        assert!(
            admit_collaboration_action(
                &store,
                "WI-CONSUMER",
                1,
                outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "api")]),
            )
            .expect("valid recovery admission")
            .allowed,
            "restoring valid {field} binding must consume the event"
        );
    }
}

#[test]
fn tampered_historical_provider_snapshot_cannot_suppress_invalidation() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let mut event = impact(root.path(), "WI-PROVIDER", 1, "impact-historical-snapshot");
    event.outcome_ids = vec!["api".into()];
    report_impact(&store, event).expect("publish invalidation");

    store
        .register(registration(
            root.path(),
            "WI-PROVIDER",
            2,
            declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]),
        ))
        .expect("advance provider generation");
    recover_impact(&store, "impact-historical-snapshot", "WI-CONSUMER", 1)
        .expect("record recovery against the advanced provider");

    let recovery_path = store
        .root()
        .join("recoveries/recovery-impact-historical-snapshot-WI-CONSUMER-1.json");
    let mut tampered: serde_json::Value =
        serde_json::from_slice(&fs::read(&recovery_path).expect("recovery bytes"))
            .expect("recovery JSON");
    assert_eq!(tampered["currentProviderGeneration"], 2);
    tampered["currentProviderGeneration"] = serde_json::json!(1);
    tampered["currentProviderHead"] = serde_json::json!("forged-historical-head");
    tampered["currentProviderContractDigest"] =
        serde_json::json!(digest("forged-historical-contract").to_string());
    fs::write(
        &recovery_path,
        serde_json::to_vec_pretty(&tampered).expect("serialize tampered recovery"),
    )
    .expect("persist tampered historical snapshot");

    let inspection = store.inspect().expect("inspect tampered recovery");
    assert!(
        !inspection.unknowns.is_empty(),
        "an unverifiable historical provider snapshot must be unknown"
    );
    assert!(inspection.recoveries.is_empty());
    let admission = admit_collaboration_action(
        &store,
        "WI-CONSUMER",
        1,
        outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "api")]),
    )
    .expect("query admission after tampering");
    assert!(!admission.allowed);
    assert!(
        admission
            .blockers
            .iter()
            .any(|blocker| blocker.starts_with("dependency_impact:"))
    );
}

#[test]
fn historical_impact_can_be_recovered_after_provider_generation_advances() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let mut event = impact(
        root.path(),
        "WI-PROVIDER",
        1,
        "impact-before-provider-advance",
    );
    event.outcome_ids = vec!["api".into()];
    report_impact(&store, event).unwrap();
    assert!(
        !admit_collaboration_action(
            &store,
            "WI-CONSUMER",
            1,
            outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "api")]),
        )
        .unwrap()
        .allowed
    );

    let advanced = registration(
        root.path(),
        "WI-PROVIDER",
        2,
        declaration(root.path(), &[("api", OutcomeStage::ComposableHead)], &[]),
    );
    store
        .register(advanced)
        .expect("provider generation can advance without changing outcome identity");

    let recovery = recover_impact(&store, "impact-before-provider-advance", "WI-CONSUMER", 1)
        .expect("historical provider event remains recoverable");
    assert_eq!(recovery.provider_generation, 1);
    assert_eq!(recovery.current_provider_generation, Some(2));

    let inspection = store.inspect().unwrap();
    assert!(
        inspection
            .events
            .iter()
            .any(|event| event.event_id == "impact-before-provider-advance")
    );
    assert!(
        admit_collaboration_action(
            &store,
            "WI-CONSUMER",
            1,
            outcome_action("WI-CONSUMER", &[("WI-PROVIDER", "api")]),
        )
        .unwrap()
        .allowed
    );
}

#[test]
fn dependency_cycle_is_diagnosed_without_blocking_unrelated_work() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-A",
            1,
            declaration(
                root.path(),
                &[("a", OutcomeStage::ComposableHead)],
                &[("WI-B", "b", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-B",
            1,
            declaration(
                root.path(),
                &[("b", OutcomeStage::ComposableHead)],
                &[("WI-A", "a", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-C",
            1,
            declaration(root.path(), &[("c", OutcomeStage::ComposableHead)], &[]),
        ))
        .unwrap();
    store
        .register(registration(
            root.path(),
            "WI-D",
            1,
            declaration(
                root.path(),
                &[],
                &[
                    ("WI-B", "b", OutcomeStage::ComposableHead),
                    ("WI-C", "c", OutcomeStage::ComposableHead),
                ],
            ),
        ))
        .unwrap();
    let projection = collaboration_projection(&store).unwrap();
    assert!(
        projection
            .cycles
            .iter()
            .any(|cycle| cycle.contains(&"WI-A".into()))
    );
    assert!(
        !admit_collaboration_action(&store, "WI-A", 1, composition_action("WI-A"))
            .unwrap()
            .allowed
    );
    assert!(
        admit_collaboration_action(&store, "WI-C", 1, composition_action("WI-C"))
            .unwrap()
            .allowed
    );

    let dependent =
        admit_collaboration_action(&store, "WI-D", 1, outcome_action("WI-D", &[("WI-B", "b")]))
            .unwrap();
    assert!(
        !dependent.allowed,
        "a live composition admission must not trust B's Outcome while B is part of a dependency cycle: {dependent:?}"
    );
    let scoped_control =
        admit_collaboration_action(&store, "WI-D", 1, outcome_action("WI-D", &[("WI-C", "c")]))
            .unwrap();
    assert!(
        scoped_control.allowed,
        "an explicit action that consumes only the independent C outcome remains allowed: {scoped_control:?}"
    );
    let release = admit_collaboration_action(
        &store,
        "WI-D",
        1,
        CollaborationAction {
            kind: CollaborationActionKind::ResourceRelease,
            consumer_work_item_id: "WI-D".into(),
            outcomes: Vec::new(),
        },
    )
    .unwrap();
    assert!(
        release.allowed,
        "cycle dependence must not stop resource egress: {release:?}"
    );
    store
        .register(registration(
            root.path(),
            "WI-B",
            2,
            declaration(root.path(), &[("b", OutcomeStage::ComposableHead)], &[]),
        ))
        .expect("a new generation can remove its obsolete dependency");
    let corrected = collaboration_projection(&store).unwrap();
    assert!(corrected.cycles.is_empty(), "{corrected:?}");
    assert!(
        corrected
            .blockers
            .values()
            .flatten()
            .all(|message| !message.starts_with("dependency_cycle:"))
    );
    for (id, generation) in [("WI-B", 2), ("WI-C", 1)] {
        assert!(
            admit_collaboration_action(&store, id, generation, composition_action(id))
                .unwrap()
                .allowed,
            "{id} should be able to proceed after scoped correction"
        );
    }
}

#[test]
fn pause_request_is_explicit_and_resume_refreshes_before_admission() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let request = CoordinationRequest {
        schema_version: 1,
        request_id: "pause-1".into(),
        repository_id: repository_id(root.path()),
        target_work_item_id: "WI-CONSUMER".into(),
        target_generation: 1,
        intent: CoordinationIntent::RequestSafePause,
        state: CoordinationRequestState::Requested,
        reason: "provider changed".into(),
    };
    request_safe_pause(&store, request.clone()).unwrap();
    acknowledge_pause(&store, "pause-1", CoordinationRequestState::Acknowledged).unwrap();
    acknowledge_pause(&store, "pause-1", CoordinationRequestState::SafelyPaused).unwrap();
    let admission = resume_and_re_evaluate(&store, "WI-CONSUMER", 1).unwrap();
    assert!(admission.allowed);
    assert_eq!(admission.refreshed_events, 0);
    let projection = refresh_dependency_state(&store, "WI-CONSUMER", 1).unwrap();
    assert_eq!(
        projection.requests[0].state,
        CoordinationRequestState::Resumed
    );
}

#[test]
fn safely_paused_composition_is_rejected_before_spawn_and_unrelated_work_continues() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    store
        .register(registration(
            root.path(),
            "WI-UNRELATED",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .unwrap();
    let request = CoordinationRequest {
        schema_version: 1,
        request_id: "pause-before-spawn".into(),
        repository_id: repository_id(root.path()),
        target_work_item_id: "WI-CONSUMER".into(),
        target_generation: 1,
        intent: CoordinationIntent::RequestSafePause,
        state: CoordinationRequestState::Requested,
        reason: "pause before composition boundary".into(),
    };
    request_safe_pause(&store, request).unwrap();
    acknowledge_pause(
        &store,
        "pause-before-spawn",
        CoordinationRequestState::Acknowledged,
    )
    .unwrap();
    acknowledge_pause(
        &store,
        "pause-before-spawn",
        CoordinationRequestState::SafelyPaused,
    )
    .unwrap();
    let paused_projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert_eq!(paused_projection.state, "blocked");
    assert!(
        paused_projection
            .blockers
            .iter()
            .any(|blocker| blocker.starts_with("coordination_safely_paused:"))
    );

    let marker = root.path().join("target/paused-marker");
    let blocked = run_admitted_composition(
        &store,
        "WI-CONSUMER",
        1,
        composition_input(root.path(), &marker),
    )
    .expect_err("SafelyPaused must stop composition before spawn");
    assert!(blocked.to_string().contains("coordination_safely_paused"));
    assert!(!marker.exists());
    assert!(
        admit_collaboration_action(
            &store,
            "WI-UNRELATED",
            1,
            composition_action("WI-UNRELATED")
        )
        .unwrap()
        .allowed
    );
}

#[test]
fn fixed_runtime_is_rejected_before_any_coordination_directory_is_written() {
    let root = repository();
    let old = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: "0.2.105".into(),
        runtime_digest: digest("fixed-runtime"),
        capability: "lifecycle_v1".into(),
    };
    let result = CoordinationStore::open(&GitRepository::discover(root.path()).unwrap(), old);
    assert!(matches!(
        result,
        Err(CoordinationError::Runtime(
            cockpit_protocol::RuntimeCapabilityError::UnsupportedCapability
        )) | Err(CoordinationError::Runtime(
            cockpit_protocol::RuntimeCapabilityError::FixedLifecycleRuntime(_)
        ))
    ));
    assert!(!root.path().join(".git/.ai-cockpit").exists());
}

#[test]
fn unavailable_expired_and_duplicate_pause_requests_stay_distinct() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let request = CoordinationRequest {
        schema_version: 1,
        request_id: "pause-unavailable".into(),
        repository_id: repository_id(root.path()),
        target_work_item_id: "WI-CONSUMER".into(),
        target_generation: 1,
        intent: CoordinationIntent::RequestSafePause,
        state: CoordinationRequestState::Requested,
        reason: "pause at boundary".into(),
    };
    assert_eq!(
        request_safe_pause(&store, request.clone()).unwrap(),
        request
    );
    assert_eq!(
        request_safe_pause(&store, request.clone()).unwrap(),
        request
    );
    acknowledge_pause(
        &store,
        "pause-unavailable",
        CoordinationRequestState::Unavailable,
    )
    .unwrap();

    let expired = CoordinationRequest {
        request_id: "pause-expired".into(),
        ..request
    };
    request_safe_pause(&store, expired).unwrap();
    acknowledge_pause(&store, "pause-expired", CoordinationRequestState::Expired).unwrap();
    let projection = collaboration_projection(&store).unwrap();
    let states = projection
        .requests
        .iter()
        .map(|request| request.state)
        .collect::<Vec<_>>();
    assert!(states.contains(&CoordinationRequestState::Unavailable));
    assert!(states.contains(&CoordinationRequestState::Expired));
}

#[test]
fn old_pause_request_cannot_control_a_new_execution_generation() {
    let root = repository();
    let store = store(root.path());
    register_provider_and_consumer(&store, root.path(), OutcomeStage::ComposableHead);
    let request = CoordinationRequest {
        schema_version: 1,
        request_id: "pause-old-generation".into(),
        repository_id: repository_id(root.path()),
        target_work_item_id: "WI-CONSUMER".into(),
        target_generation: 1,
        intent: CoordinationIntent::RequestSafePause,
        state: CoordinationRequestState::Requested,
        reason: "old run".into(),
    };
    request_safe_pause(&store, request).unwrap();
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            2,
            declaration(
                root.path(),
                &[],
                &[("WI-PROVIDER", "api", OutcomeStage::ComposableHead)],
            ),
        ))
        .unwrap();
    let result = acknowledge_pause(
        &store,
        "pause-old-generation",
        CoordinationRequestState::Acknowledged,
    );
    assert!(matches!(
        result,
        Err(CoordinationError::StaleGeneration { .. })
    ));
}

#[test]
fn linked_worktree_head_drift_is_scoped_and_unowned_corruption_is_not() {
    let root = repository();
    attach(root.path()).unwrap();
    let owner = tempfile::tempdir().unwrap();
    let linked = |name: &str| {
        let checkout = owner.path().join(name);
        run(
            root.path(),
            &[
                "worktree",
                "add",
                "-qb",
                name,
                checkout.to_str().unwrap(),
                "main",
            ],
        );
        attach(&checkout).unwrap();
        for file in ["cockpit.toml", "project.json", "agent-interface.json"] {
            fs::copy(
                root.path().join(".ai").join(file),
                checkout.join(".ai").join(file),
            )
            .unwrap();
        }
        checkout
    };
    let provider = linked("provider");
    let consumer = linked("consumer");
    let transitive = linked("transitive");
    let independent = linked("independent");
    let shared = linked("shared");
    let store = store(root.path());
    let stage = OutcomeStage::ComposableHead;
    let mut provider_declaration = declaration(&provider, &[("api", stage)], &[]);
    let claim = cockpit_protocol::ResourceClaim {
        resource_id: "shared-fixture-cache".into(),
        mode: cockpit_protocol::ResourceClaimMode::Exclusive,
        serial: false,
    };
    provider_declaration.resource_claims.push(claim.clone());
    for (path, id, declaration) in [
        (
            provider.as_path(),
            "WI-PROVIDER",
            provider_declaration.clone(),
        ),
        (
            consumer.as_path(),
            "WI-CONSUMER",
            declaration(
                &consumer,
                &[("derived", stage)],
                &[("WI-PROVIDER", "api", stage)],
            ),
        ),
        (
            transitive.as_path(),
            "WI-TRANSITIVE",
            declaration(&transitive, &[], &[("WI-CONSUMER", "derived", stage)]),
        ),
        (
            independent.as_path(),
            "WI-INDEPENDENT",
            declaration(&independent, &[], &[]),
        ),
        (shared.as_path(), "WI-SHARED", {
            let mut value = declaration(&shared, &[], &[]);
            value.resource_claims.push(claim);
            value
        }),
    ] {
        store
            .register(registration(path, id, 1, declaration))
            .unwrap();
    }
    let check = |id| admit_collaboration_action(&store, id, 1, composition_action(id)).unwrap();
    assert!(check("WI-INDEPENDENT").allowed);
    assert!(check("WI-TRANSITIVE").allowed);
    let stale_path = store.registration_path("WI-PROVIDER");
    let before = fs::read(&stale_path).unwrap();
    run(
        &provider,
        &["commit", "--allow-empty", "-qm", "provider advances"],
    );
    let projection = collaboration_projection(&store).unwrap();
    assert!(projection.unknowns.is_empty(), "{projection:?}");
    assert_eq!(projection.stale_head_registrations.len(), 1);
    assert!(
        projection
            .stale_head_registrations
            .contains_key("WI-PROVIDER")
    );
    let independent_admission = check("WI-INDEPENDENT");
    assert!(independent_admission.allowed, "{independent_admission:?}");
    for id in ["WI-CONSUMER", "WI-TRANSITIVE", "WI-SHARED"] {
        let affected = check(id);
        assert!(!affected.allowed, "{affected:?}");
        assert!(
            affected
                .blockers
                .iter()
                .any(|blocker| blocker == "registration_head_refresh_required:WI-PROVIDER"),
            "{affected:?}"
        );
    }
    let observer_runtime = cockpit_protocol::RuntimeContext {
        runtime_version: runtime().runtime_version,
        protocol_version: 1,
        runtime_digest: runtime().runtime_digest,
    };
    let observed = cockpit_repository::collaboration_outcome_projection(
        &consumer,
        "WI-CONSUMER",
        &observer_runtime,
    );
    assert_eq!(observed.state, "blocked", "{observed:?}");
    assert!(
        observed.next_action.contains("current HEAD and generation"),
        "{observed:?}"
    );
    assert!(observed.unknowns.is_empty(), "{observed:?}");
    let observed = cockpit_repository::collaboration_outcome_projection(
        &independent,
        "WI-INDEPENDENT",
        &observer_runtime,
    );
    assert_eq!(observed.state, "allowed", "{observed:?}");
    assert_eq!(fs::read(&stale_path).unwrap(), before);

    let malformed = store.registration_path("WI-UNOWNED");
    fs::write(&malformed, b"not a registration").unwrap();
    let uncertain = check("WI-INDEPENDENT");
    assert!(
        !uncertain.allowed && !uncertain.unknowns.is_empty(),
        "{uncertain:?}"
    );
    assert_eq!(fs::read(&malformed).unwrap(), b"not a registration");
    fs::remove_file(malformed).unwrap();

    let provider_head = GitRepository::discover(&provider)
        .unwrap()
        .topology()
        .unwrap()
        .head
        .unwrap();
    provider_declaration.provided_outcomes[0].published_head = provider_head;
    store
        .register(registration(
            &provider,
            "WI-PROVIDER",
            2,
            provider_declaration,
        ))
        .unwrap();
    assert!(
        collaboration_projection(&store)
            .unwrap()
            .stale_head_registrations
            .is_empty()
    );
    assert!(check("WI-INDEPENDENT").allowed);
}

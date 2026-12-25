use super::*;
use cockpit_protocol::{
    CollaborationDeclaration, ConsumedOutcome, IntegrationResponsibility, OutcomeStage,
    ProvidedOutcome, RuntimeCapabilityBinding,
};

fn git(root: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git command")
            .success()
    );
}

fn repository() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("repository root");
    git(root.path(), &["init", "-q"]);
    git(root.path(), &["config", "core.autocrlf", "false"]);
    git(
        root.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    git(
        root.path(),
        &["config", "user.name", "Outcome publication test"],
    );
    fs::write(root.path().join("README.md"), "initial\n").expect("README");
    fs::create_dir_all(root.path().join("target")).expect("target directory");
    fs::write(root.path().join("target/outcome.json"), "{}\n").expect("outcome evidence");
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "initial"]);
    git(root.path(), &["branch", "-M", "main"]);
    crate::attach(root.path()).expect("attach repository");
    root
}

fn registration(
    root: &Path,
    work_item_id: &str,
    provider: bool,
    consumer: bool,
) -> WorktreeRegistration {
    registration_with_checks(root, work_item_id, provider, consumer, Vec::new())
}

fn registration_with_checks(
    root: &Path,
    work_item_id: &str,
    provider: bool,
    consumer: bool,
    verification_commands: Vec<String>,
) -> WorktreeRegistration {
    crate::start_work_item_with_options(
        root,
        work_item_id,
        "outcome publication concurrency test",
        "serialize verification-required registration with outcome publication",
        &[".ai/**".into(), "README.md".into(), "target/**".into()],
        &crate::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["publication is bound to current coordination facts".into()],
            ..crate::WorkItemStartOptions::default()
        },
    )
    .expect("start test Work Item");
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
            .expect("Contract JSON");
    if !verification_commands.is_empty() {
        contract_value["verification"] = serde_json::Value::Array(
            verification_commands
                .into_iter()
                .map(|check| serde_json::json!({"check": check, "required": true}))
                .collect(),
        );
        fs::write(&contract_path, serde_json::to_vec(&contract_value).unwrap()).unwrap();
    }
    let contract_digest = cockpit_protocol::digest_json(&contract_value).expect("Contract digest");
    let topology = GitRepository::discover(root)
        .expect("discover repository")
        .topology()
        .expect("repository topology");
    let head = topology.head.expect("head");
    let provided_outcomes = if provider {
        vec![ProvidedOutcome {
            outcome_id: "api".into(),
            interface_contract: "api-v1".into(),
            behavior_contract: "stable behavior".into(),
            published_head: head.clone(),
            stage: OutcomeStage::ComposableHead,
            evidence_refs: vec!["target/outcome.json".into()],
        }]
    } else {
        Vec::new()
    };
    let consumed_outcomes = if consumer {
        vec![ConsumedOutcome {
            provider_work_item_id: "WI-PROVIDER".into(),
            outcome_id: "api".into(),
            minimum_stage: OutcomeStage::ComposableHead,
            verification_required: true,
        }]
    } else {
        Vec::new()
    };
    let declaration = CollaborationDeclaration {
        provided_outcomes,
        consumed_outcomes,
        resource_claims: Vec::new(),
        integration_responsibility: IntegrationResponsibility {
            responsible_work_item_id: work_item_id.into(),
            target_branch: "main".into(),
            composition_order: Vec::new(),
            rationale: "deterministic publication race test".into(),
        },
        composition_verification: Default::default(),
    };
    WorktreeRegistration {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        repository_id: crate::repository_id(root),
        work_item_id: work_item_id.into(),
        contract_digest,
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        branch: topology.branch.expect("branch"),
        head,
        generation: 1,
        declaration,
        runtime: RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: "0.2.113".into(),
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"test-runtime"),
            capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
        },
        environment: None,
    }
}

#[test]
fn typed_outcome_publication_rejects_foreign_repository_and_stale_generation() {
    let root = repository();
    let git_repository = GitRepository::discover(root.path()).expect("discover repository");
    let provider = registration(root.path(), "WI-PROVIDER", true, false);
    let repository_id = provider.repository_id.clone();
    let store = CoordinationStore::open(&git_repository, provider.runtime.clone())
        .expect("open coordination store");
    store.register(provider).expect("register provider");
    let event = cockpit_protocol::CoordinationEvent {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        event_id: "synthetic-outcome-binding".into(),
        repository_id: repository_id.clone(),
        work_item_id: "WI-PROVIDER".into(),
        generation: 1,
        kind: cockpit_protocol::CoordinationEventKind::OutcomePublished,
        source: "synthetic outcome binding test".into(),
        evidence_refs: Vec::new(),
        evidence_digests: Default::default(),
        outcome_ids: vec!["api".into()],
        environment_change: None,
    };
    let foreign = cockpit_protocol::CoordinationEvent {
        repository_id: cockpit_core::Digest::sha256_bytes(b"foreign outcome repository"),
        ..event.clone()
    };
    let rejected = store.publish_validated_outcome_event(foreign, |_, _, _, _| {
        panic!("foreign repository must be denied before publication validation")
    });
    assert!(
        matches!(rejected, Err(CoordinationError::RecoveryRequired(message)) if message.contains("event repository identity differs"))
    );
    let stale = cockpit_protocol::CoordinationEvent {
        generation: 2,
        ..event
    };
    let rejected = store.publish_validated_outcome_event(stale, |_, _, _, _| {
        panic!("stale generation must be denied before publication validation")
    });
    assert!(matches!(
        rejected,
        Err(CoordinationError::StaleGeneration {
            expected: 1,
            actual: 2,
            ..
        })
    ));
    assert!(
        store
            .inspect()
            .expect("inspect coordination store")
            .events
            .is_empty()
    );
    let exact = publish_outcome(&store, "WI-PROVIDER", 1, "api")
        .expect("exact current provider publication");
    assert_eq!(exact.repository_id, repository_id);
    assert_eq!(exact.generation, 1);
}

#[test]
fn publish_outcome_observes_consumer_registered_before_locked_append() {
    let root = repository();
    let git_repository = GitRepository::discover(root.path()).expect("discover repository");
    let store = CoordinationStore::open(
        &git_repository,
        RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: "0.2.113".into(),
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"test-runtime"),
            capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
        },
    )
    .expect("open coordination store");
    store
        .register(registration(root.path(), "WI-PROVIDER", true, false))
        .expect("register provider");
    let consumer = registration(root.path(), "WI-CONSUMER", false, true);

    let result = publish_outcome_with_pre_append(&store, "WI-PROVIDER", 1, "api", || {
        store
            .register(consumer)
            .expect("register verification-required consumer at the prepared-event boundary");
    });

    assert!(
        matches!(&result, Err(CoordinationError::RecoveryRequired(message)) if message.contains("verification receipt")),
        "typed publication must include a consumer committed immediately before the append transaction: {result:?}"
    );
    assert!(
        store
            .inspect()
            .expect("inspect coordination store")
            .events
            .is_empty(),
        "a publication rejected by a newly registered verification requirement must not append an event"
    );

    let reverse_root = repository();
    let reverse_repository =
        GitRepository::discover(reverse_root.path()).expect("discover reverse-order repo");
    let reverse_store = CoordinationStore::open(
        &reverse_repository,
        RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: "0.2.113".into(),
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"test-runtime"),
            capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
        },
    )
    .expect("open reverse-order coordination store");
    reverse_store
        .register(registration(
            reverse_root.path(),
            "WI-PROVIDER",
            true,
            false,
        ))
        .expect("register reverse-order provider");
    publish_outcome(&reverse_store, "WI-PROVIDER", 1, "api")
        .expect("publish before the consumer requires verification");
    reverse_store
        .register(registration(
            reverse_root.path(),
            "WI-CONSUMER",
            false,
            true,
        ))
        .expect("register reverse-order consumer");
    let reverse_projection =
        collaboration_projection(&reverse_store).expect("inspect reverse lock order");
    assert!(
        reverse_projection
            .blockers
            .get("WI-CONSUMER")
            .is_some_and(|blockers| blockers
                .iter()
                .any(|blocker| { blocker == "dependency_evidence_missing:WI-PROVIDER:api" })),
        "a consumer registered after publication must still require current verification evidence: {:?}",
        reverse_projection.blockers
    );
}

#[test]
fn pause_committed_after_initial_admission_blocks_the_process_start_boundary() {
    let root = repository();
    let git_repository = GitRepository::discover(root.path()).expect("discover repository");
    let store = CoordinationStore::open(
        &git_repository,
        RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: "0.2.113".into(),
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"test-runtime"),
            capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
        },
    )
    .expect("open coordination store");
    store
        .register(registration(root.path(), "WI-SOLO", false, false))
        .expect("register composition owner");
    let action = CollaborationAction {
        kind: CollaborationActionKind::Composition,
        consumer_work_item_id: "WI-SOLO".into(),
        outcomes: Vec::new(),
    };
    assert!(
        admit_collaboration_action(&store, "WI-SOLO", 1, action.clone())
            .expect("initial admission")
            .allowed
    );

    let request = CoordinationRequest {
        schema_version: 1,
        request_id: "pause-after-admission".into(),
        repository_id: crate::repository_id(root.path()),
        target_work_item_id: "WI-SOLO".into(),
        target_generation: 1,
        intent: CoordinationIntent::RequestSafePause,
        state: CoordinationRequestState::Requested,
        reason: "pause arrived while composition was preparing".into(),
    };
    request_safe_pause(&store, request).expect("request safe pause");
    acknowledge_pause(
        &store,
        "pause-after-admission",
        CoordinationRequestState::Acknowledged,
    )
    .expect("acknowledge pause");
    acknowledge_pause(
        &store,
        "pause-after-admission",
        CoordinationRequestState::SafelyPaused,
    )
    .expect("confirm safe pause");

    let mut spawn_called = false;
    let result = with_admitted_composition_operation(
        &store,
        "WI-SOLO",
        1,
        action,
        || Ok(()),
        || {
            spawn_called = true;
            Err::<(), _>("test spawn should not be reached".into())
        },
    );
    assert!(
        result
            .expect_err("the fresh process-start admission must observe the pause")
            .contains("coordination_safely_paused")
    );
    assert!(!spawn_called, "the child spawn closure must not run");
}

#[cfg(unix)]
#[test]
fn stalled_composition_target_git_is_bounded_and_releases_shared_phase() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempfile::tempdir().unwrap();
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join("git"))
        .find(|path| path.is_absolute() && path.is_file())
        .expect("find real Git");
    let wrapper = fixture.path().join("git");
    fs::write(
        &wrapper,
        r#"#!/bin/sh
if [ -f "$COCKPIT_TEST_HOME/count" ]; then
    for arg in "$@"; do
        if [ "$arg" = "--git-dir" ]; then
            printf 'topology\n' >> "$COCKPIT_TEST_HOME/topology-observations"
        fi
    done
fi
if [ -f "$COCKPIT_TEST_HOME/arm" ]; then
    for arg in "$@"; do
        case "$arg" in
            show-ref|--end-of-options)
                printf 'no_lazy_fetch=%s\n' "$GIT_NO_LAZY_FETCH" > "$COCKPIT_TEST_HOME/entered"
                /bin/sleep 9
                printf 'unbounded\n' > "$COCKPIT_TEST_HOME/late"
                ;;
        esac
    done
fi
exec "$COCKPIT_TEST_REAL_GIT" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(fixture.path().to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "collaboration::outcome_publication_tests::stalled_composition_target_git_fixture",
            "--ignored",
            "--nocapture",
        ])
        .env("PATH", path)
        .env("COCKPIT_TEST_HOME", fixture.path())
        .env("COCKPIT_TEST_REAL_GIT", git)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(50);
    loop {
        if let Some(exit) = child.try_wait().unwrap() {
            assert!(exit.success());
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("composition fixture failed to report its terminal outcome");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        fs::read_to_string(fixture.path().join("entered")).unwrap(),
        "no_lazy_fetch=1\n"
    );
    assert!(!fixture.path().join("late").exists());
}

#[cfg(unix)]
#[test]
#[ignore = "subprocess fixture with private PATH"]
fn stalled_composition_target_git_fixture() {
    let Ok(home) = std::env::var("COCKPIT_TEST_HOME") else {
        return;
    };
    let home = Path::new(&home);
    let root = repository();
    let git = GitRepository::discover(root.path()).unwrap();
    const TARGET_BRANCH: &str = "composition-target";
    const TARGET_REF: &str = "refs/heads/composition-target";
    let mut entry =
        registration_with_checks(root.path(), "WI-SOLO", false, false, vec!["true".into()]);
    entry.declaration.integration_responsibility.target_branch = TARGET_BRANCH.into();
    self::git(root.path(), &["update-ref", TARGET_REF, &entry.head]);
    let unrelated = registration(root.path(), "WI-UNRELATED", false, false);
    let store = CoordinationStore::open(&git, entry.runtime.clone()).unwrap();
    store.register(entry.clone()).unwrap();
    store.register(unrelated).unwrap();
    let input = CompositionInput {
        repository_root: root.path().into(),
        state_dir: store.root().join("compositions"),
        binding: cockpit_protocol::CompositionBinding {
            schema_version: 1,
            repository_id: entry.repository_id.clone(),
            binding_id: "bounded-target-fixture".into(),
            target_branch: TARGET_BRANCH.into(),
            target_sha: entry.head.clone(),
            participant_work_items: vec![entry.work_item_id.clone()],
            participant_heads: vec![entry.head.clone()],
            contract_digests: vec![entry.contract_digest.clone()],
            verifier: entry.runtime.clone(),
        },
        identity: Default::default(),
        commands: vec![cockpit_verification::composition::CompositionCommand {
            node_id: "known-target".into(),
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
    let action = |id: &str| CollaborationAction {
        kind: CollaborationActionKind::Composition,
        consumer_work_item_id: id.into(),
        outcomes: Vec::new(),
    };
    let verify_input = |candidate: &CompositionInput| {
        let mut observed = candidate.clone();
        let blockers = verify_composition_identity(&store, "WI-SOLO", 1, &mut observed, None)
            .map_err(|e| e.to_string())?;
        if blockers.is_empty() {
            Ok(())
        } else {
            Err(blockers.join(", "))
        }
    };
    let verify = || verify_input(&input);
    let refuse = |candidate: &CompositionInput, expected: &str| {
        let mut spawn_called = false;
        let refused = with_admitted_composition_operation(
            &store,
            "WI-SOLO",
            1,
            action("WI-SOLO"),
            || verify_input(candidate),
            || {
                spawn_called = true;
                Ok(true)
            },
        )
        .expect_err("target drift must deny instead of launching composition");
        assert!(refused.contains(expected), "{refused}");
        assert!(
            !spawn_called,
            "a nonexact target must not reach the child spawn closure"
        );
    };
    let mut same_prefix_wrong = input.clone();
    let last = same_prefix_wrong.binding.target_sha.pop().unwrap();
    same_prefix_wrong
        .binding
        .target_sha
        .push(if last == '0' { '1' } else { '0' });
    assert_eq!(same_prefix_wrong.binding.target_sha.len(), entry.head.len());
    refuse(&same_prefix_wrong, "composition_target_head_mismatch");

    let changed = Command::new("git")
        .args([
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            &entry.head,
            "-m",
            "changed composition target",
        ])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(changed.status.success(), "{changed:?}");
    let changed = String::from_utf8(changed.stdout).unwrap();
    let changed = changed.trim();
    assert_ne!(changed, entry.head);
    self::git(
        root.path(),
        &["update-ref", TARGET_REF, changed, &entry.head],
    );
    assert_eq!(local_target(&git, TARGET_BRANCH).unwrap(), changed);
    refuse(&input, "composition_target_head_mismatch");
    self::git(
        root.path(),
        &["update-ref", TARGET_REF, &entry.head, changed],
    );
    assert_eq!(local_target(&git, TARGET_BRANCH).unwrap(), entry.head);

    self::git(root.path(), &["update-ref", "-d", TARGET_REF, &entry.head]);
    assert!(local_target(&git, TARGET_BRANCH).is_err());
    refuse(&input, "composition_target_head_unknown");
    self::git(root.path(), &["update-ref", TARGET_REF, &entry.head]);
    assert_eq!(local_target(&git, TARGET_BRANCH).unwrap(), entry.head);
    let started = Instant::now();
    let failure = with_admitted_composition_operation::<(), _, _>(
        &store,
        "WI-SOLO",
        1,
        action("WI-SOLO"),
        || {
            fs::write(home.join("arm"), b"enabled").unwrap();
            verify()
        },
        || panic!("unknown target must not reach process start"),
    )
    .expect_err("stalled target must deny");
    assert!(
        failure.contains("composition_target_head_unknown"),
        "{failure}"
    );
    assert!(started.elapsed() < Duration::from_secs(7), "{started:?}");
    fs::remove_file(home.join("arm")).unwrap();
    assert!(
        with_admitted_composition_operation(
            &store,
            "WI-UNRELATED",
            1,
            action("WI-UNRELATED"),
            || Ok(()),
            || Ok(true),
        )
        .unwrap()
    );
    fs::write(home.join("count"), b"enabled").unwrap();
    assert!(
        with_admitted_composition_operation(
            &store,
            "WI-SOLO",
            1,
            action("WI-SOLO"),
            verify,
            || Ok(true),
        )
        .unwrap()
    );
    assert_eq!(
        fs::read_to_string(home.join("topology-observations")).unwrap(),
        "topology\ntopology\ntopology\ntopology\n",
        "admission and independent identity each observe both registered worktrees once"
    );
}

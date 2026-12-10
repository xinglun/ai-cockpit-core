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
    let contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
            .expect("Contract JSON");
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

use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, ConsumedOutcome, CoordinationEvent, CoordinationEventKind,
    CoordinationIntent, CoordinationRequest, CoordinationRequestState,
    ENVIRONMENT_DRIFT_CAPABILITY, EnvironmentDriftRequest, EnvironmentObservation, OutcomeStage,
    ProvidedOutcome, ResourceClaim, ResourceClaimMode, ResourceReservation,
    RuntimeCapabilityBinding, WorktreeRegistration,
};
use cockpit_repository::{
    CoordinationError, CoordinationStore, WorkItemStartOptions, attach, release_resources,
    repository_id, reserve_resources, start_work_item_with_options,
};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::thread;

#[path = "coordination_store/legacy_resource_projection.rs"]
mod legacy_resource_projection;

#[path = "coordination_store/logical_resource_retirement.rs"]
mod logical_resource_retirement;

#[path = "coordination_store/recovery_binding.rs"]
mod recovery_binding;

fn digest(label: &str) -> Digest {
    Digest::sha256_bytes(label.as_bytes())
}

fn repository() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("tempdir");
    run(root.path(), &["init", "-q"]);
    run(
        root.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    run(root.path(), &["config", "user.name", "Test"]);
    fs::write(root.path().join("README.md"), "initial\n").expect("write");
    fs::create_dir_all(root.path().join("target/evidence")).expect("evidence directory");
    fs::create_dir_all(root.path().join("evidence")).expect("recovery evidence directory");
    fs::write(root.path().join("target/evidence.json"), "{}\n").expect("event evidence");
    fs::write(root.path().join("target/impact.json"), "{}\n").expect("impact evidence");
    fs::write(root.path().join("evidence/impact.json"), "{}\n").expect("recovery evidence");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "initial"]);
    root
}

fn run(root: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git command")
            .success()
    );
}

fn binding() -> RuntimeCapabilityBinding {
    RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: "0.2.113".into(),
        runtime_digest: digest("candidate-runtime"),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

fn store(root: &Path) -> CoordinationStore {
    let git = GitRepository::discover(root).expect("discover");
    CoordinationStore::open(&git, binding()).expect("store")
}

fn contract_digest(root: &Path, work_item_id: &str) -> Digest {
    if !root.join(".ai/cockpit.toml").exists() {
        attach(root).expect("attach repository");
    }
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !path.exists() {
        start_work_item_with_options(
            root,
            work_item_id,
            "coordination test",
            "bind coordination records to observed facts",
            &[".ai/**".into(), "README.md".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                out_of_scope: vec!["target/**".into()],
                acceptance_criteria: vec!["identity remains bound".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start test Work Item");
    }
    let value: serde_json::Value =
        serde_json::from_slice(&fs::read(path).expect("Contract bytes")).expect("Contract JSON");
    cockpit_protocol::digest_json(&value).expect("Contract digest")
}

fn registration(root: &Path, work_item_id: &str, generation: u64) -> WorktreeRegistration {
    let contract_digest = contract_digest(root, work_item_id);
    let git = GitRepository::discover(root).expect("discover");
    let topology = git.topology().expect("topology");
    WorktreeRegistration {
        schema_version: 1,
        repository_id: repository_id(root),
        work_item_id: work_item_id.into(),
        contract_digest,
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        branch: topology.branch.expect("branch"),
        head: topology.head.expect("head"),
        generation,
        declaration: CollaborationDeclaration::default(),
        runtime: binding(),
        environment: None,
    }
}

fn registration_with_outcome(root: &Path, work_item_id: &str) -> WorktreeRegistration {
    let mut value = registration(root, work_item_id, 1);
    value.declaration.provided_outcomes = vec![ProvidedOutcome {
        outcome_id: "api".into(),
        interface_contract: "api-v1".into(),
        behavior_contract: "stable behavior".into(),
        published_head: value.head.clone(),
        stage: OutcomeStage::ComposableHead,
        evidence_refs: vec!["target/evidence.json".into()],
    }];
    value
}

#[cfg(unix)]
fn replace_target_directory_with_external_symlink(root: &Path, outside: &Path) {
    use std::os::unix::fs::symlink;

    let target = root.join("target");
    let backup = root.join("target-before-parent-symlink");
    fs::rename(&target, &backup).expect("preserve target directory");
    symlink(outside, target).expect("link target directory outside worktree");
}

fn reservation(
    root: &Path,
    work_item_id: &str,
    reservation_id: &str,
    resources: &[&str],
) -> ResourceReservation {
    ResourceReservation {
        schema_version: 1,
        repository_id: repository_id(root),
        reservation_id: reservation_id.into(),
        work_item_id: work_item_id.into(),
        generation: 1,
        resources: resources
            .iter()
            .map(|resource_id| ResourceClaim {
                resource_id: (*resource_id).into(),
                mode: ResourceClaimMode::Exclusive,
                serial: true,
            })
            .collect(),
    }
}

fn coordination_request(
    root: &Path,
    request_id: &str,
    state: CoordinationRequestState,
) -> CoordinationRequest {
    CoordinationRequest {
        schema_version: 1,
        request_id: request_id.into(),
        repository_id: repository_id(root),
        target_work_item_id: "WI-REQUEST".into(),
        target_generation: 1,
        intent: CoordinationIntent::RequestSafePause,
        state,
        reason: "test coordination request".into(),
    }
}

#[test]
fn duplicate_registration_and_event_are_idempotent() {
    let root = repository();
    let store = store(root.path());
    let registration = registration(root.path(), "WI-A", 1);
    let registered = store.register(registration.clone()).unwrap();
    assert!(registered.environment.is_some());
    assert_eq!(store.register(registration.clone()).unwrap(), registered);

    let event = CoordinationEvent {
        schema_version: 1,
        event_id: "event-1".into(),
        repository_id: repository_id(root.path()),
        work_item_id: "WI-A".into(),
        generation: 1,
        kind: CoordinationEventKind::Impact,
        source: "test".into(),
        evidence_refs: vec!["target/evidence.json".into()],
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    let published = store.publish_event(event.clone()).unwrap();
    assert_eq!(store.publish_event(event.clone()).unwrap(), published);
    let serialized = serde_json::to_value(published).expect("serialized event");
    assert_eq!(
        serialized["evidenceDigests"],
        serde_json::json!({
            "target/evidence.json": Digest::sha256_bytes(b"{}\n").to_string()
        })
    );
}

#[test]
fn concurrent_event_replay_keeps_one_bound_record_after_reopen() {
    let root = repository();
    let store = store(root.path());
    let registration = registration(root.path(), "WI-A", 1);
    store.register(registration).expect("register A");

    let event = CoordinationEvent {
        schema_version: 1,
        event_id: "event-concurrent".into(),
        repository_id: repository_id(root.path()),
        work_item_id: "WI-A".into(),
        generation: 1,
        kind: CoordinationEventKind::Impact,
        source: "test".into(),
        evidence_refs: vec!["target/evidence.json".into()],
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    let barrier = std::sync::Barrier::new(2);
    let (first, second) = thread::scope(|scope| {
        let publish = || {
            let store = crate::store(root.path());
            barrier.wait();
            store.publish_event(event.clone()).expect("publish event")
        };
        let first = scope.spawn(publish);
        let second = scope.spawn(publish);
        (
            first.join().expect("first writer"),
            second.join().expect("second writer"),
        )
    });
    assert_eq!(first, second);
    assert_eq!(first.repository_id, event.repository_id);
    assert_eq!(first.work_item_id, event.work_item_id);
    assert_eq!(first.generation, event.generation);
    assert_eq!(
        first.evidence_digests,
        [("target/evidence.json".into(), digest("{}\n"))].into()
    );

    let directory = store.root().join("events");
    let path = directory.join("event-concurrent.json");
    assert_eq!(
        fs::read_dir(&directory).expect("events directory").count(),
        1
    );
    let recorded = fs::read(&path).expect("read event");
    let recorded_event: CoordinationEvent = serde_json::from_slice(&recorded).expect("event JSON");
    assert_eq!(recorded_event, first);
    let stamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open recorded event")
        .set_modified(stamp)
        .expect("mark original write");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();

    drop(store);
    let reopened = crate::store(root.path());
    assert_eq!(
        reopened
            .publish_event(first.clone())
            .expect("replay bound event"),
        first
    );
    let mut conflicting = first;
    conflicting.source = "alternate-observation".into();
    assert!(matches!(
        reopened.publish_event(conflicting),
        Err(CoordinationError::DuplicateIdentity(id)) if id == "event-concurrent"
    ));
    assert_eq!(fs::read(&path).expect("original event bytes"), recorded);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_eq!(
        fs::read_dir(directory).expect("events directory").count(),
        1
    );
}

#[test]
fn registration_replaces_caller_environment_claim_with_runtime_observation() {
    let root = repository();
    let store = store(root.path());
    let mut registration = registration(root.path(), "WI-ENVIRONMENT", 1);
    let caller_claim = digest("untrusted-environment-claim");
    registration.environment = Some(EnvironmentObservation {
        schema_version: 1,
        environment_digest: caller_claim.clone(),
        observed_inputs: vec!["caller-asserted".into()],
    });

    let persisted = store
        .register(registration)
        .expect("runtime observes registration");
    let observation = persisted
        .environment
        .expect("Runtime persists its environment observation");
    assert_ne!(observation.environment_digest, caller_claim);
    assert!(
        observation
            .observed_inputs
            .iter()
            .any(|input| input == "process-environment")
    );
}

#[test]
fn environment_drift_event_is_shared_idempotent_and_recoverable_after_generation_advance() {
    let root = repository();
    let store = store(root.path());
    let mut provider = registration(root.path(), "WI-ENV-PROVIDER", 1);
    let head = provider.head.clone();
    provider.declaration.provided_outcomes = vec![ProvidedOutcome {
        outcome_id: "api".into(),
        interface_contract: "api-v1".into(),
        behavior_contract: "stable API behavior".into(),
        published_head: head,
        stage: OutcomeStage::ComposableHead,
        evidence_refs: vec!["target/evidence.json".into()],
    }];
    let registered = store.register(provider.clone()).expect("register provider");
    let baseline = registered
        .environment
        .expect("initial Runtime environment")
        .environment_digest;
    let mut consumer = registration(root.path(), "WI-ENV-CONSUMER", 1);
    consumer.declaration.consumed_outcomes = vec![ConsumedOutcome {
        provider_work_item_id: provider.work_item_id.clone(),
        outcome_id: "api".into(),
        minimum_stage: OutcomeStage::ComposableHead,
        verification_required: false,
    }];
    store
        .register(consumer)
        .expect("register consumer before dependency drift");
    fs::write(
        root.path().join("Cargo.toml"),
        "[package]\nname = \"coordination-fixture\"\nversion = \"0.2.0\"\nedition = \"2024\"\n",
    )
    .expect("change observed dependency input");
    let current_environment = cockpit_repository::RepositoryExecutionContext::capture(root.path())
        .expect("capture current repository context")
        .observe_environment_identity()
        .expect("observe current execution environment");
    assert_ne!(
        current_environment.environment_digest, baseline,
        "dependency input changes must alter the Runtime-observed environment identity"
    );

    let request = EnvironmentDriftRequest {
        schema_version: 1,
        work_item_id: provider.work_item_id.clone(),
        expected_generation: 1,
    };
    let event = store
        .record_environment_drift(&request)
        .expect("record observed drift")
        .expect("changed environment emits event");
    let binding = event
        .environment_change
        .as_ref()
        .expect("typed environment binding");
    assert_eq!(binding.previous_environment_digest, baseline);
    assert_ne!(binding.current_environment_digest, baseline);
    assert_eq!(binding.affected_outcome_ids, ["api"]);
    let reservation_result = reserve_resources(
        &store,
        reservation(
            root.path(),
            "WI-ENV-CONSUMER",
            "r-environment-drift",
            &["src/consumer"],
        ),
    );
    assert!(
        matches!(
            reservation_result,
            Err(CoordinationError::RecoveryRequired(_))
        ),
        "an affected consumer cannot reserve resources before resolving drift: {reservation_result:?}"
    );
    assert!(
        store
            .inspect()
            .expect("inspect reservations")
            .reservations
            .is_empty(),
        "blocked reservation must not persist a lease"
    );
    assert_eq!(
        store
            .record_environment_drift(&request)
            .expect("idempotent refresh")
            .expect("existing drift receipt is returned"),
        event
    );
    assert_eq!(store.inspect().unwrap().events.len(), 1);

    let mut provider_generation_two = provider;
    provider_generation_two.generation = 2;
    provider_generation_two.environment = None;
    store
        .register(provider_generation_two)
        .expect("register current provider generation");
    let recovery = store
        .recover_event(&event.event_id, "WI-ENV-CONSUMER", 1)
        .expect("resolve historical drift after current re-observation");
    assert_eq!(recovery.provider_generation, 1);
    assert_eq!(recovery.current_provider_generation, Some(2));
    assert_eq!(store.inspect().unwrap().events.len(), 1);
    assert_eq!(store.inspect().unwrap().recoveries.len(), 1);
}

#[test]
fn environment_drift_check_and_record_select_the_same_latest_history_event() {
    let root = repository();
    let store = store(root.path());
    let manifest = root.path().join("Cargo.toml");
    let manifest_for = |version: &str| {
        format!(
            "[package]\nname = \"coordination-fixture\"\nversion = \"{version}\"\nedition = \"2024\"\n"
        )
    };
    let provider = registration(root.path(), "WI-ENV-HISTORY", 1);
    fs::write(&manifest, manifest_for("0.1.0")).expect("write baseline manifest");
    store.register(provider.clone()).expect("register provider");
    let request = EnvironmentDriftRequest {
        schema_version: 1,
        work_item_id: provider.work_item_id,
        expected_generation: 1,
    };
    let drift_pending = || {
        store
            .environment_drift_pending(&request)
            .expect("observe environment drift")
    };
    assert!(!drift_pending(), "registered baseline has no drift");

    let mut previous_event = None;
    for sequence in 1..=10 {
        fs::write(&manifest, manifest_for(&format!("0.2.{sequence}")))
            .expect("change observed dependency input");
        assert!(drift_pending(), "change {sequence} is not recorded yet");
        let event = store
            .record_environment_drift(&request)
            .expect("record drift")
            .expect("changed environment emits event");
        let binding = event.environment_change.as_ref().expect("drift binding");
        assert_eq!(binding.sequence, sequence);
        assert_eq!(binding.previous_event_id, previous_event);
        assert!(
            !drift_pending(),
            "check must select recorded event {sequence}"
        );
        previous_event = Some(event.event_id);
    }

    fs::write(&manifest, manifest_for("0.1.0")).expect("restore baseline manifest");
    assert!(
        drift_pending(),
        "returning to the baseline differs from the latest recorded event"
    );
    let restored = store
        .record_environment_drift(&request)
        .expect("record restored environment")
        .expect("restored environment emits event");
    let binding = restored.environment_change.as_ref().expect("drift binding");
    assert_eq!(binding.sequence, 11);
    assert_eq!(binding.previous_event_id, previous_event);
    assert!(!drift_pending(), "check must select the restored event");
}

#[test]
fn environment_identity_includes_rust_toolchain_and_cargo_configuration() {
    let root = repository();
    let baseline = cockpit_repository::RepositoryExecutionContext::capture(root.path())
        .expect("capture repository context")
        .observe_environment_identity()
        .expect("observe baseline environment");
    assert!(
        baseline
            .observed_inputs
            .iter()
            .any(|input| input == "rustc-toolchain")
    );

    fs::create_dir_all(root.path().join(".cargo")).expect("create Cargo config directory");
    fs::write(
        root.path().join(".cargo/config.toml"),
        "[build]\nrustflags = [\"-C\", \"debuginfo=0\"]\n",
    )
    .expect("write Cargo config");
    let cargo_config_changed = cockpit_repository::RepositoryExecutionContext::capture(root.path())
        .expect("capture Cargo config change")
        .observe_environment_identity()
        .expect("observe Cargo config change");
    assert_ne!(
        cargo_config_changed.environment_digest, baseline.environment_digest,
        "Cargo build configuration must affect the environment identity"
    );

    fs::write(
        root.path().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"stable\"\n",
    )
    .expect("write Rust toolchain selector");
    let toolchain_changed = cockpit_repository::RepositoryExecutionContext::capture(root.path())
        .expect("capture toolchain selector change")
        .observe_environment_identity()
        .expect("observe toolchain selector change");
    assert_ne!(
        toolchain_changed.environment_digest, cargo_config_changed.environment_digest,
        "Rust toolchain selection must affect the environment identity"
    );
}

#[test]
fn generation_advance_preserves_unrecorded_environment_drift_before_replacing_registration() {
    let root = repository();
    let store = store(root.path());
    let mut provider = registration(root.path(), "WI-ENV-GENERATION", 1);
    provider.declaration.provided_outcomes = vec![ProvidedOutcome {
        outcome_id: "api".into(),
        interface_contract: "api-v1".into(),
        behavior_contract: "stable API behavior".into(),
        published_head: provider.head.clone(),
        stage: OutcomeStage::ComposableHead,
        evidence_refs: vec!["target/evidence.json".into()],
    }];
    let registered = store
        .register(provider.clone())
        .expect("register generation 1");
    let baseline = registered
        .environment
        .expect("Runtime-observed baseline")
        .environment_digest;

    fs::write(
        root.path().join("Cargo.toml"),
        "[package]\nname = \"coordination-fixture\"\nversion = \"0.3.0\"\nedition = \"2024\"\n",
    )
    .expect("change observed environment before generation advance");
    let mut next_generation = provider;
    next_generation.generation = 2;
    next_generation.environment = None;
    store
        .register(next_generation)
        .expect("register generation 2");

    let projection = store.inspect().expect("inspect shared coordination state");
    let event = projection
        .events
        .iter()
        .find(|event| event.work_item_id == "WI-ENV-GENERATION")
        .expect("environment drift must be durable before the new baseline replaces it");
    let binding = event
        .environment_change
        .as_ref()
        .expect("generation transition retains typed environment provenance");
    assert_eq!(event.generation, 1);
    assert_eq!(binding.provider_generation, 1);
    assert_eq!(binding.previous_environment_digest, baseline);
    assert_ne!(binding.current_environment_digest, baseline);
    assert_eq!(binding.affected_outcome_ids, ["api"]);
    assert_eq!(
        projection
            .registrations
            .iter()
            .find(|registration| registration.work_item_id == "WI-ENV-GENERATION")
            .expect("current registration")
            .generation,
        2
    );
}

#[test]
fn request_transition_rejects_traversal_and_mismatched_record_identity() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-REQUEST", 1))
        .expect("register request target");

    let escaped_path = store.root().join("events/victim.json");
    let escaped_record = coordination_request(
        root.path(),
        "victim-record",
        CoordinationRequestState::Requested,
    );
    fs::write(
        &escaped_path,
        serde_json::to_vec_pretty(&escaped_record).expect("serialize escaped request"),
    )
    .expect("write request-shaped record outside requests directory");
    let escaped_before = fs::read(&escaped_path).expect("read escaped request before transition");
    let traversal_result =
        store.transition_request("../events/victim", CoordinationRequestState::Acknowledged);
    assert!(
        traversal_result.is_err(),
        "request IDs must be validated before they become filesystem paths"
    );
    assert_eq!(
        fs::read(&escaped_path).expect("read escaped request after transition"),
        escaped_before,
        "a rejected traversal must not modify the out-of-directory record"
    );

    let stored = coordination_request(
        root.path(),
        "stored-request",
        CoordinationRequestState::Requested,
    );
    store
        .request_coordination(stored)
        .expect("create valid request");
    let request_path = store.root().join("requests/stored-request.json");
    let mut mismatched: serde_json::Value =
        serde_json::from_slice(&fs::read(&request_path).expect("read request"))
            .expect("parse request");
    mismatched["requestId"] = serde_json::json!("different-record");
    fs::write(
        &request_path,
        serde_json::to_vec_pretty(&mismatched).expect("serialize mismatched request"),
    )
    .expect("write mismatched identity fixture");
    let mismatched_before = fs::read(&request_path).expect("read mismatched request before");
    let mismatched_result =
        store.transition_request("stored-request", CoordinationRequestState::Acknowledged);
    assert!(
        mismatched_result.is_err(),
        "the file identity must match the requested coordination ID"
    );
    assert_eq!(
        fs::read(&request_path).expect("read mismatched request after"),
        mismatched_before,
        "a rejected embedded-ID mismatch must leave its record unchanged"
    );
}

#[test]
fn request_transition_rejects_tampered_target_work_item_path() {
    let root = repository();
    let store = store(root.path());
    let registration = registration(root.path(), "WI-REQUEST", 1);
    store
        .register(registration.clone())
        .expect("register request target");
    store
        .request_coordination(coordination_request(
            root.path(),
            "tampered-target",
            CoordinationRequestState::Requested,
        ))
        .expect("create valid request");

    let escaped_registration_path = store.root().join("events/victim.json");
    fs::write(
        &escaped_registration_path,
        serde_json::to_vec_pretty(&registration).expect("serialize registration fixture"),
    )
    .expect("place valid registration-shaped data outside registrations directory");

    let request_path = store.root().join("requests/tampered-target.json");
    let mut tampered: serde_json::Value =
        serde_json::from_slice(&fs::read(&request_path).expect("read request"))
            .expect("parse request");
    tampered["targetWorkItemId"] = serde_json::json!("../events/victim");
    fs::write(
        &request_path,
        serde_json::to_vec_pretty(&tampered).expect("serialize tampered request"),
    )
    .expect("tamper persisted target identity");
    let request_before = fs::read(&request_path).expect("read request before transition");

    let result =
        store.transition_request("tampered-target", CoordinationRequestState::Acknowledged);
    assert!(
        result.is_err(),
        "stored target identity must not escape registration path or bind to a different Work Item"
    );
    assert_eq!(
        fs::read(&request_path).expect("read request after transition"),
        request_before,
        "a rejected tampered target must leave the request unchanged"
    );

    let alias_registration_path = store.registration_path("WI-ALIAS");
    fs::write(
        &alias_registration_path,
        serde_json::to_vec_pretty(&registration).expect("serialize aliased registration"),
    )
    .expect("write registration whose stored identity differs from its path");
    tampered["targetWorkItemId"] = serde_json::json!("WI-ALIAS");
    fs::write(
        &request_path,
        serde_json::to_vec_pretty(&tampered).expect("serialize aliased request"),
    )
    .expect("tamper persisted target to a valid path with a different registration identity");
    let aliased_request_before = fs::read(&request_path).expect("read aliased request before");

    let aliased_result =
        store.transition_request("tampered-target", CoordinationRequestState::Acknowledged);
    assert!(
        aliased_result.is_err(),
        "loaded registration identity must match the stored request target"
    );
    assert_eq!(
        fs::read(&request_path).expect("read aliased request after"),
        aliased_request_before,
        "a rejected registration identity mismatch must leave the request unchanged"
    );
}

#[test]
fn request_creation_rejects_registration_target_mismatch_before_fact_validation() {
    let root = repository();
    let store = store(root.path());
    let registration = registration(root.path(), "WI-REQUEST", 1);
    store
        .register(registration.clone())
        .expect("register request target");

    let alias_path = store.registration_path("WI-ALIAS");
    let mut tampered_registration =
        serde_json::to_value(&registration).expect("serialize registration fixture");
    tampered_registration["workItemId"] = serde_json::json!("../events/victim");
    fs::write(
        &alias_path,
        serde_json::to_vec_pretty(&tampered_registration)
            .expect("serialize traversal registration fixture"),
    )
    .expect("write registration with traversal identity under safe alias path");

    let mut request = coordination_request(
        root.path(),
        "request-traversal-registration",
        CoordinationRequestState::Requested,
    );
    request.target_work_item_id = "WI-ALIAS".into();
    let error = store
        .request_coordination(request)
        .expect_err("a mismatched embedded registration ID must be rejected first");
    assert!(
        error
            .to_string()
            .contains("coordination request target differs from registration identity"),
        "identity mismatch must be rejected before registration facts use the embedded ID: {error}"
    );
    assert!(
        !store
            .root()
            .join("requests/request-traversal-registration.json")
            .exists(),
        "rejected request creation must not persist a request record"
    );
}

#[test]
fn request_transition_rejects_registration_traversal_before_fact_validation() {
    let root = repository();
    let store = store(root.path());
    let registration = registration(root.path(), "WI-REQUEST", 1);
    store
        .register(registration.clone())
        .expect("register request target");
    store
        .request_coordination(coordination_request(
            root.path(),
            "request-traversal-registration",
            CoordinationRequestState::Requested,
        ))
        .expect("create valid request");

    let alias_path = store.registration_path("WI-ALIAS");
    let mut tampered_registration =
        serde_json::to_value(&registration).expect("serialize registration fixture");
    tampered_registration["workItemId"] = serde_json::json!("../events/victim");
    fs::write(
        &alias_path,
        serde_json::to_vec_pretty(&tampered_registration)
            .expect("serialize traversal registration fixture"),
    )
    .expect("write registration with traversal identity under safe alias path");

    let request_path = store
        .root()
        .join("requests/request-traversal-registration.json");
    let mut request: serde_json::Value =
        serde_json::from_slice(&fs::read(&request_path).expect("read request"))
            .expect("parse request");
    request["targetWorkItemId"] = serde_json::json!("WI-ALIAS");
    fs::write(
        &request_path,
        serde_json::to_vec_pretty(&request).expect("serialize request with safe alias target"),
    )
    .expect("write request with safe alias target");
    let request_before = fs::read(&request_path).expect("read tampered request before transition");

    let error = store
        .transition_request(
            "request-traversal-registration",
            CoordinationRequestState::Acknowledged,
        )
        .expect_err("a traversal registration identity must be rejected first");
    assert!(
        error
            .to_string()
            .contains("coordination request target differs from registration identity"),
        "identity mismatch must be rejected before registration facts use the embedded ID: {error}"
    );
    assert_eq!(
        fs::read(&request_path).expect("read tampered request after transition"),
        request_before,
        "a rejected traversal registration identity must leave request bytes unchanged"
    );
}

#[test]
fn request_creation_accepts_only_the_requested_initial_state() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-REQUEST", 1))
        .expect("register request target");

    for (request_id, state) in [
        ("request-resumed", CoordinationRequestState::Resumed),
        ("request-paused", CoordinationRequestState::SafelyPaused),
    ] {
        let result =
            store.request_coordination(coordination_request(root.path(), request_id, state));
        assert!(
            result.is_err(),
            "request creation must reject pre-acknowledged state {state:?}"
        );
    }
    assert!(
        store
            .inspect()
            .expect("inspect rejected requests")
            .requests
            .is_empty(),
        "rejected initial states must not create durable request records"
    );

    let requested = coordination_request(
        root.path(),
        "request-valid",
        CoordinationRequestState::Requested,
    );
    store
        .request_coordination(requested)
        .expect("Requested remains the valid initial state");
    assert_eq!(
        store
            .transition_request("request-valid", CoordinationRequestState::Acknowledged)
            .expect("valid request follows the transition API")
            .state,
        CoordinationRequestState::Acknowledged
    );
}

#[test]
fn event_publication_rejects_a_caller_supplied_digest_that_differs_from_file_bytes() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register provider");

    let event: CoordinationEvent = serde_json::from_value(serde_json::json!({
        "schemaVersion": 1,
        "eventId": "event-wrong-digest",
        "repositoryId": repository_id(root.path()),
        "workItemId": "WI-A",
        "generation": 1,
        "kind": "impact",
        "source": "test",
        "evidenceRefs": ["target/evidence.json"],
        "evidenceDigests": {"target/evidence.json": digest("wrong")},
        "outcomeIds": []
    }))
    .expect("parse evidence-digest event");

    let error = store
        .publish_event(event)
        .expect_err("caller-supplied digest must not override observed evidence bytes");
    assert!(
        error.to_string().contains("evidence digest"),
        "unexpected publication error: {error}"
    );
}

#[cfg(unix)]
#[test]
fn registration_rejects_evidence_reached_through_parent_symlink() {
    let root = repository();
    let store = store(root.path());
    let registration = registration_with_outcome(root.path(), "WI-PARENT-LINK");
    let outside = tempfile::tempdir().expect("outside evidence directory");
    fs::write(outside.path().join("evidence.json"), "outside evidence\n")
        .expect("write outside evidence");
    replace_target_directory_with_external_symlink(root.path(), outside.path());

    let result = store.register(registration);

    assert!(
        result.is_err(),
        "registration must reject an evidence file reached through a symlinked parent"
    );
}

#[cfg(unix)]
#[test]
fn event_publication_rejects_evidence_reached_through_parent_symlink() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-EVENT-PARENT-LINK", 1))
        .expect("register provider");
    let outside = tempfile::tempdir().expect("outside evidence directory");
    fs::write(outside.path().join("evidence.json"), "outside evidence\n")
        .expect("write outside evidence");
    replace_target_directory_with_external_symlink(root.path(), outside.path());

    let result = store.publish_event(CoordinationEvent {
        schema_version: 1,
        event_id: "outside-parent-event".into(),
        repository_id: repository_id(root.path()),
        work_item_id: "WI-EVENT-PARENT-LINK".into(),
        generation: 1,
        kind: CoordinationEventKind::Impact,
        source: "parent-symlink-test".into(),
        evidence_refs: vec!["target/evidence.json".into()],
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    });

    assert!(
        result.is_err(),
        "event publication must not digest evidence reached through a parent symlink"
    );
    assert!(
        store.inspect().expect("inspect store").events.is_empty(),
        "rejected outside evidence must not persist an event"
    );
}

#[test]
fn generic_event_publication_rejects_outcome_published_without_typed_validation() {
    let root = repository();
    let store = store(root.path());
    let provider = registration_with_outcome(root.path(), "WI-GENERIC-OUTCOME");
    let repository_id = provider.repository_id.clone();
    store.register(provider).expect("register provider");

    let result = store.publish_event(CoordinationEvent {
        schema_version: 1,
        event_id: "generic-outcome-publication".into(),
        repository_id,
        work_item_id: "WI-GENERIC-OUTCOME".into(),
        generation: 1,
        kind: CoordinationEventKind::OutcomePublished,
        source: "untyped-direct-caller".into(),
        evidence_refs: Vec::new(),
        evidence_digests: Default::default(),
        outcome_ids: vec!["api".into()],
        environment_change: None,
    });

    assert!(
        matches!(&result, Err(CoordinationError::RecoveryRequired(message)) if message.contains("publish_outcome")),
        "generic publication must require the typed, evidence-validating entry point: {result:?}"
    );
    assert!(
        store.inspect().expect("inspect store").events.is_empty(),
        "rejected generic OutcomePublished events must not be persisted"
    );
}

#[cfg(unix)]
#[test]
fn inspection_reports_registration_evidence_reached_through_parent_symlink() {
    let root = repository();
    let store = store(root.path());
    let registration = registration_with_outcome(root.path(), "WI-INSPECT-PARENT-LINK");
    fs::write(
        store.registration_path(&registration.work_item_id),
        serde_json::to_vec_pretty(&registration).expect("serialize registration"),
    )
    .expect("write registered record");
    let outside = tempfile::tempdir().expect("outside evidence directory");
    fs::write(outside.path().join("evidence.json"), "outside evidence\n")
        .expect("write outside evidence");
    replace_target_directory_with_external_symlink(root.path(), outside.path());

    let inspection = store
        .inspect()
        .expect("inspection preserves unknown record");

    assert!(
        inspection
            .unknowns
            .iter()
            .any(|unknown| unknown.contains("evidence")),
        "inspection must surface a registration whose evidence parent is a symlink: {inspection:?}"
    );
    assert!(inspection.registrations.is_empty());
}

#[test]
fn coordination_event_round_trips_outcome_specific_invalidation() {
    let value = serde_json::json!({
        "schemaVersion": 1,
        "eventId": "impact-api",
        "repositoryId": digest("repository"),
        "workItemId": "WI-PROVIDER",
        "generation": 1,
        "kind": "impact",
        "source": "api-contract-changed",
        "evidenceRefs": [],
        "outcomeIds": ["api"]
    });
    let parsed = serde_json::from_value::<CoordinationEvent>(value.clone());
    assert!(
        parsed.is_ok(),
        "the event protocol must represent which provided outcome changed: {parsed:?}"
    );
    assert_eq!(
        serde_json::to_value(parsed.unwrap()).expect("serialize event")["outcomeIds"],
        value["outcomeIds"]
    );
}

#[test]
fn registration_identity_change_appends_an_impact_event() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-AUTO", 1))
        .expect("register first generation");

    fs::write(root.path().join("changed.txt"), "changed\n").expect("write change");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "changed identity"]);

    store
        .register(registration(root.path(), "WI-AUTO", 2))
        .expect("register changed generation");
    let inspection = store.inspect().expect("inspect automatic impact");
    let event = inspection
        .events
        .iter()
        .find(|event| event.event_id == "auto-impact-WI-AUTO-2")
        .expect("automatic impact event");
    assert_eq!(event.kind, CoordinationEventKind::Impact);
    assert_eq!(event.generation, 2);
    assert_eq!(event.source, "registration-identity-changed");
}

#[test]
fn interrupted_identity_change_keeps_old_registration_and_retry_appends_impact_once() {
    let root = repository();
    let store = store(root.path());
    let original = store
        .register(registration(root.path(), "WI-RECOVER-IMPACT", 1))
        .expect("register original identity");

    fs::write(root.path().join("changed.txt"), "changed\n").expect("write change");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "changed identity"]);
    let updated = registration(root.path(), "WI-RECOVER-IMPACT", 2);
    let event_path = store
        .root()
        .join("events/auto-impact-WI-RECOVER-IMPACT-2.json");
    fs::create_dir_all(&event_path).expect("inject event write interruption");

    assert!(
        store.register(updated.clone()).is_err(),
        "a failed impact write must not report registration success"
    );
    let persisted: WorktreeRegistration = serde_json::from_slice(
        &fs::read(store.registration_path("WI-RECOVER-IMPACT")).expect("registration record"),
    )
    .expect("registration JSON");
    assert_eq!(
        persisted, original,
        "new repository facts must not become authoritative before the impact event"
    );

    fs::remove_dir(&event_path).expect("remove injected failure");
    drop(store);
    let store = crate::store(root.path());
    let registered = store
        .register(updated.clone())
        .expect("retry identical registration after interruption");
    let inspection = store.inspect().expect("inspect reconciled store");
    assert_eq!(
        inspection
            .events
            .iter()
            .filter(|event| event.event_id == "auto-impact-WI-RECOVER-IMPACT-2")
            .count(),
        1
    );
    assert_eq!(
        inspection
            .registrations
            .iter()
            .find(|registration| registration.work_item_id == "WI-RECOVER-IMPACT")
            .expect("current registration"),
        &registered
    );
}

#[test]
fn retry_completes_registration_after_event_was_durable_before_interruption() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-CRASH-WINDOW", 1))
        .expect("register original identity");
    fs::write(root.path().join("changed.txt"), "changed\n").expect("write change");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "changed identity"]);
    let updated = registration(root.path(), "WI-CRASH-WINDOW", 2);

    let event = CoordinationEvent {
        schema_version: 1,
        event_id: "auto-impact-WI-CRASH-WINDOW-2".into(),
        repository_id: updated.repository_id.clone(),
        work_item_id: updated.work_item_id.clone(),
        generation: updated.generation,
        kind: CoordinationEventKind::Impact,
        source: "registration-identity-changed".into(),
        evidence_refs: Vec::new(),
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    let event_path = store
        .root()
        .join("events/auto-impact-WI-CRASH-WINDOW-2.json");
    let durable = serde_json::to_vec_pretty(&event).expect("serialize impact event");
    fs::write(&event_path, &durable).expect("persist impact before simulated interruption");
    let still_old: WorktreeRegistration = serde_json::from_slice(
        &fs::read(store.registration_path("WI-CRASH-WINDOW")).expect("old registration"),
    )
    .expect("old registration JSON");
    assert_eq!(still_old.generation, 1);

    drop(store);
    let store = crate::store(root.path());
    let registered = store
        .register(updated.clone())
        .expect("retry after impact persisted");
    assert_eq!(
        fs::read(&event_path).expect("original durable impact"),
        durable
    );
    let inspection = store.inspect().expect("inspect resumed registration");
    assert_eq!(
        inspection
            .events
            .iter()
            .filter(|event| event.event_id == "auto-impact-WI-CRASH-WINDOW-2")
            .count(),
        1
    );
    assert_eq!(
        inspection
            .registrations
            .iter()
            .find(|registration| registration.work_item_id == "WI-CRASH-WINDOW")
            .unwrap()
            .generation,
        2
    );
    assert_eq!(
        inspection
            .registrations
            .iter()
            .find(|registration| registration.work_item_id == "WI-CRASH-WINDOW")
            .unwrap(),
        &registered
    );
}

#[test]
fn reservation_exact_replay_keeps_bytes_and_different_claims_cannot_overwrite() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register A");

    let original = reservation(root.path(), "WI-A", "r-a", &["src/a"]);
    assert_eq!(
        reserve_resources(&store, original.clone()).expect("reserve A"),
        original,
    );
    let path = store.root().join("reservations/r-a.json");
    let recorded = fs::read(&path).expect("read reservation");
    assert_eq!(
        reserve_resources(&store, original.clone()).expect("replay A"),
        original,
    );
    let other = reservation(root.path(), "WI-A", "r-a", &["src/b"]);
    assert!(matches!(
        reserve_resources(&store, other),
        Err(CoordinationError::DuplicateIdentity(id)) if id == "r-a"
    ));
    assert_eq!(fs::read(&path).expect("original reservation"), recorded);
    release_resources(&store, "r-a", "WI-A", 1).expect("release A");
    assert!(
        store
            .inspect()
            .expect("inspect after release")
            .reservations
            .is_empty()
    );
}

#[test]
fn conflicting_resources_are_atomic_and_partial_reservation_rolls_back() {
    let root = repository();
    let store = Arc::new(store(root.path()));
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register A");
    store
        .register(registration(root.path(), "WI-B", 1))
        .expect("register B");
    let first = {
        let store = Arc::clone(&store);
        let root = root.path().to_path_buf();
        thread::spawn(move || {
            reserve_resources(
                &store,
                reservation(&root, "WI-A", "r-a", &["src/a", "src/b"]),
            )
        })
    };
    let second = {
        let store = Arc::clone(&store);
        let root = root.path().to_path_buf();
        thread::spawn(move || {
            reserve_resources(
                &store,
                reservation(&root, "WI-B", "r-b", &["src/b", "src/c"]),
            )
        })
    };
    let results = [first.join().unwrap(), second.join().unwrap()];
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let inspection = store.inspect().expect("inspect");
    assert_eq!(inspection.reservations.len(), 1);
    assert!(inspection.unknowns.is_empty());
}

#[test]
fn shared_reservations_coexist_but_serial_shared_requests_do_not() {
    let root = repository();
    let store = store(root.path());
    for id in ["WI-A", "WI-B", "WI-C"] {
        store.register(registration(root.path(), id, 1)).unwrap();
    }
    let shared = |id: &str, claim: &str, serial: bool| {
        let mut request = reservation(root.path(), id, claim, &["src/shared"]);
        request.resources[0].mode = ResourceClaimMode::Shared;
        request.resources[0].serial = serial;
        request
    };
    reserve_resources(&store, shared("WI-A", "r-a", false)).unwrap();
    reserve_resources(&store, shared("WI-B", "r-b", false)).unwrap();
    assert!(matches!(
        reserve_resources(&store, shared("WI-C", "r-c", true)),
        Err(CoordinationError::ResourceConflict(resource)) if resource == "src/shared"
    ));
    let active = store.inspect().unwrap();
    assert_eq!(active.reservations.len(), 2);
    assert!(
        active
            .reservations
            .iter()
            .all(|item| item.reservation_id != "r-c")
    );
}

#[test]
fn stale_generation_and_corrupt_or_moved_records_require_recovery() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register first");
    store
        .register(registration(root.path(), "WI-A", 2))
        .expect("register new generation");
    let late = CoordinationEvent {
        schema_version: 1,
        event_id: "late".into(),
        repository_id: repository_id(root.path()),
        work_item_id: "WI-A".into(),
        generation: 1,
        kind: CoordinationEventKind::Impact,
        source: "late-process".into(),
        evidence_refs: Vec::new(),
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    assert!(matches!(
        store.publish_event(late),
        Err(CoordinationError::StaleGeneration { .. })
    ));

    let registration_path = store.registration_path("WI-A");
    fs::write(&registration_path, b"{partial").expect("corrupt record");
    let inspection = store.inspect().expect("inspect corrupt");
    assert!(!inspection.unknowns.is_empty());
    assert!(!store.recover().expect("recover").unknowns.is_empty());
}

#[test]
fn recovery_consumes_only_matching_event_and_is_idempotent() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-PROVIDER", 1))
        .expect("register provider");
    store
        .register(registration(root.path(), "WI-CONSUMER", 1))
        .expect("register consumer");
    let event = CoordinationEvent {
        schema_version: 1,
        event_id: "recoverable-impact".into(),
        repository_id: repository_id(root.path()),
        work_item_id: "WI-PROVIDER".into(),
        generation: 1,
        kind: CoordinationEventKind::Impact,
        source: "recovery-test".into(),
        evidence_refs: vec!["evidence/impact.json".into()],
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    store.publish_event(event.clone()).expect("publish event");

    let consumed = store
        .recover_event("recoverable-impact", "WI-CONSUMER", 1)
        .expect("consume event");
    assert_eq!(consumed.event_id, event.event_id);
    assert_eq!(consumed.consumer_work_item_id, "WI-CONSUMER");
    assert_eq!(
        store
            .recover_event("recoverable-impact", "WI-CONSUMER", 1)
            .expect("duplicate consumption"),
        consumed
    );

    store
        .register(registration(root.path(), "WI-CONSUMER", 2))
        .expect("new consumer generation");
    let stale = store.recover_event("recoverable-impact", "WI-CONSUMER", 1);
    assert!(matches!(
        stale,
        Err(CoordinationError::StaleGeneration { .. })
    ));
    store
        .register(registration(root.path(), "WI-PROVIDER", 2))
        .expect("new provider generation");
    let current = store
        .recover_event("recoverable-impact", "WI-CONSUMER", 2)
        .expect("cross-generation recovery");
    assert_eq!(current.provider_generation, 1);
    assert_eq!(current.current_provider_generation, Some(2));
    assert_eq!(store.inspect().expect("inspect").unknowns.len(), 0);
}

#[test]
fn corrupt_reservation_is_not_treated_as_free() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register");
    reserve_resources(&store, reservation(root.path(), "WI-A", "r-a", &["src/a"]))
        .expect("reserve");
    fs::write(
        store.root().join("reservations/r-a.json"),
        b"partial-record",
    )
    .expect("corrupt reservation");
    store
        .register(registration(root.path(), "WI-B", 1))
        .expect("register B");
    let result = reserve_resources(&store, reservation(root.path(), "WI-B", "r-b", &["src/a"]));
    assert!(matches!(
        result,
        Err(CoordinationError::InvalidRecord { .. })
    ));
}

#[test]
fn resource_release_rejects_an_invalid_identity_without_removing_the_reservation() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register");
    let reservation =
        reserve_resources(&store, reservation(root.path(), "WI-A", "r-a", &["src/a"]))
            .expect("reserve resource");
    assert!(release_resources(&store, "", "WI-A", 1).is_err());
    assert!(release_resources(&store, "r-a", "WI-A", 0).is_err());
    assert_eq!(
        store.inspect().expect("inspect").reservations,
        [reservation]
    );
    release_resources(&store, "r-a", "WI-A", 1).expect("current exact release");
    assert!(store.inspect().expect("inspect").reservations.is_empty());
}

#[test]
fn stale_generation_cannot_release_an_existing_resource_reservation() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register first generation");
    reserve_resources(&store, reservation(root.path(), "WI-A", "r-a", &["src/a"]))
        .expect("reserve resource");

    fs::write(root.path().join("generation-two.txt"), "changed\n").expect("write change");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "generation two"]);
    store
        .register(registration(root.path(), "WI-A", 2))
        .expect("register second generation");

    let result = release_resources(&store, "r-a", "WI-A", 1);
    assert!(matches!(
        result,
        Err(CoordinationError::StaleGeneration { .. })
    ));
    assert_eq!(store.inspect().expect("inspect").reservations.len(), 1);
    let recovery = store.recover().expect("inspect recovery");
    assert!(
        recovery.unknowns.iter().any(|entry| {
            entry.contains("resource_stop_evidence_required")
                && entry.contains("r-a")
                && entry.contains("WI-A")
                && entry.contains("src/a")
        }),
        "{recovery:?}"
    );

    store
        .register(registration(root.path(), "WI-B", 1))
        .expect("register unrelated Work Item");
    assert!(matches!(
        reserve_resources(&store, reservation(root.path(), "WI-B", "r-b-overlap", &["src/a"])),
        Err(CoordinationError::ResourceConflict(resource)) if resource == "src/a"
    ));
    let unrelated = reserve_resources(
        &store,
        reservation(root.path(), "WI-B", "r-b-disjoint", &["src/b"]),
    )
    .expect("unrelated resource proceeds");
    assert_eq!(unrelated.reservation_id, "r-b-disjoint");
    release_resources(&store, &unrelated.reservation_id, "WI-B", 1)
        .expect("unrelated resource closes normally");
    assert_eq!(store.inspect().expect("inspect").reservations.len(), 1);
}

#[test]
fn registration_with_a_different_runtime_identity_is_rejected_before_write() {
    let root = repository();
    let store = store(root.path());
    let mut registration = registration(root.path(), "WI-A", 1);
    registration.runtime.runtime_version = "0.2.114".into();
    let result = store.register(registration);
    assert!(matches!(
        result,
        Err(CoordinationError::Runtime(
            cockpit_protocol::RuntimeCapabilityError::IdentityMismatch
        ))
    ));
    assert!(!store.registration_path("WI-A").exists());
}

type RegistrationMutation<'a> = (&'a str, Box<dyn Fn(&mut WorktreeRegistration) + 'a>);

#[test]
fn registration_identity_is_rejected_before_persistence_when_observed_facts_differ() {
    let root = repository();
    let store = store(root.path());
    let valid = registration(root.path(), "WI-IDENTITY", 1);
    let cases: Vec<RegistrationMutation<'_>> = vec![
        (
            "repository",
            Box::new(|value: &mut WorktreeRegistration| {
                value.repository_id = digest("forged-repository");
            }),
        ),
        (
            "contract",
            Box::new(|value: &mut WorktreeRegistration| {
                value.contract_digest = digest("forged-contract");
            }),
        ),
        (
            "branch",
            Box::new(|value: &mut WorktreeRegistration| {
                value.branch = "codex/forged-branch".into();
            }),
        ),
        (
            "head",
            Box::new(|value: &mut WorktreeRegistration| {
                value.head = "1111111111111111111111111111111111111111".into();
            }),
        ),
        (
            "worktree",
            Box::new(|value: &mut WorktreeRegistration| {
                value.worktree_path = root
                    .path()
                    .parent()
                    .expect("temporary parent")
                    .to_string_lossy()
                    .into_owned();
            }),
        ),
    ];
    for (label, mutate) in cases {
        let mut forged = valid.clone();
        mutate(&mut forged);
        assert!(
            store.register(forged).is_err(),
            "{label} mismatch must fail closed"
        );
        assert!(!store.registration_path("WI-IDENTITY").exists());
    }
}

#[test]
fn registration_rejects_a_contract_with_a_different_declared_identity() {
    for (field, replacement) in [
        ("workItemId", serde_json::json!("WI-OTHER")),
        (
            "repositoryId",
            serde_json::json!("sha256:foreign-repository"),
        ),
    ] {
        let root = repository();
        let store = store(root.path());
        let work_item_id = "WI-IDENTITY";
        let _contract_digest = contract_digest(root.path(), work_item_id);
        let contract_path = root
            .path()
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        let mut contract: serde_json::Value =
            serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
                .expect("Contract JSON");
        contract[field] = replacement;
        fs::write(
            &contract_path,
            serde_json::to_vec_pretty(&contract).expect("serialize Contract"),
        )
        .expect("write misbound Contract");

        let mut registration = registration(root.path(), work_item_id, 1);
        registration.contract_digest =
            cockpit_protocol::digest_json(&contract).expect("misbound Contract digest");
        let result = store.register(registration);

        assert!(
            matches!(result, Err(CoordinationError::RecoveryRequired(_))),
            "Contract {field} mismatch must fail closed"
        );
        assert!(
            !store.registration_path(work_item_id).exists(),
            "Contract {field} mismatch must not persist a registration"
        );
    }
}

#[cfg(unix)]
#[test]
fn registration_rejects_a_contract_reached_through_a_symlinked_ancestor() {
    use std::os::unix::fs::symlink;

    let root = repository();
    let store = store(root.path());
    let work_item_id = "WI-CONTRACT-PARENT-SYMLINK";
    let registration = registration(root.path(), work_item_id, 1);
    let work_items = root.path().join(".ai/work-items");
    let active = work_items.join("active");
    let contract_name = format!("{work_item_id}.contract.json");
    let contract_bytes = fs::read(active.join(&contract_name)).expect("Contract bytes");

    let outside = tempfile::tempdir().expect("external directory");
    let external_active = outside.path().join("active");
    fs::create_dir_all(&external_active).expect("external active directory");
    fs::write(external_active.join(contract_name), contract_bytes)
        .expect("external matching Contract");

    let original_active = work_items.join("active-original");
    fs::rename(&active, &original_active).expect("preserve active Contracts");
    symlink(&external_active, &active).expect("symlink active ancestor outside repository");

    let error = store
        .register(registration)
        .expect_err("Contract ancestor symlink must be rejected");
    assert!(
        matches!(error, CoordinationError::RecoveryRequired(_)),
        "unexpected error: {error}"
    );
    assert!(
        !store.registration_path(work_item_id).exists(),
        "rejected registration must not be persisted"
    );
    assert!(
        fs::read_dir(store.root().join("events"))
            .expect("events directory")
            .next()
            .is_none(),
        "rejected registration must not append an impact event"
    );
}

#[test]
fn read_only_inspection_does_not_create_coordination_storage() {
    let root = repository();
    let git = GitRepository::discover(root.path()).expect("discover");
    let store = CoordinationStore::open_read_only(&git, binding()).expect("read-only store");
    let projection = store.inspect().expect("inspect absent store");
    assert!(projection.registrations.is_empty());
    assert!(projection.events.is_empty());
    assert!(!store.root().exists());
}

#[test]
fn released_reservation_id_cannot_be_reused_by_a_later_occupation() {
    let root = repository();
    let store = store(root.path());
    store
        .register(registration(root.path(), "WI-A", 1))
        .expect("register A");
    let old = reservation(root.path(), "WI-A", "r-old", &["src/a"]);
    reserve_resources(&store, old.clone()).expect("reserve old occupation");
    let path = store.root().join("reservations/r-old.json");
    let live_bytes = fs::read(&path).expect("live reservation");
    assert!(release_resources(&store, "r-old", "WI-OTHER", 1).is_err());
    assert_eq!(
        fs::read(&path).expect("denied release leaves the record"),
        live_bytes
    );
    release_resources(&store, "r-old", "WI-A", 1).expect("release old occupation");

    drop(store);
    let reopened = self::store(root.path());
    assert!(
        matches!(
            reserve_resources(&reopened, old),
            Err(CoordinationError::DuplicateIdentity(id)) if id == "r-old"
        ),
        "a released ID must stay used after restart"
    );
    let terminal_bytes = fs::read(&path).expect("retain terminal receipt");
    let later = reservation(root.path(), "WI-A", "r-next", &["src/a"]);
    reserve_resources(&reopened, later.clone()).expect("same resource under a fresh ID");
    release_resources(&reopened, "r-old", "WI-A", 1).expect("repeat exact old release");
    let inspection = reopened.inspect().expect("inspect");
    assert_eq!(inspection.reservations, [later]);
    assert!(inspection.unknowns.is_empty(), "{inspection:?}");
    assert_eq!(
        fs::read(&path).expect("stable terminal receipt"),
        terminal_bytes
    );
}

#[test]
fn reported_impact_requires_full_current_path_digest_map() {
    let root = repository();
    let path_a = "target/evidence.json";
    let path_b = "target/impact.json";
    fs::write(root.path().join(path_b), b"{\"impact\":true}\n").unwrap();
    run(root.path(), &["add", "--", path_b]);
    run(root.path(), &["commit", "-qm", "distinct impact evidence"]);
    let store = store(root.path());
    let wi = "WI-IMPACT-MAP";
    store.register(registration(root.path(), wi, 1)).unwrap();
    let expected = std::collections::BTreeMap::from([
        (path_a.to_owned(), Digest::sha256_bytes(b"{}\n")),
        (
            path_b.to_owned(),
            Digest::sha256_bytes(b"{\"impact\":true}\n"),
        ),
    ]);
    let event = CoordinationEvent {
        schema_version: 1,
        event_id: "impact-map-discovered".into(),
        repository_id: repository_id(root.path()),
        work_item_id: wi.into(),
        generation: 1,
        kind: CoordinationEvent::REPORTED_IMPACT_KIND,
        source: "synthetic exact impact map".into(),
        evidence_refs: vec![path_a.into(), path_b.into()],
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    let observed = store.publish_event(event.clone()).unwrap();
    assert_eq!(observed.evidence_digests, expected);
    let mut exact = event.clone();
    exact.event_id = "impact-map-exact".into();
    exact.evidence_digests = expected.clone();
    assert_eq!(store.publish_event(exact.clone()).unwrap(), exact);
    let mut wrong = expected.clone();
    wrong.insert(path_a.into(), digest("substituted bytes"));
    let mut missing = expected.clone();
    missing.remove(path_a);
    let mut extra = expected.clone();
    extra.insert("evidence/impact.json".into(), expected[path_a].clone());
    let swapped = std::collections::BTreeMap::from([
        (path_a.to_owned(), expected[path_b].clone()),
        (path_b.to_owned(), expected[path_a].clone()),
    ]);
    for (id, digests) in [
        ("wrong", wrong),
        ("missing", missing),
        ("extra", extra),
        ("swapped", swapped),
    ] {
        let mut candidate = event.clone();
        candidate.event_id = format!("impact-map-{id}");
        candidate.evidence_digests = digests;
        assert!(store.publish_event(candidate.clone()).is_err(), "{id}");
        assert!(
            !store
                .root()
                .join("events")
                .join(format!("{}.json", candidate.event_id))
                .exists()
        );
    }
    store.register(registration(root.path(), wi, 2)).unwrap();
    let mut stale = event;
    stale.event_id = "impact-map-stale".into();
    stale.evidence_digests = expected;
    assert!(matches!(
        store.publish_event(stale),
        Err(CoordinationError::StaleGeneration { .. })
    ));
    assert!(!store.root().join("events/impact-map-stale.json").exists());
}

#[test]
fn reported_impact_rejects_registration_substituted_from_another_work_item() {
    let root = repository();
    let store = store(root.path());
    let requested = "WI-IMPACT-A";
    let other = "WI-IMPACT-B";
    for id in [requested, other] {
        store.register(registration(root.path(), id, 1)).unwrap();
    }
    let substituted = fs::read(store.registration_path(other)).unwrap();
    fs::write(store.registration_path(requested), &substituted).unwrap();
    let event = CoordinationEvent {
        schema_version: 1,
        event_id: "mismatched-impact-registration".into(),
        repository_id: repository_id(root.path()),
        work_item_id: requested.into(),
        generation: 1,
        kind: CoordinationEvent::REPORTED_IMPACT_KIND,
        source: "synthetic mismatch".into(),
        evidence_refs: vec!["target/evidence.json".into()],
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    assert!(
        store.publish_event(event).is_err(),
        "substituted registration accepted"
    );
    assert!(
        !store
            .root()
            .join("events/mismatched-impact-registration.json")
            .exists()
    );
    assert_eq!(
        fs::read(store.registration_path(requested)).unwrap(),
        substituted
    );
}

#[test]
fn substituted_registration_is_rejected_across_sibling_coordination_routes() {
    let mut accepted_routes = Vec::new();
    for route in [
        "replace",
        "environment",
        "reserve-replay",
        "release",
        "inspect-event",
        "inspect-provider-recovery",
        "inspect-consumer-recovery",
    ] {
        let root = repository();
        let store = store(root.path());
        let requested = "WI-SIBLING-A";
        let other = "WI-SIBLING-B";
        let consumer = "WI-SIBLING-C";
        for id in [requested, other, consumer] {
            store.register(registration(root.path(), id, 1)).unwrap();
        }
        let requested_reservation =
            reservation(root.path(), requested, "sibling-reservation", &["src/a"]);
        if matches!(route, "reserve-replay" | "release") {
            reserve_resources(&store, requested_reservation.clone()).unwrap();
        }
        let event_id = "sibling-impact";
        let mut recovery_id = None;
        if matches!(
            route,
            "inspect-event" | "inspect-provider-recovery" | "inspect-consumer-recovery"
        ) {
            store
                .publish_event(CoordinationEvent {
                    schema_version: 1,
                    event_id: event_id.into(),
                    repository_id: repository_id(root.path()),
                    work_item_id: requested.into(),
                    generation: 1,
                    kind: CoordinationEvent::REPORTED_IMPACT_KIND,
                    source: "synthetic fixture".into(),
                    evidence_refs: vec!["target/evidence.json".into()],
                    evidence_digests: Default::default(),
                    outcome_ids: Vec::new(),
                    environment_change: None,
                })
                .unwrap();
            if route != "inspect-event" {
                recovery_id = Some(
                    cockpit_repository::recover_impact(&store, event_id, consumer, 1)
                        .unwrap()
                        .consumption_id,
                );
            }
        }
        let victim = if route == "inspect-consumer-recovery" {
            consumer
        } else {
            requested
        };
        let other_record = fs::read(store.registration_path(other)).unwrap();
        fs::write(store.registration_path(victim), &other_record).unwrap();
        let mut preserved_paths = vec![
            store.root().join("reservations/sibling-reservation.json"),
            store.root().join("events/sibling-impact.json"),
        ];
        if let Some(id) = &recovery_id {
            preserved_paths.push(store.root().join("recoveries").join(format!("{id}.json")));
        }
        let preserved = preserved_paths
            .into_iter()
            .filter_map(|path| {
                path.exists().then(|| {
                    let bytes = fs::read(&path).unwrap();
                    (path, bytes)
                })
            })
            .collect::<Vec<_>>();
        let event_count = fs::read_dir(store.root().join("events")).unwrap().count();
        let accepted = match route {
            "replace" => store
                .register(registration(root.path(), requested, 2))
                .is_ok(),
            "environment" => store
                .record_environment_drift(&EnvironmentDriftRequest {
                    schema_version: 1,
                    work_item_id: requested.into(),
                    expected_generation: 1,
                })
                .is_ok(),
            "reserve-replay" => reserve_resources(&store, requested_reservation).is_ok(),
            "release" => release_resources(&store, "sibling-reservation", requested, 1).is_ok(),
            "inspect-event" => store
                .inspect()
                .unwrap()
                .events
                .iter()
                .any(|event| event.event_id == event_id),
            "inspect-provider-recovery" | "inspect-consumer-recovery" => store
                .inspect()
                .unwrap()
                .recoveries
                .iter()
                .any(|recovery| Some(&recovery.consumption_id) == recovery_id.as_ref()),
            _ => unreachable!(),
        };
        if accepted {
            accepted_routes.push(route);
        } else {
            assert_eq!(
                fs::read(store.registration_path(victim)).unwrap(),
                other_record,
                "{route}: replaced substituted evidence"
            );
            for (path, bytes) in preserved {
                assert_eq!(
                    fs::read(path).unwrap(),
                    bytes,
                    "{route}: changed existing record"
                );
            }
            assert_eq!(
                fs::read_dir(store.root().join("events")).unwrap().count(),
                event_count,
                "{route}: appended event"
            );
            assert!(
                !store
                    .root()
                    .join("registration-history")
                    .join(requested)
                    .join("2.json")
                    .exists(),
                "{route}: appended registration history"
            );
            if route.starts_with("inspect") {
                assert!(
                    !store.inspect().unwrap().unknowns.is_empty(),
                    "{route}: failed to report unknown identity"
                );
            }
        }
    }
    assert!(
        accepted_routes.is_empty(),
        "substituted stored registration accepted at {accepted_routes:?}"
    );
}

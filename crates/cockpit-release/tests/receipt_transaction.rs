use cockpit_release::{
    acceptance::{
        ArtifactIdentity, IsolationRootPolicy, ReleaseIdentity, ReleasePhase, RuntimeIdentity,
        SourceIdentity,
    },
    recovery::{FailureKind, PhaseFailure, RetryStrategy},
    resume::{PhaseReceiptStore, ReceiptError},
};
use std::collections::BTreeMap;

fn identity() -> ReleaseIdentity {
    ReleaseIdentity {
        source: SourceIdentity {
            repository: "sha256:repository".into(),
            commit: "1".repeat(40),
            cargo_lock_digest: format!("sha256:{}", "2".repeat(64)),
        },
        candidate: ArtifactIdentity {
            version: "2.0.1".into(),
            tag: "v2.0.1".into(),
            manifest_digest: format!("sha256:{}", "3".repeat(64)),
            assets: BTreeMap::new(),
        },
        previous: None,
        runtime: RuntimeIdentity {
            version: "2.0.1".into(),
            digest: format!("sha256:{}", "4".repeat(64)),
        },
        target: "test-target".into(),
        isolation: IsolationRootPolicy {
            home: "home".into(),
            xdg_config_home: "xdg".into(),
            tmp: "tmp".into(),
            cargo_home: "cargo".into(),
        },
    }
}

#[test]
fn inconsistent_failure_replacement_leaves_store_unchanged() {
    let mut store = PhaseReceiptStore::empty(identity());
    let phase = ReleasePhase::Prepare;
    let previous = PhaseFailure::new(FailureKind::Timeout, "timeout", "previous attempt");
    store.record_failure(phase, 1, previous).unwrap();
    let before = store.clone();

    let inconsistent = PhaseFailure {
        kind: FailureKind::Timeout,
        strategy: RetryStrategy::Block,
        code: "timeout".into(),
        diagnostic: "invalid retry strategy".into(),
    };
    assert!(matches!(
        store.record_failure(phase, 2, inconsistent),
        Err(ReceiptError::InconsistentFailure)
    ));
    assert_eq!(store, before);
}

#[test]
fn success_rejected_by_invalid_existing_evidence_leaves_store_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let existing_evidence = dir.path().join("prepare.json");
    let new_evidence = dir.path().join("build.json");
    std::fs::write(&existing_evidence, b"existing evidence").unwrap();
    std::fs::write(&new_evidence, b"new evidence").unwrap();

    let mut store = PhaseReceiptStore::empty(identity());
    store
        .record_success(ReleasePhase::Prepare, 1, "prepare", &existing_evidence)
        .unwrap();
    store
        .record_failure(
            ReleasePhase::SourceVerificationBuild,
            1,
            PhaseFailure::new(FailureKind::Timeout, "timeout", "previous attempt"),
        )
        .unwrap();
    std::fs::write(&existing_evidence, b"modified evidence").unwrap();
    let before = store.clone();

    assert!(matches!(
        store.record_success(
            ReleasePhase::SourceVerificationBuild,
            2,
            "build",
            &new_evidence
        ),
        Err(ReceiptError::EvidenceDigestMismatch)
    ));
    assert_eq!(store, before);
}

fn history_fixture() -> PhaseReceiptStore {
    let mut store = PhaseReceiptStore::empty(identity());
    for (phase, attempt) in [
        (ReleasePhase::Prepare, 1),
        (ReleasePhase::SourceVerificationBuild, 4),
        (ReleasePhase::Prepare, 2),
        (ReleasePhase::SourceVerificationBuild, 5),
        (ReleasePhase::Prepare, 3),
    ] {
        store
            .record_failure(
                phase,
                attempt,
                PhaseFailure::new(FailureKind::Timeout, "timeout", "retry"),
            )
            .unwrap();
    }
    store
}

fn load_raw_store(store: &PhaseReceiptStore) -> Result<PhaseReceiptStore, ReceiptError> {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("phase-receipts.json");
    std::fs::write(&path, serde_json::to_vec(store).unwrap()).unwrap();
    PhaseReceiptStore::load(&path, &store.identity)
}

#[test]
fn interleaved_monotonic_phase_histories_remain_valid() {
    let store = history_fixture();
    assert!(store.validate_binding(&store.identity).is_ok());
    assert!(load_raw_store(&store).is_ok());
}

#[test]
fn reordered_phase_history_is_rejected_on_load() {
    let mut store = history_fixture();
    store.history.swap(0, 2);
    assert!(matches!(
        load_raw_store(&store),
        Err(ReceiptError::InvalidHistory(ReleasePhase::Prepare))
    ));
}

#[test]
fn history_cannot_be_as_new_as_its_current_receipt() {
    let mut store = history_fixture();
    store.results[0].attempt = 2;
    assert!(matches!(
        load_raw_store(&store),
        Err(ReceiptError::InvalidHistory(ReleasePhase::Prepare))
    ));
}

#[test]
fn historical_phase_requires_a_current_receipt() {
    let mut store = history_fixture();
    store.results.remove(0);
    assert!(matches!(
        load_raw_store(&store),
        Err(ReceiptError::InvalidHistory(ReleasePhase::Prepare))
    ));
}

#[test]
fn completed_receipt_cannot_appear_as_a_replaced_historical_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let evidence = dir.path().join("evidence.json");
    std::fs::write(&evidence, b"successful evidence").unwrap();

    let mut completed = PhaseReceiptStore::empty(identity());
    completed
        .record_success(ReleasePhase::Prepare, 1, "prepare", &evidence)
        .unwrap();
    let mut store = PhaseReceiptStore::empty(identity());
    store
        .record_failure(
            ReleasePhase::Prepare,
            2,
            PhaseFailure::new(FailureKind::Timeout, "timeout", "retry"),
        )
        .unwrap();
    store.history.push(completed.results.remove(0));
    let path = dir.path().join("phase-receipts.json");
    std::fs::write(&path, serde_json::to_vec(&store).unwrap()).unwrap();
    assert!(matches!(
        PhaseReceiptStore::load(&path, &store.identity),
        Err(ReceiptError::InvalidHistory(ReleasePhase::Prepare))
    ));
}

#[test]
fn completed_idempotent_replay_rejects_impossible_history_without_mutating() {
    let directory = tempfile::tempdir().unwrap();
    let evidence = directory.path().join("prepare.json");
    std::fs::write(&evidence, b"prepare evidence").unwrap();
    let mut store = PhaseReceiptStore::empty(identity());
    store
        .record_success(ReleasePhase::Prepare, 2, "prepare", &evidence)
        .unwrap();
    let mut impossible_history = history_fixture();
    store.history.push(impossible_history.results.remove(0));
    let before = store.clone();
    assert!(matches!(
        store.record_success(ReleasePhase::Prepare, 3, "prepare", &evidence),
        Err(ReceiptError::InvalidHistory(ReleasePhase::Prepare))
    ));
    assert_eq!(store, before);
}

#[test]
fn completed_idempotent_replay_rejects_tampered_other_evidence_without_mutating() {
    let directory = tempfile::tempdir().unwrap();
    let prepare = directory.path().join("prepare.json");
    let build = directory.path().join("build.json");
    std::fs::write(&prepare, b"prepare evidence").unwrap();
    std::fs::write(&build, b"build evidence").unwrap();
    let mut store = PhaseReceiptStore::empty(identity());
    store
        .record_success(ReleasePhase::Prepare, 1, "prepare", &prepare)
        .unwrap();
    store
        .record_success(ReleasePhase::SourceVerificationBuild, 1, "build", &build)
        .unwrap();
    let before = store.clone();
    assert!(
        store
            .record_success(ReleasePhase::Prepare, 2, "prepare", &prepare)
            .is_ok()
    );
    assert_eq!(store, before);
    std::fs::write(&build, b"tampered other evidence").unwrap();
    assert!(matches!(
        store.record_success(ReleasePhase::Prepare, 2, "prepare", &prepare),
        Err(ReceiptError::EvidenceDigestMismatch)
    ));
    assert_eq!(store, before);
}

#[test]
fn completed_receipt_replay_requires_exact_evidence_and_current_phase() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first.json");
    let changed = directory.path().join("changed.json");
    std::fs::write(&first, b"evidence-a").unwrap();
    std::fs::write(&changed, b"evidence-b").unwrap();
    let mut store = PhaseReceiptStore::empty(identity());
    for phase in [ReleasePhase::Prepare, ReleasePhase::SourceVerificationBuild] {
        store
            .record_success(phase, 1, "phase-evidence-a", &first)
            .unwrap();
    }
    let before = store.clone();
    for (id, path) in [("phase-evidence-b", &first), ("phase-evidence-a", &changed)] {
        assert!(matches!(
            store.record_success(ReleasePhase::SourceVerificationBuild, 2, id, path),
            Err(ReceiptError::DuplicatePhase(
                ReleasePhase::SourceVerificationBuild
            ))
        ));
        assert_eq!(store, before);
    }
    store
        .record_success(
            ReleasePhase::SourceVerificationBuild,
            2,
            "phase-evidence-a",
            &first,
        )
        .unwrap();
    assert_eq!(store, before);
}

use super::*;
use cockpit_repository::logical_retirement::{
    DetachedLogicalRetirementProof, LOGICAL_RETIREMENT_SCHEMA_VERSION, LogicalRetirementDecision,
    LogicalRetirementSubject, LogicalRetirementTrustPort, PinnedLogicalRetirementIssuer,
};
use ed25519_dalek::{Signer, SigningKey};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const RESERVATION: &str = "logical-retirement-old";
const OLD: &str = "WI-LEGACY-LOGICAL";
const OTHER: &str = "WI-DISJOINT-LOGICAL";
const ID: &str = "opaque/exact";
const OTHER_RESOURCE: &str = "opaque/exact/sibling";

struct Host {
    pin: PinnedLogicalRetirementIssuer,
    during_verify: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl LogicalRetirementTrustPort for Host {
    fn current_pin(
        &self,
        repo: &Digest,
        store: &Digest,
        issuer: &str,
        key_id: &str,
    ) -> Option<PinnedLogicalRetirementIssuer> {
        if let Some(hook) = self.during_verify.lock().unwrap().take() {
            hook();
        }
        let pin = &self.pin;
        if &pin.repository_id != repo
            || &pin.store_binding_digest != store
            || pin.issuer != issuer
            || pin.key_id != key_id
        {
            return None;
        }
        Some(PinnedLogicalRetirementIssuer {
            issuer: pin.issuer.clone(),
            key_id: pin.key_id.clone(),
            repository_id: pin.repository_id.clone(),
            store_binding_digest: pin.store_binding_digest.clone(),
            public_key: pin.public_key,
            valid_from: pin.valid_from,
            valid_until: pin.valid_until,
        })
    }
}

fn fixture() -> (tempfile::TempDir, CoordinationStore) {
    fixture_with_mode(ResourceClaimMode::Exclusive)
}

fn fixture_with_mode(mode: ResourceClaimMode) -> (tempfile::TempDir, CoordinationStore) {
    let root = repository();
    let store = store(root.path());
    store.register(registration(root.path(), OLD, 1)).unwrap();
    let mut held = reservation(root.path(), OLD, RESERVATION, &[ID, OTHER_RESOURCE]);
    for claim in &mut held.resources {
        claim.mode = mode;
        if mode == ResourceClaimMode::Shared {
            claim.serial = false;
        }
    }
    reserve_resources(&store, held).unwrap();
    assert!(
        store
            .plan_logical_resource_retirement(RESERVATION, ID)
            .is_err()
    );
    advance(root.path(), &store, 2);
    store.register(registration(root.path(), OTHER, 1)).unwrap();
    reserve_resources(
        &store,
        reservation(root.path(), OTHER, "disjoint-old", &["independent"]),
    )
    .unwrap();
    (root, store)
}

fn advance(root: &Path, store: &CoordinationStore, generation: u64) {
    fs::write(root.join("generation.txt"), generation.to_string()).unwrap();
    run(root, &["add", "generation.txt"]);
    run(root, &["commit", "-qm", "advance synthetic generation"]);
    store.register(registration(root, OLD, generation)).unwrap();
}

fn proof(subject: LogicalRetirementSubject) -> (Host, Vec<u8>) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let key = SigningKey::from_bytes(&[19; 32]);
    let pin = PinnedLogicalRetirementIssuer {
        issuer: "synthetic-local-test".into(),
        key_id: "ed25519-fixture".into(),
        repository_id: subject.repository_id().clone(),
        store_binding_digest: subject.store_binding_digest().clone(),
        public_key: key.verifying_key().to_bytes(),
        valid_from: now - 60,
        valid_until: now + 120,
    };
    let mut proof = DetachedLogicalRetirementProof {
        schema_version: LOGICAL_RETIREMENT_SCHEMA_VERSION,
        issuer: pin.issuer.clone(),
        key_id: pin.key_id.clone(),
        subject,
        decision: LogicalRetirementDecision::LogicalOnly,
        issued_at: now - 1,
        expires_at: now + 60,
        signature_hex: String::new(),
    };
    proof.signature_hex = hex::encode(key.sign(&proof.signing_bytes().unwrap()).to_bytes());
    (
        Host {
            pin,
            during_verify: Mutex::new(None),
        },
        serde_json::to_vec(&proof).unwrap(),
    )
}

fn files(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn collect(
        root: &Path,
        path: &Path,
        result: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>,
    ) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(root, &path, result);
            } else {
                result.insert(
                    path.strip_prefix(root).unwrap().into(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut result = std::collections::BTreeMap::new();
    collect(root, root, &mut result);
    result
}

fn native_snapshot(root: &Path) -> Vec<[Vec<u8>; 2]> {
    [
        ["worktree", "list", "--porcelain"],
        ["show-ref", "--head", "--"],
    ]
    .into_iter()
    .map(|args| {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        [output.stdout, output.stderr]
    })
    .collect()
}

fn receipt_paths(store: &CoordinationStore) -> Vec<OsString> {
    fs::read_dir(store.root())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().starts_with("logical-retirement-"))
        .collect()
}

#[test]
fn signed_logical_retirement_keeps_held_and_unrelated_evidence_byte_exact() {
    let (root, store) = fixture();
    assert!(matches!(
        reserve_resources(&store, reservation(root.path(), OTHER, "before-marker-held", &[ID])),
        Err(CoordinationError::ResourceConflict(resource)) if resource == ID
    ));
    let before = files(store.root());
    let git_before = native_snapshot(root.path());
    let ordinary_before =
        serde_json::to_value(cockpit_repository::collaboration_projection(&store).unwrap())
            .unwrap();
    let subject = store
        .plan_logical_resource_retirement(RESERVATION, ID)
        .unwrap();
    let (host, wire) = proof(subject.clone());
    assert!(
        store
            .apply_logical_resource_retirement(None, RESERVATION, ID, &wire)
            .is_err()
    );
    assert!(
        store
            .apply_logical_resource_retirement(Some(&host), RESERVATION, OTHER_RESOURCE, &wire)
            .is_err()
    );
    let mut forged: DetachedLogicalRetirementProof = serde_json::from_slice(&wire).unwrap();
    forged.signature_hex = "00".repeat(64);
    assert!(
        store
            .apply_logical_resource_retirement(
                Some(&host),
                RESERVATION,
                ID,
                &serde_json::to_vec(&forged).unwrap()
            )
            .is_err()
    );
    assert_eq!(files(store.root()), before);

    let receipt = store
        .apply_logical_resource_retirement(Some(&host), RESERVATION, ID, &wire)
        .unwrap();
    assert_eq!(receipt.subject(), &subject);
    assert_eq!(receipt.signed_proof_json().as_bytes(), wire);
    assert_eq!(receipt.proof_digest(), &Digest::sha256_bytes(&wire));
    let receipt_value = serde_json::to_value(&receipt).unwrap();
    assert_eq!(receipt_value["disposition"], "logical_only");
    assert_eq!(receipt_value["physicalStop"], "unknown");
    let after = files(store.root());
    assert_eq!(after.len(), before.len() + 1);
    assert!(
        before
            .iter()
            .all(|(name, original)| after.get(name) == Some(original))
    );
    let [name] = receipt_paths(&store).try_into().unwrap();
    let receipt_path = store.root().join(PathBuf::from(name));
    assert_eq!(
        after[receipt_path.strip_prefix(store.root()).unwrap()],
        serde_json::to_vec(&receipt).unwrap()
    );
    assert_eq!(native_snapshot(root.path()), git_before);
    assert_eq!(
        serde_json::to_value(cockpit_repository::collaboration_projection(&store).unwrap())
            .unwrap(),
        ordinary_before
    );
    assert_eq!(
        store
            .apply_logical_resource_retirement(Some(&host), RESERVATION, ID, &wire)
            .unwrap(),
        receipt
    );
    assert_eq!(files(store.root()), after);

    assert_exact_marker_hold(reserve_resources(
        &store,
        reservation(root.path(), OTHER, "still-held", &[ID]),
    ));
    assert!(matches!(
        reserve_resources(&store, reservation(root.path(), OTHER, "held-sibling", &[OTHER_RESOURCE])),
        Err(CoordinationError::ResourceConflict(resource)) if resource == OTHER_RESOURCE
    ));
    assert_eq!(files(store.root()), after);
}

#[test]
fn logical_retirement_never_records_a_proof_for_a_newer_generation_or_another_store() {
    let (root, first) = fixture();
    let subject = first
        .plan_logical_resource_retirement(RESERVATION, ID)
        .unwrap();
    let (host, wire) = proof(subject);
    let original = files(first.root());
    let store_for_race = first.clone();
    let path_for_race = root.path().to_path_buf();
    *host.during_verify.lock().unwrap() = Some(Box::new(move || {
        advance(&path_for_race, &store_for_race, 3);
    }));
    assert!(
        first
            .apply_logical_resource_retirement(Some(&host), RESERVATION, ID, &wire)
            .is_err()
    );
    assert!(receipt_paths(&first).is_empty());
    assert_eq!(
        files(first.root())[Path::new("reservations")
            .join(format!("{RESERVATION}.json"))
            .as_path()],
        original[Path::new("reservations")
            .join(format!("{RESERVATION}.json"))
            .as_path()]
    );
    assert_eq!(
        files(first.root())[Path::new("reservations/disjoint-old.json")],
        original[Path::new("reservations/disjoint-old.json")]
    );
    let after = files(first.root());
    assert!(
        first
            .apply_logical_resource_retirement(Some(&host), RESERVATION, ID, &wire)
            .is_err()
    );
    assert_eq!(files(first.root()), after);

    let other_root = repository();
    attach(other_root.path()).unwrap();
    for relative in [
        ".ai/cockpit.toml".to_owned(),
        format!(".ai/work-items/active/{OLD}.contract.json"),
    ] {
        fs::copy(
            root.path().join(&relative),
            other_root.path().join(&relative),
        )
        .unwrap();
    }
    let other = store(other_root.path());
    other
        .register(registration(other_root.path(), OLD, 1))
        .unwrap();
    reserve_resources(
        &other,
        reservation(other_root.path(), OLD, RESERVATION, &[ID, OTHER_RESOURCE]),
    )
    .unwrap();
    advance(other_root.path(), &other, 2);
    assert_ne!(other_root.path(), root.path());
    assert_eq!(repository_id(other_root.path()), repository_id(root.path()));
    assert_eq!(
        other
            .inspect()
            .unwrap()
            .reservations
            .iter()
            .find(|row| row.reservation_id == RESERVATION),
        first
            .inspect()
            .unwrap()
            .reservations
            .iter()
            .find(|row| row.reservation_id == RESERVATION)
    );
    let other_snapshot = files(other.root());
    let error = other
        .apply_logical_resource_retirement(Some(&host), RESERVATION, ID, &wire)
        .unwrap_err();
    assert!(error.to_string().contains("subject has changed"), "{error}");
    assert_eq!(files(other.root()), other_snapshot);
}

fn shared_request(root: &Path, reservation_id: &str, id: &str) -> ResourceReservation {
    let mut request = reservation(root, OTHER, reservation_id, &[id]);
    request.resources[0].mode = ResourceClaimMode::Shared;
    request.resources[0].serial = false;
    request
}

fn assert_exact_marker_hold(result: Result<ResourceReservation, CoordinationError>) {
    let error = result.expect_err("an exact logical marker must independently hold new assignment");
    let text = error.to_string();
    assert!(
        text.contains("logical_resource_retirement_marker_requires_review"),
        "{error}"
    );
    assert!(!text.contains("approved"), "{error}");
}

#[test]
fn exact_logical_retirement_blocks_only_new_assignment_and_preserves_replay() {
    let (root, store) = fixture_with_mode(ResourceClaimMode::Shared);
    let prior_request = shared_request(root.path(), "compatible-before", ID);
    let prior = reserve_resources(&store, prior_request.clone()).unwrap();
    let held_path = store
        .root()
        .join("reservations")
        .join(format!("{RESERVATION}.json"));
    let held_before = fs::read(&held_path).unwrap();
    let (host, wire) = proof(
        store
            .plan_logical_resource_retirement(RESERVATION, ID)
            .unwrap(),
    );
    store
        .apply_logical_resource_retirement(Some(&host), RESERVATION, ID, &wire)
        .unwrap();
    let before = files(store.root());
    assert_eq!(reserve_resources(&store, prior_request).unwrap(), prior);
    assert_exact_marker_hold(reserve_resources(
        &store,
        shared_request(root.path(), "compatible-after", ID),
    ));
    assert_eq!(files(store.root()), before);
    let normal_sibling = shared_request(root.path(), "still-compatible-sibling", OTHER_RESOURCE);
    reserve_resources(&store, normal_sibling).unwrap();
    assert_eq!(fs::read(&held_path).unwrap(), held_before);
    assert_eq!(receipt_paths(&store).len(), 1);
}

fn simulated_terminal_fixture_row(store: &CoordinationStore) -> PathBuf {
    let held_path = store
        .root()
        .join("reservations")
        .join(format!("{RESERVATION}.json"));
    let original: serde_json::Value =
        serde_json::from_slice(&fs::read(&held_path).unwrap()).unwrap();
    fs::write(
        &held_path,
        serde_json::to_vec(&serde_json::json!({
            "state": "released", "reservation": original,
        }))
        .unwrap(),
    )
    .unwrap();
    held_path
}

#[test]
fn exact_marker_holds_without_conflicting_live_row_and_does_not_assert_approval() {
    let (control_root, control) = fixture();
    simulated_terminal_fixture_row(&control);
    reserve_resources(
        &control,
        reservation(control_root.path(), OTHER, "without-marker", &[ID]),
    )
    .unwrap();

    let (root, store) = fixture();
    let (host, wire) = proof(
        store
            .plan_logical_resource_retirement(RESERVATION, ID)
            .unwrap(),
    );
    store
        .apply_logical_resource_retirement(Some(&host), RESERVATION, ID, &wire)
        .unwrap();
    let simulated = simulated_terminal_fixture_row(&store);
    let before = files(store.root());
    assert_exact_marker_hold(reserve_resources(
        &store,
        reservation(root.path(), OTHER, "protected-by-marker", &[ID]),
    ));
    assert_eq!(files(store.root()), before);

    let [marker] = receipt_paths(&store).try_into().unwrap();
    fs::write(store.root().join(marker), b"malformed local marker").unwrap();
    let malformed = files(store.root());
    assert_exact_marker_hold(reserve_resources(
        &store,
        reservation(root.path(), OTHER, "protected-by-unverified-marker", &[ID]),
    ));
    assert_eq!(files(store.root()), malformed);
    reserve_resources(
        &store,
        reservation(root.path(), OTHER, "sibling-proceeds", &[OTHER_RESOURCE]),
    )
    .unwrap();
    assert_eq!(
        fs::read(&simulated).unwrap(),
        malformed[simulated.strip_prefix(store.root()).unwrap()]
    );
}

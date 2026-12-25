use super::*;
use cockpit_protocol::{COLLABORATION_SCHEMA_VERSION, ResourceClaim, ResourceClaimMode};
use ed25519_dalek::{Signer, SigningKey};

const NOW: i64 = 10_000;
const ISSUER: &str = "independent-owner-provider";
const KEY_ID: &str = "logical-only-1";

struct TestHost {
    public_key: [u8; 32],
    repository: Digest,
    store: Digest,
}

impl LogicalRetirementTrustPort for TestHost {
    fn current_pin(
        &self,
        repository_id: &Digest,
        store_binding_digest: &Digest,
        issuer: &str,
        key_id: &str,
    ) -> Option<PinnedLogicalRetirementIssuer> {
        if repository_id != &self.repository
            || store_binding_digest != &self.store
            || issuer != ISSUER
            || key_id != KEY_ID
        {
            return None;
        }
        Some(PinnedLogicalRetirementIssuer {
            issuer: ISSUER.into(),
            key_id: KEY_ID.into(),
            repository_id: self.repository.clone(),
            store_binding_digest: self.store.clone(),
            public_key: self.public_key,
            valid_from: NOW - 60,
            valid_until: NOW + 60,
        })
    }
}

fn held() -> ResourceReservation {
    ResourceReservation {
        schema_version: COLLABORATION_SCHEMA_VERSION,
        repository_id: Digest::sha256_bytes(b"held repository"),
        work_item_id: "WI-001-legacy".into(),
        reservation_id: "reservation-1".into(),
        generation: 1,
        resources: ["opaque-id", "opaque-id/neighbor"]
            .map(|id| ResourceClaim {
                resource_id: id.into(),
                mode: ResourceClaimMode::Exclusive,
                serial: true,
            })
            .into(),
    }
}

fn fixture() -> (
    TestHost,
    SigningKey,
    LogicalRetirementSubject,
    DetachedLogicalRetirementProof,
) {
    let held = held();
    let store = Digest::sha256_bytes(b"trusted local coordination store");
    let subject =
        LogicalRetirementSubject::select(&held, Some(2), store.clone(), "opaque-id").unwrap();
    let key = SigningKey::from_bytes(&[7; 32]);
    let host = TestHost {
        public_key: key.verifying_key().to_bytes(),
        repository: held.repository_id,
        store,
    };
    let proof = DetachedLogicalRetirementProof {
        schema_version: LOGICAL_RETIREMENT_SCHEMA_VERSION,
        issuer: ISSUER.into(),
        key_id: KEY_ID.into(),
        subject: subject.clone(),
        decision: LogicalRetirementDecision::LogicalOnly,
        issued_at: NOW - 20,
        expires_at: NOW + 20,
        signature_hex: String::new(),
    };
    (host, key, subject, proof)
}

fn sign(proof: &mut DetachedLogicalRetirementProof, key: &SigningKey) -> Vec<u8> {
    proof.signature_hex = hex::encode(key.sign(&proof.signing_bytes().unwrap()).to_bytes());
    serde_json::to_vec(proof).unwrap()
}

#[test]
fn detached_logical_retirement_verifies_only_for_independent_trusted_host() {
    let (host, key, subject, mut proof) = fixture();
    let bytes = sign(&mut proof, &key);
    let verified = verify_logical_retirement(Some(&host), &subject, &bytes, NOW)
        .expect("real detached signature for exact logical-only subject");
    assert_eq!(verified.subject(), &subject);
    assert_eq!(verified.subject().logical_resource_id(), "opaque-id");
    assert_eq!(verified.subject().current_generation(), 2);
    assert_eq!(verified.require_current_at(NOW + 19), Ok(()));
    assert_eq!(
        verified.require_current_at(NOW + 20),
        Err(LogicalRetirementVerificationError::NotCurrent)
    );
    assert_eq!(verified.canonical_proof_bytes(), bytes);
    assert_eq!(verified.proof_digest(), &Digest::sha256_bytes(&bytes));
    assert_eq!(
        verify_logical_retirement(None, &subject, &bytes, NOW).err(),
        Some(LogicalRetirementVerificationError::ConfirmationUnavailable),
    );
}

#[test]
fn detached_logical_retirement_enforces_exact_max_age_and_time_bounds() {
    let (host, key, subject, mut proof) = fixture();
    proof.expires_at = proof.issued_at + MAX_PROOF_AGE_SECONDS;
    let bytes = sign(&mut proof, &key);
    assert!(verify_logical_retirement(Some(&host), &subject, &bytes, NOW).is_ok());
    proof.expires_at += 1;
    let bytes = sign(&mut proof, &key);
    assert_eq!(
        verify_logical_retirement(Some(&host), &subject, &bytes, NOW).err(),
        Some(LogicalRetirementVerificationError::NotCurrent)
    );
    proof.expires_at = i64::MAX;
    proof.issued_at = i64::MIN;
    let bytes = sign(&mut proof, &key);
    assert_eq!(
        verify_logical_retirement(Some(&host), &subject, &bytes, NOW).err(),
        Some(LogicalRetirementVerificationError::NotCurrent)
    );
}

#[test]
fn detached_logical_retirement_rejects_forgery_scope_drift_and_invalid_wire() {
    let (mut host, key, subject, mut proof) = fixture();
    let valid = sign(&mut proof, &key);
    let verify = |host: &TestHost, subject: &LogicalRetirementSubject, bytes: &[u8], now| {
        verify_logical_retirement(Some(host), subject, bytes, now).err()
    };
    let alternate_key = SigningKey::from_bytes(&[8; 32]);
    assert_eq!(
        verify(
            &host,
            &subject,
            &sign(&mut proof.clone(), &alternate_key),
            NOW
        ),
        Some(LogicalRetirementVerificationError::SignatureRejected),
    );
    host.public_key = alternate_key.verifying_key().to_bytes();
    assert_eq!(
        verify(&host, &subject, &valid, NOW),
        Some(LogicalRetirementVerificationError::SignatureRejected)
    );
    host.public_key = key.verifying_key().to_bytes();
    let other_store = LogicalRetirementSubject::select(
        &held(),
        Some(2),
        Digest::sha256_bytes(b"other local clone"),
        "opaque-id",
    )
    .unwrap();
    let new_generation =
        LogicalRetirementSubject::select(&held(), Some(3), host.store.clone(), "opaque-id")
            .unwrap();
    let other_resource = LogicalRetirementSubject::select(
        &held(),
        Some(2),
        host.store.clone(),
        "opaque-id/neighbor",
    )
    .unwrap();
    for generation in [None, Some(0), Some(1)] {
        assert_eq!(
            LogicalRetirementSubject::select(&held(), generation, host.store.clone(), "opaque-id")
                .err(),
            Some(LogicalRetirementVerificationError::BindingMismatch),
        );
    }
    let mut newer_held = held();
    newer_held.generation = 3;
    assert_eq!(
        LogicalRetirementSubject::select(&newer_held, Some(2), host.store.clone(), "opaque-id")
            .err(),
        Some(LogicalRetirementVerificationError::BindingMismatch),
    );
    assert_eq!(
        LogicalRetirementSubject::select(&held(), Some(2), host.store.clone(), "opaque").err(),
        Some(LogicalRetirementVerificationError::BindingMismatch),
    );
    let mut other_wi = held();
    other_wi.work_item_id = "WI-002-legacy".into();
    let other_wi =
        LogicalRetirementSubject::select(&other_wi, Some(2), host.store.clone(), "opaque-id")
            .unwrap();
    let mut other_repo = held();
    other_repo.repository_id = Digest::sha256_bytes(b"other repository");
    let other_repo =
        LogicalRetirementSubject::select(&other_repo, Some(2), host.store.clone(), "opaque-id")
            .unwrap();
    for changed in [
        other_store,
        new_generation,
        other_resource,
        other_wi,
        other_repo,
    ] {
        assert_eq!(
            verify(&host, &changed, &valid, NOW),
            Some(LogicalRetirementVerificationError::BindingMismatch)
        );
    }
    assert_eq!(
        verify(&host, &subject, &valid, NOW + 20),
        Some(LogicalRetirementVerificationError::NotCurrent)
    );
    let duplicate = format!(
        r#"{{"schemaVersion":1,{}"#,
        std::str::from_utf8(&valid[1..]).unwrap()
    );
    assert_eq!(
        verify(&host, &subject, duplicate.as_bytes(), NOW),
        Some(LogicalRetirementVerificationError::InvalidProof)
    );
    let wrong_action = std::str::from_utf8(&valid)
        .unwrap()
        .replace(r#""logical_only""#, r#""released""#);
    assert_eq!(
        verify(&host, &subject, wrong_action.as_bytes(), NOW),
        Some(LogicalRetirementVerificationError::InvalidProof)
    );
    let alternative_domain = String::from_utf8(proof.signing_bytes().unwrap())
        .unwrap()
        .replace(SIGNATURE_DOMAIN, "ai-cockpit/verification-admission/v1");
    proof.signature_hex = hex::encode(key.sign(alternative_domain.as_bytes()).to_bytes());
    assert_eq!(
        verify(&host, &subject, &serde_json::to_vec(&proof).unwrap(), NOW),
        Some(LogicalRetirementVerificationError::SignatureRejected)
    );
}

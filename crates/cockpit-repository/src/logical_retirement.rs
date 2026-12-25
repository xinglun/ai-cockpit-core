use cockpit_core::Digest;
use cockpit_protocol::{COLLABORATION_SCHEMA_VERSION, ResourceReservation};
use ed25519_dalek::{Signature, VerifyingKey};

#[path = "logical_retirement_verification_rule.rs"]
mod verification_rule;
use serde::{Deserialize, Serialize};
use verification_rule::{
    logical_retirement_pin_matches, logical_retirement_subject_matches,
    logical_retirement_time_current, may_mint_logical_retirement,
};

const SIGNATURE_DOMAIN: &str = "ai-cockpit/human-logical-retirement/v1";
pub const LOGICAL_RETIREMENT_SCHEMA_VERSION: u32 = 1;
const MAX_PROOF_BYTES: usize = 8 * 1024;
const MAX_LOGICAL_RESOURCE_ID_BYTES: usize = 1024;
const MAX_SCOPE_ID_BYTES: usize = 128;
const MAX_PROOF_AGE_SECONDS: i64 = 600;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogicalRetirementDecision {
    LogicalOnly,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LogicalRetirementSubject {
    repository_id: Digest,
    store_binding_digest: Digest,
    work_item_id: String,
    reservation_id: String,
    held_reservation_digest: Digest,
    held_generation: u64,
    current_generation: u64,
    logical_resource_id: String,
}

impl LogicalRetirementSubject {
    pub fn select(
        reservation: &ResourceReservation,
        current_generation: Option<u64>,
        store_binding_digest: Digest,
        resource_id: &str,
    ) -> Result<Self, LogicalRetirementVerificationError> {
        if reservation.schema_version != COLLABORATION_SCHEMA_VERSION {
            return Err(LogicalRetirementVerificationError::BindingMismatch);
        }
        let Some(current_generation) = current_generation else {
            return Err(LogicalRetirementVerificationError::BindingMismatch);
        };
        if !reservation
            .resources
            .iter()
            .any(|claim| claim.resource_id == resource_id)
        {
            return Err(LogicalRetirementVerificationError::BindingMismatch);
        }
        let held_reservation_digest = cockpit_protocol::digest_json(reservation)
            .map_err(|_| LogicalRetirementVerificationError::InvalidProof)?;
        let subject = Self {
            repository_id: reservation.repository_id.clone(),
            store_binding_digest,
            work_item_id: reservation.work_item_id.clone(),
            reservation_id: reservation.reservation_id.clone(),
            held_reservation_digest,
            held_generation: reservation.generation,
            current_generation,
            logical_resource_id: resource_id.to_owned(),
        };
        if !subject.is_exact() {
            return Err(LogicalRetirementVerificationError::BindingMismatch);
        }
        Ok(subject)
    }

    fn is_exact(&self) -> bool {
        self.repository_id.as_str().parse::<Digest>().is_ok()
            && self.store_binding_digest.as_str().parse::<Digest>().is_ok()
            && self
                .held_reservation_digest
                .as_str()
                .parse::<Digest>()
                .is_ok()
            && valid_bounded_text(&self.work_item_id, MAX_SCOPE_ID_BYTES)
            && crate::validate_work_item_id(&self.work_item_id).is_ok()
            && valid_bounded_text(&self.reservation_id, MAX_SCOPE_ID_BYTES)
            && !matches!(self.reservation_id.as_str(), "." | "..")
            && !self.reservation_id.contains(['/', '\\'])
            && self.held_generation > 0
            && self.current_generation > self.held_generation
            && valid_bounded_text(&self.logical_resource_id, MAX_LOGICAL_RESOURCE_ID_BYTES)
    }

    pub fn repository_id(&self) -> &Digest {
        &self.repository_id
    }
    pub fn store_binding_digest(&self) -> &Digest {
        &self.store_binding_digest
    }
    pub fn work_item_id(&self) -> &str {
        &self.work_item_id
    }
    pub fn reservation_id(&self) -> &str {
        &self.reservation_id
    }
    pub fn held_reservation_digest(&self) -> &Digest {
        &self.held_reservation_digest
    }
    pub fn held_generation(&self) -> u64 {
        self.held_generation
    }
    pub fn current_generation(&self) -> u64 {
        self.current_generation
    }
    pub fn logical_resource_id(&self) -> &str {
        &self.logical_resource_id
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DetachedLogicalRetirementProof {
    pub schema_version: u32,
    pub issuer: String,
    pub key_id: String,
    pub subject: LogicalRetirementSubject,
    pub decision: LogicalRetirementDecision,
    pub issued_at: i64,
    pub expires_at: i64,
    pub signature_hex: String,
}

impl DetachedLogicalRetirementProof {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&(
            SIGNATURE_DOMAIN,
            self.schema_version,
            &self.issuer,
            &self.key_id,
            &self.subject,
            self.decision,
            self.issued_at,
            self.expires_at,
        ))
    }
}

pub struct PinnedLogicalRetirementIssuer {
    pub issuer: String,
    pub key_id: String,
    pub repository_id: Digest,
    pub store_binding_digest: Digest,
    pub public_key: [u8; 32],
    pub valid_from: i64,
    pub valid_until: i64,
}

pub trait LogicalRetirementTrustPort: Send + Sync {
    fn current_pin(
        &self,
        repository_id: &Digest,
        store_binding_digest: &Digest,
        issuer: &str,
        key_id: &str,
    ) -> Option<PinnedLogicalRetirementIssuer>;
}

pub struct VerifiedLogicalRetirement {
    subject: LogicalRetirementSubject,
    canonical_proof_bytes: Vec<u8>,
    proof_digest: Digest,
    issued_at: i64,
    valid_until: i64,
}

impl VerifiedLogicalRetirement {
    pub fn subject(&self) -> &LogicalRetirementSubject {
        &self.subject
    }
    pub fn canonical_proof_bytes(&self) -> &[u8] {
        &self.canonical_proof_bytes
    }
    pub fn proof_digest(&self) -> &Digest {
        &self.proof_digest
    }
    pub fn require_current_at(&self, now: i64) -> Result<(), LogicalRetirementVerificationError> {
        if self.issued_at <= now && now < self.valid_until {
            Ok(())
        } else {
            Err(LogicalRetirementVerificationError::NotCurrent)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum LogicalRetirementVerificationError {
    #[error("independent human confirmation is unavailable")]
    ConfirmationUnavailable,
    #[error("detached logical retirement proof is invalid")]
    InvalidProof,
    #[error("detached logical retirement subject has changed")]
    BindingMismatch,
    #[error("the logical retirement proof is not current")]
    NotCurrent,
    #[error("the logical retirement signature failed verification")]
    SignatureRejected,
}

fn valid_bounded_text(text: &str, maximum: usize) -> bool {
    text.len() <= maximum && !text.trim().is_empty() && !text.chars().any(char::is_control)
}

fn valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_SCOPE_ID_BYTES
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

pub fn verify_logical_retirement(
    host: Option<&dyn LogicalRetirementTrustPort>,
    expected: &LogicalRetirementSubject,
    wire: &[u8],
    now: i64,
) -> Result<VerifiedLogicalRetirement, LogicalRetirementVerificationError> {
    use LogicalRetirementVerificationError as Failure;

    let host = host.ok_or(Failure::ConfirmationUnavailable)?;
    if wire.is_empty() || wire.len() > MAX_PROOF_BYTES {
        return Err(Failure::InvalidProof);
    }
    crate::reject_duplicate_json_keys(wire).map_err(|_| Failure::InvalidProof)?;
    let proof: DetachedLogicalRetirementProof =
        serde_json::from_slice(wire).map_err(|_| Failure::InvalidProof)?;
    let recognized = proof.schema_version == LOGICAL_RETIREMENT_SCHEMA_VERSION
        && proof.decision == LogicalRetirementDecision::LogicalOnly
        && valid_label(&proof.issuer)
        && valid_label(&proof.key_id);
    if !recognized {
        return Err(Failure::InvalidProof);
    }
    let exact_subject =
        logical_retirement_subject_matches!(expected.is_exact(), &proof.subject, expected);
    if !exact_subject {
        return Err(Failure::BindingMismatch);
    }
    let pin = host
        .current_pin(
            expected.repository_id(),
            expected.store_binding_digest(),
            &proof.issuer,
            &proof.key_id,
        )
        .ok_or(Failure::ConfirmationUnavailable)?;
    let exact_pin = logical_retirement_pin_matches!(
        &pin.repository_id,
        expected.repository_id(),
        &pin.store_binding_digest,
        expected.store_binding_digest(),
        pin.issuer.as_str(),
        proof.issuer.as_str(),
        pin.key_id.as_str(),
        proof.key_id.as_str()
    );
    if !exact_pin {
        return Err(Failure::ConfirmationUnavailable);
    }
    let valid_until = proof.expires_at.min(pin.valid_until);
    let timely = logical_retirement_time_current!(
        pin.valid_from,
        proof.issued_at,
        now,
        proof.expires_at,
        pin.valid_until,
        MAX_PROOF_AGE_SECONDS
    );
    if !timely {
        return Err(Failure::NotCurrent);
    }
    let mut signature_bytes = [0; 64];
    let signature_valid = proof.signature_hex.len() == 128
        && proof
            .signature_hex
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        && hex::decode_to_slice(&proof.signature_hex, &mut signature_bytes).is_ok()
        && VerifyingKey::from_bytes(&pin.public_key).is_ok_and(|key| {
            proof.signing_bytes().is_ok_and(|bytes| {
                key.verify_strict(&bytes, &Signature::from_bytes(&signature_bytes))
                    .is_ok()
            })
        });
    if !may_mint_logical_retirement!(
        recognized,
        exact_subject,
        exact_pin,
        timely,
        signature_valid
    ) {
        return Err(Failure::SignatureRejected);
    }
    let canonical_proof_bytes = serde_json::to_vec(&proof).map_err(|_| Failure::InvalidProof)?;
    let proof_digest = Digest::sha256_bytes(&canonical_proof_bytes);
    Ok(VerifiedLogicalRetirement {
        subject: proof.subject,
        canonical_proof_bytes,
        proof_digest,
        issued_at: proof.issued_at,
        valid_until,
    })
}

#[cfg(test)]
#[path = "logical_retirement_tests.rs"]
mod tests;

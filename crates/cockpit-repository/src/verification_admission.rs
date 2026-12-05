use crate::ObserverError;
use cockpit_core::Digest;
use cockpit_protocol::TaskAuthorizationCaller;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cell::RefCell, path::Path, sync::Arc};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationAdmission {
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub snapshot_digest: Digest,
    pub observed_changed_paths: Vec<String>,
    pub plan_digest: Digest,
    pub attempt_id: Digest,
    pub receipt_digest: Digest,
    pub action: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationAttestation {
    pub issuer: String,
    pub binding: VerificationAdmission,
    pub caller: TaskAuthorizationCaller,
    pub admitted_at: i64,
    pub signature: String,
}

impl VerificationAttestation {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&(
            "ai-cockpit/verification-admission/v1",
            &self.issuer,
            &self.binding,
            &self.caller,
            self.admitted_at,
        ))
    }
}

#[derive(Clone, Debug)]
pub struct VerificationTrust {
    pub repository_id: String,
    pub issuer: String,
    pub issuer_key: [u8; 32],
    pub revocation_key: [u8; 32],
    pub minimum_revocation_version: u64,
    pub revocation_checkpoint: Digest,
    pub revocations: VerificationRevocations,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationRevocations {
    pub issuer: String,
    pub version: u64,
    pub valid_from: i64,
    pub valid_until: i64,
    pub revoked_attempts: Vec<Digest>,
    pub revoked_callers: Vec<String>,
    pub signature: String,
}

impl VerificationRevocations {
    pub fn signing_bytes(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(&(
            "ai-cockpit/verification-revocations/v1",
            &self.issuer,
            self.version,
            self.valid_from,
            self.valid_until,
            &self.revoked_attempts,
            &self.revoked_callers,
        ))
    }
}

pub trait VerificationAdmissionHost: Send + Sync {
    fn attest(&self, _binding: &VerificationAdmission) -> Option<VerificationAttestation> {
        None
    }

    fn trust(&self, repository_id: &str, issuer: &str) -> Option<VerificationTrust>;
}

thread_local! {
    static HOST: RefCell<Option<Arc<dyn VerificationAdmissionHost>>> = const { RefCell::new(None) };
}

pub fn with_verification_admission_host<R>(
    host: Arc<dyn VerificationAdmissionHost>,
    operation: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<Arc<dyn VerificationAdmissionHost>>);

    impl Drop for Restore {
        fn drop(&mut self) {
            HOST.with(|host| host.replace(self.0.take()));
        }
    }

    let _restore = Restore(HOST.with(|slot| slot.replace(Some(host))));
    operation()
}

pub fn verification_admission_host() -> Option<Arc<dyn VerificationAdmissionHost>> {
    HOST.with(|host| host.borrow().clone())
}

pub fn has_live_scope(root: &Path, work_item_id: &str) -> Result<bool, ObserverError> {
    if verification_admission_host().is_none() {
        return Ok(false);
    }
    crate::validate_work_item_id(work_item_id)?;
    let contract = crate::read_contract(&root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    )))?;
    applies_to(root, work_item_id, &contract)
}

pub(crate) fn applies_to(
    root: &Path,
    work_item_id: &str,
    contract: &cockpit_protocol::Contract,
) -> Result<bool, ObserverError> {
    Ok(
        crate::effective_resource_context(root, work_item_id, contract)?.is_some_and(|context| {
            context.provider == cockpit_protocol::gitlab_finalization::PROVIDER
        }),
    )
}

fn proof_error(path: &Path, detail: &str) -> ObserverError {
    ObserverError::State {
        path: path.to_owned(),
        message: format!(
            "verification admission proof: {detail}; refresh trusted revocation evidence or rerun verification through an authorized host"
        ),
    }
}

fn valid_signature(key: &[u8; 32], bytes: &[u8], signature: &str) -> bool {
    let mut signature_bytes = [0; 64];
    if hex::decode_to_slice(signature, &mut signature_bytes).is_err() {
        return false;
    }
    let Ok(key) = VerifyingKey::from_bytes(key) else {
        return false;
    };
    key.verify_strict(bytes, &Signature::from_bytes(&signature_bytes))
        .is_ok()
}

fn validate(
    trust: &VerificationTrust,
    proof: &VerificationAttestation,
    expected: &VerificationAdmission,
    now: i64,
) -> Result<(), &'static str> {
    if &proof.binding != expected
        || expected.action != "run_verification"
        || proof.issuer != trust.issuer
        || expected.repository_id != trust.repository_id
        || proof.caller.actor.trim().is_empty()
        || proof.caller.authority_source.trim().is_empty()
        || proof.admitted_at <= 0
        || proof.admitted_at > now
    {
        return Err("issuer, caller or verification binding mismatch");
    }
    let revocations = &trust.revocations;
    let bytes = revocations
        .signing_bytes()
        .map_err(|_| "invalid revocation list")?;
    if revocations.issuer != trust.issuer
        || revocations.version == 0
        || revocations.version < trust.minimum_revocation_version
        || Digest::sha256_bytes(&bytes) != trust.revocation_checkpoint
        || !valid_signature(&trust.revocation_key, &bytes, &revocations.signature)
        || now < revocations.valid_from
        || now >= revocations.valid_until
    {
        return Err("missing, stale or untrusted revocation checkpoint");
    }
    if revocations.revoked_attempts.contains(&expected.attempt_id)
        || revocations.revoked_callers.contains(&proof.caller.actor)
    {
        return Err("original verification admission revoked");
    }
    let bytes = proof.signing_bytes().map_err(|_| "invalid attestation")?;
    if !valid_signature(&trust.issuer_key, &bytes, &proof.signature) {
        return Err("signature mismatch");
    }
    Ok(())
}

pub(crate) fn binding(
    root: &Path,
    evidence: &Value,
    attempt_id: Digest,
    observed_changed_paths: Vec<String>,
) -> Result<VerificationAdmission, ObserverError> {
    let field = |name: &str| {
        evidence[name]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| proof_error(root, "incomplete verification binding"))
    };
    let digest = |name: &str| {
        field(name)?
            .parse::<Digest>()
            .map_err(|_| proof_error(root, "invalid verification digest"))
    };
    let plan = &evidence["receipt"]["planReceipt"];
    if !plan.is_object() {
        return Err(proof_error(root, "missing verification plan"));
    }
    let canonical_digest = |value: &Value| {
        cockpit_protocol::digest_json(value)
            .map_err(|_| proof_error(root, "invalid verification receipt"))
    };
    let receipt_digest = canonical_digest(&evidence["receipt"])?;
    if receipt_digest != digest("receiptDigest")? {
        return Err(proof_error(root, "receipt digest mismatch"));
    }
    Ok(VerificationAdmission {
        repository_id: field("repositoryId")?.to_owned(),
        work_item_id: field("workItemId")?.to_owned(),
        contract_digest: digest("contractDigest")?,
        snapshot_digest: digest("repositorySnapshotDigest")?,
        observed_changed_paths,
        plan_digest: canonical_digest(plan)?,
        attempt_id,
        receipt_digest,
        action: "run_verification".into(),
    })
}

fn validate_with_host(
    root: &Path,
    host: &dyn VerificationAdmissionHost,
    proof: &VerificationAttestation,
    binding: &VerificationAdmission,
) -> Result<(), ObserverError> {
    let trust = host
        .trust(&binding.repository_id, &proof.issuer)
        .ok_or_else(|| proof_error(root, "no trusted issuer or revocation information"))?;
    validate(&trust, proof, binding, chrono::Utc::now().timestamp())
        .map_err(|detail| proof_error(root, detail))
}

pub(crate) fn attest(
    root: &Path,
    host: &dyn VerificationAdmissionHost,
    evidence: &mut Value,
    attempt_id: Digest,
    caller: Option<&TaskAuthorizationCaller>,
    observed_changed_paths: &[String],
) -> Result<(), ObserverError> {
    let binding = binding(root, evidence, attempt_id, observed_changed_paths.to_vec())?;
    let proof = host
        .attest(&binding)
        .ok_or_else(|| proof_error(root, "verified original caller is unavailable"))?;
    if Some(&proof.caller) != caller {
        return Err(proof_error(
            root,
            "verified caller differs from the admitted caller",
        ));
    }
    validate_with_host(root, host, &proof, &binding)?;
    evidence["verificationAdmission"] = serde_json::to_value(proof)
        .map_err(|_| proof_error(root, "could not persist original admission"))?;
    Ok(())
}

pub(crate) fn historical_admission(
    root: &Path,
    evidence: &Value,
    attempt_id: Digest,
) -> Result<VerificationAttestation, ObserverError> {
    let host = verification_admission_host()
        .ok_or_else(|| proof_error(root, "trusted historical verifier is unavailable"))?;
    let proof: VerificationAttestation =
        serde_json::from_value(evidence["verificationAdmission"].clone())
            .map_err(|_| proof_error(root, "original admission record is malformed or missing"))?;
    let binding = binding(
        root,
        evidence,
        attempt_id,
        proof.binding.observed_changed_paths.clone(),
    )?;
    validate_with_host(root, host.as_ref(), &proof, &binding)?;
    Ok(proof)
}

fn attempt_path(root: &Path, work_item_id: &str, id: &Value) -> Result<String, ObserverError> {
    crate::validate_work_item_id(work_item_id)?;
    let digest = id
        .as_str()
        .and_then(|id| id.parse::<Digest>().ok())
        .ok_or_else(|| proof_error(root, "missing or invalid attempt ID"))?;
    let hex = digest
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(|| proof_error(root, "invalid attempt ID"))?;
    Ok(format!(
        ".ai/evidence/{work_item_id}.verification-attempt.{hex}.json"
    ))
}

pub(crate) fn attested_attempt_path(
    root: &Path,
    work_item_id: &str,
    evidence: &Value,
) -> Result<String, ObserverError> {
    attempt_path(
        root,
        work_item_id,
        &evidence["verificationAdmission"]["binding"]["attemptId"],
    )
}

pub(crate) fn load_recorded_attempt(
    root: &Path,
    work_item_id: &str,
    write_result: &Value,
) -> Result<Value, ObserverError> {
    let path = attempt_path(root, work_item_id, &write_result["attemptId"])?;
    let bytes = crate::legacy_closeout_source::optional_read(root, &path)?
        .ok_or_else(|| proof_error(root, "immutable attempt is unavailable"))?;
    let attempt = crate::parse_governance_json(&root.join(path), &bytes)?;
    if attempt["attemptId"] != write_result["attemptId"] {
        return Err(proof_error(root, "stored attempt ID mismatch"));
    }
    Ok(attempt)
}

pub(crate) fn exact_attempt(
    root: &Path,
    evidence: &Value,
    attempt: &Value,
) -> Result<Digest, ObserverError> {
    let mut unsigned = attempt.clone();
    let supplied = unsigned
        .as_object_mut()
        .and_then(|fields| fields.remove("attemptId"))
        .and_then(|value| {
            value
                .as_str()
                .and_then(|value| value.parse::<Digest>().ok())
        })
        .ok_or_else(|| proof_error(root, "missing or invalid attempt ID"))?;
    if cockpit_protocol::digest_json(&unsigned).ok().as_ref() != Some(&supplied)
        || attempt["kind"] != "verification_attempt"
        || attempt["state"] != "execution_completed"
        || attempt["passed"] != true
        || attempt["receipt"] != evidence["receipt"]
        || [
            "repositoryId",
            "workItemId",
            "contractDigest",
            "runtimeVersion",
            "runtimeDigest",
        ]
        .iter()
        .any(|name| attempt[name] != evidence[name])
    {
        return Err(proof_error(
            root,
            "immutable attempt does not match receipt",
        ));
    }
    Ok(supplied)
}

#[cfg(test)]
pub(crate) fn test_host(caller: TaskAuthorizationCaller) -> Arc<dyn VerificationAdmissionHost> {
    use ed25519_dalek::{Signer, SigningKey};

    struct Host {
        caller: TaskAuthorizationCaller,
        issuer: SigningKey,
        checkpoint: VerificationTrust,
        repository: std::sync::Mutex<Option<String>>,
    }

    impl VerificationAdmissionHost for Host {
        fn attest(&self, binding: &VerificationAdmission) -> Option<VerificationAttestation> {
            let mut repo = self.repository.lock().unwrap();
            if repo.get_or_insert_with(|| binding.repository_id.clone()) != &binding.repository_id {
                return None;
            }
            let mut proof = VerificationAttestation {
                issuer: "test-verification-host".into(),
                binding: binding.clone(),
                caller: self.caller.clone(),
                admitted_at: chrono::Utc::now().timestamp(),
                signature: String::new(),
            };
            proof.signature =
                hex::encode(self.issuer.sign(&proof.signing_bytes().unwrap()).to_bytes());
            Some(proof)
        }

        fn trust(&self, repository_id: &str, issuer: &str) -> Option<VerificationTrust> {
            if self.repository.lock().unwrap().as_deref() != Some(repository_id)
                || issuer != "test-verification-host"
            {
                return None;
            }
            let mut checkpoint = self.checkpoint.clone();
            checkpoint.repository_id = repository_id.into();
            Some(checkpoint)
        }
    }

    let issuer = SigningKey::from_bytes(&[57; 32]);
    let revocation = SigningKey::from_bytes(&[38; 32]);
    let now = chrono::Utc::now().timestamp();
    let mut revocations = VerificationRevocations {
        issuer: "test-verification-host".into(),
        version: 1,
        valid_from: now - 120,
        valid_until: now + 900,
        revoked_attempts: Vec::new(),
        revoked_callers: Vec::new(),
        signature: String::new(),
    };
    let bytes = revocations.signing_bytes().unwrap();
    revocations.signature = hex::encode(revocation.sign(&bytes).to_bytes());
    Arc::new(Host {
        caller,
        issuer: issuer.clone(),
        checkpoint: VerificationTrust {
            repository_id: String::new(),
            issuer: revocations.issuer.clone(),
            issuer_key: issuer.verifying_key().to_bytes(),
            revocation_key: revocation.verifying_key().to_bytes(),
            minimum_revocation_version: 1,
            revocation_checkpoint: Digest::sha256_bytes(&bytes),
            revocations,
        },
        repository: std::sync::Mutex::new(None),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_protocol::AssuranceLevel;
    use ed25519_dalek::{Signer, SigningKey};

    fn digest(label: &str) -> Digest {
        Digest::sha256_bytes(label.as_bytes())
    }

    #[test]
    fn rejects_stale_revoked_or_mismatched_verification_admission() {
        let now = 12345;
        let issuer = SigningKey::from_bytes(&[46; 32]);
        let revocation = SigningKey::from_bytes(&[73; 32]);
        let binding = VerificationAdmission {
            repository_id: "test-repository".into(),
            work_item_id: "WI-0001-test".into(),
            contract_digest: digest("contract"),
            snapshot_digest: digest("snapshot"),
            observed_changed_paths: vec!["test.txt".into()],
            plan_digest: digest("plan"),
            attempt_id: digest("attempt"),
            receipt_digest: digest("receipt"),
            action: "run_verification".into(),
        };
        let mut proof = VerificationAttestation {
            issuer: "fixture-issuer".into(),
            binding: binding.clone(),
            caller: TaskAuthorizationCaller {
                schema_version: 1,
                actor: "test-caller".into(),
                authority_source: "test-authority".into(),
                assurance: AssuranceLevel::SelfDeclared,
            },
            admitted_at: now - 2,
            signature: String::new(),
        };
        proof.signature = hex::encode(issuer.sign(&proof.signing_bytes().unwrap()).to_bytes());
        let mut list = VerificationRevocations {
            issuer: proof.issuer.clone(),
            version: 2,
            valid_from: now - 100,
            valid_until: now + 100,
            revoked_attempts: Vec::new(),
            revoked_callers: Vec::new(),
            signature: String::new(),
        };
        let checkpoint = |list: &mut VerificationRevocations| {
            let bytes = list.signing_bytes().unwrap();
            list.signature = hex::encode(revocation.sign(&bytes).to_bytes());
            Digest::sha256_bytes(&bytes)
        };
        let mut trust = VerificationTrust {
            repository_id: binding.repository_id.clone(),
            issuer: proof.issuer.clone(),
            issuer_key: issuer.verifying_key().to_bytes(),
            revocation_key: revocation.verifying_key().to_bytes(),
            minimum_revocation_version: 2,
            revocation_checkpoint: checkpoint(&mut list),
            revocations: list.clone(),
        };
        assert_eq!(validate(&trust, &proof, &binding, now), Ok(()));
        assert_eq!(validate(&trust, &proof, &binding, now), Ok(()));
        assert!(validate(&trust, &proof, &binding, now + 100).is_err());

        for different in [
            VerificationAdmission {
                repository_id: "other".into(),
                ..binding.clone()
            },
            VerificationAdmission {
                work_item_id: "WI-0002-test".into(),
                ..binding.clone()
            },
            VerificationAdmission {
                contract_digest: digest("other"),
                ..binding.clone()
            },
            VerificationAdmission {
                snapshot_digest: digest("other"),
                ..binding.clone()
            },
            VerificationAdmission {
                plan_digest: digest("other"),
                ..binding.clone()
            },
            VerificationAdmission {
                attempt_id: digest("other"),
                ..binding.clone()
            },
            VerificationAdmission {
                receipt_digest: digest("other"),
                ..binding.clone()
            },
            VerificationAdmission {
                action: "close".into(),
                ..binding.clone()
            },
        ] {
            assert!(validate(&trust, &proof, &different, now).is_err());
        }
        let altered = VerificationAttestation {
            caller: TaskAuthorizationCaller {
                actor: "other".into(),
                ..proof.caller.clone()
            },
            ..proof.clone()
        };
        assert_eq!(
            validate(&trust, &altered, &binding, now),
            Err("signature mismatch")
        );
        let unknown = VerificationTrust {
            issuer_key: [15; 32],
            ..trust.clone()
        };
        assert_eq!(
            validate(&unknown, &proof, &binding, now),
            Err("signature mismatch")
        );
        let mut older = list.clone();
        older.version = 1;
        let old_checkpoint = checkpoint(&mut older);
        let clean_verifier = VerificationTrust {
            revocation_checkpoint: old_checkpoint,
            revocations: older,
            ..trust.clone()
        };
        assert_eq!(
            validate(&clean_verifier, &proof, &binding, now),
            Err("missing, stale or untrusted revocation checkpoint")
        );
        list.revoked_attempts.push(binding.attempt_id.clone());
        trust.revocation_checkpoint = checkpoint(&mut list);
        assert_eq!(
            validate(&trust, &proof, &binding, now),
            Err("missing, stale or untrusted revocation checkpoint")
        );
        trust.revocations = list;
        assert_eq!(
            validate(&trust, &proof, &binding, now),
            Err("original verification admission revoked")
        );
    }
}

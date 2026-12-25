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
    assert!(validate(&trust, &proof, &binding, now - 101).is_err());
    let wrong_actor = VerificationAttestation {
        caller: TaskAuthorizationCaller {
            actor: "  ".into(),
            ..proof.caller.clone()
        },
        ..proof.clone()
    };
    assert_eq!(
        validate(&trust, &wrong_actor, &binding, now),
        Err("issuer, caller or verification binding mismatch")
    );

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
            observed_changed_paths: vec!["different.txt".into()],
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
    let mut list = trust.revocations.clone();
    list.revoked_attempts.clear();
    list.revoked_callers.push(proof.caller.actor.clone());
    trust.revocation_checkpoint = checkpoint(&mut list);
    trust.revocations = list;
    assert_eq!(
        validate(&trust, &proof, &binding, now),
        Err("original verification admission revoked")
    );
}

#[test]
fn immutable_attempt_requires_exact_success_receipt_digest_and_every_subject_field() {
    let directory = tempfile::tempdir().unwrap();
    let evidence = serde_json::json!({
        "repositoryId": "repo", "workItemId": "WI-0001-test",
        "contractDigest": "contract", "runtimeVersion": "2.0.1",
        "runtimeDigest": "runtime", "receipt": {"passed": true}
    });
    let mut original = evidence.clone();
    original["kind"] = serde_json::json!("verification_attempt");
    original["state"] = serde_json::json!("execution_completed");
    original["passed"] = serde_json::json!(true);
    let seal = |mut value: Value| {
        let digest = cockpit_protocol::digest_json(&value).unwrap();
        value["attemptId"] = serde_json::json!(digest);
        (value, digest)
    };
    let (attempt, supplied) = seal(original.clone());
    assert_eq!(
        exact_attempt(directory.path(), &evidence, &attempt).unwrap(),
        supplied
    );
    for field in [
        "repositoryId",
        "workItemId",
        "contractDigest",
        "runtimeVersion",
        "runtimeDigest",
        "receipt",
        "kind",
        "state",
        "passed",
    ] {
        let mut changed = original.clone();
        changed[field] = serde_json::json!("different");
        let (changed, _) = seal(changed);
        assert!(
            exact_attempt(directory.path(), &evidence, &changed).is_err(),
            "{field}"
        );
    }
    let mut changed = attempt;
    changed["attemptId"] = serde_json::json!(digest("different"));
    assert!(exact_attempt(directory.path(), &evidence, &changed).is_err());
}

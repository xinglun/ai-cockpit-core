use super::*;
use cockpit_protocol::{ENVIRONMENT_DRIFT_CAPABILITY, RuntimeCapabilityBinding};

fn sample(id: &str) -> CompositionScopeClaim {
    let digest = Digest::sha256_bytes(b"composition");
    CompositionScopeClaim {
        schema_version: 1,
        attempt_id: format!("attempt-{id}"),
        run_nonce: format!("nonce-{id}"),
        owner_work_item_id: id.into(),
        generation: 1,
        binding: CompositionBinding {
            schema_version: 1,
            repository_id: digest.clone(),
            binding_id: id.into(),
            target_branch: "sample".into(),
            target_sha: "11".repeat(20),
            participant_work_items: vec![id.into()],
            participant_heads: vec!["11".repeat(20)],
            contract_digests: vec![digest.clone()],
            verifier: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "2.0.0".into(),
                runtime_digest: digest,
                capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
            },
        },
        resources: vec![],
    }
}

#[test]
fn durable_armed_claim_isolates_only_conflicts_and_outlives_the_parent_lock() {
    let temp = tempfile::tempdir().unwrap();
    let root = Dir::open_ambient_dir(temp.path(), cap_std::ambient_authority()).unwrap();
    root.create_dir("active").unwrap();
    root.create_dir("locks").unwrap();
    let storage = ScopeStorage {
        active: root.open_dir("active").unwrap(),
        locks: root.open_dir("locks").unwrap(),
        display: temp.path().join("active"),
    };
    let running = sample("WI-A");
    let body = encode(&running).unwrap();
    storage
        .write(&claim_name(&running.attempt_id), &body)
        .unwrap();
    let owner = storage.attempt_lock(&running.attempt_id).unwrap().unwrap();
    assert!(storage.attempt_lock(&running.attempt_id).unwrap().is_none());
    assert!(!storage.may_have_released(&running).unwrap());
    storage
        .write(
            &armed_name(&running.attempt_id),
            Digest::sha256_bytes(&body).as_str().as_bytes(),
        )
        .unwrap();
    drop(owner);
    let recovered = storage.attempt_lock(&running.attempt_id).unwrap().unwrap();
    let persisted = storage.claims().unwrap().pop().unwrap();
    assert_eq!(persisted, running);
    assert!(storage.may_have_released(&persisted).unwrap());
    assert!(!may_reconcile_composition_scope!(true, true, false));
    let independent = sample("WI-C");
    assert!(independent.conflict(&persisted).is_none());
    let mut overlap = sample("WI-B");
    overlap.binding.participant_work_items.push("WI-A".into());
    assert_eq!(
        overlap.conflict(&persisted).as_deref(),
        Some("participant WI-A")
    );
    assert!(may_reconcile_composition_scope!(true, true, true));
    storage.remove(&persisted).unwrap();
    drop(recovered);
    assert!(storage.claims().unwrap().is_empty());
}

use super::*;
use cockpit_protocol::{ENVIRONMENT_DRIFT_CAPABILITY, RuntimeCapabilityBinding};

fn sample(id: &str) -> CompositionScopeClaim {
    let digest = Digest::sha256_bytes(b"composition");
    CompositionScopeClaim {
        schema_version: 1,
        attempt_id: format!("attempt-{id}"),
        run_nonce: format!("nonce-{id}"),
        owner_work_item_id: id.into(),
        owner_worktree: "fixture-path".into(),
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
    #[cfg(unix)]
    let inherited_descriptor = {
        let name = format!("{}.lock", key(&running.attempt_id));
        let display = storage.display.with_file_name("locks").join(&name);
        let independent = open_cap_existing_nofollow(&storage.locks, &name, &display).unwrap();
        assert!(matches!(
            independent.try_lock_shared(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        owner.0.try_clone().unwrap()
    };
    drop(owner);
    let recovered = storage
        .attempt_lock(&running.attempt_id)
        .unwrap()
        .expect("the previous scope owner relinquished the lock");
    #[cfg(unix)]
    drop(inherited_descriptor);
    let persisted = storage.claims().unwrap().pop().unwrap();
    assert_eq!(persisted, running);
    let may_have_released = storage.may_have_released(&persisted).unwrap();
    assert!(may_have_released);
    assert!(!may_reconcile_composition_scope!(
        true,
        may_have_released,
        false
    ));
    for (parent_absent, armed, exact_predecessor, expected) in [
        (false, false, false, false),
        (false, false, true, false),
        (false, true, false, false),
        (false, true, true, false),
        (true, false, false, false),
        (true, false, true, false),
        (true, true, false, false),
        (true, true, true, true),
    ] {
        assert_eq!(
            may_prepare_deferred_scope_successor!(parent_absent, armed, exact_predecessor),
            expected,
            "deferred successor: parent_absent={parent_absent}, armed={armed}, exact_predecessor={exact_predecessor}"
        );
    }
    for (retained_predecessor, successor_terminal, expected) in [
        (false, false, false),
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        assert_eq!(
            may_retire_deferred_scope_predecessor!(retained_predecessor, successor_terminal),
            expected,
            "deferred predecessor: retained_predecessor={retained_predecessor}, successor_terminal={successor_terminal}"
        );
    }
    let independent = sample("WI-C");
    assert!(independent.conflict(&persisted).is_none());
    let mut overlap = sample("WI-B");
    overlap.binding.participant_work_items.push("WI-A".into());
    assert_eq!(
        overlap.conflict(&persisted).as_deref(),
        Some("participant WI-A")
    );
    assert!(may_reconcile_composition_scope!(
        true,
        may_have_released,
        true
    ));
    storage.remove(&persisted).unwrap();
    drop(recovered);
    assert!(storage.claims().unwrap().is_empty());
}

#[test]
fn composition_conflict_uses_owner_outcome_and_distinguishes_wait_from_handoff() {
    let unknown = CoordinationError::RecoveryRequired("unknown deferred proof".into());
    assert!(crate::composition_scope_conflict_response(&unknown.into(), "WI-B").is_none());
    for human_action_required in [false, true] {
        let error = CoordinationError::CompositionScopeConflict {
            subject: "participant WI-A".into(),
            owning_work_item_id: "WI-A".into(),
            owning_attempt_id: "A-running-attempt".into(),
            owning_worktree: "owner/worktree with spaces".into(),
            deferred_retry_refusal: None,
            human_action_required,
        };
        let response = crate::composition_scope_conflict_response(&error.into(), "WI-B").unwrap();
        assert!(crate::composition_invocation_refused(&response));
        assert!(response.get("result").is_none());
        let status = &response["invocationStatus"];
        assert!(status.get("deferredRetryReason").is_none());
        assert_eq!(status["reason"], "composition_scope_conflict");
        assert_eq!(status["signal"], "red");
        assert_eq!(status["workItemId"], "WI-B");
        assert_eq!(status["owningWorkItemId"], "WI-A");
        assert_eq!(status["owningAttemptId"], "A-running-attempt");
        assert_eq!(status["humanActionRequired"], human_action_required);
        assert_eq!(status["automaticRetry"], false);
        assert_eq!(status["nextAction"], "inspect_owning_work_item_outcome");
        assert_eq!(
            status["outcomeCliArgs"],
            serde_json::json!([
                "work-item",
                "outcome",
                "--repo",
                "owner/worktree with spaces",
                "--id",
                "WI-A",
                "--json"
            ]),
        );
        assert_eq!(status["outcomeMcpRepo"], "owner/worktree with spaces");
        assert_eq!(status["outcomeMcpArguments"]["workItemId"], "WI-A");
        for language in ["en", "ja", "zh"] {
            assert!(
                status["guidance"][language]
                    .as_str()
                    .unwrap()
                    .contains("Outcome")
            );
        }
    }
}

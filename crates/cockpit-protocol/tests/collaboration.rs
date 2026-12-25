use cockpit_core::Digest;
use cockpit_protocol::{
    COLLABORATION_CAPABILITY, CollaborationDeclaration, CompositionBinding, ConsumedOutcome,
    Contract, CoordinationEvent, EnvironmentDriftRequest, IntegrationResponsibility, OutcomeStage,
    ProvidedOutcome, ResourceClaim, ResourceClaimMode, RuntimeCapabilityBinding,
    WorktreeRegistration,
};

fn digest(label: &str) -> Digest {
    Digest::sha256_bytes(label.as_bytes())
}

fn declaration() -> CollaborationDeclaration {
    CollaborationDeclaration {
        provided_outcomes: vec![ProvidedOutcome {
            outcome_id: "provider-api".into(),
            interface_contract: "api-v1".into(),
            behavior_contract: "returns stable values".into(),
            published_head: "0123456789012345678901234567890123456789".into(),
            stage: OutcomeStage::ComposableHead,
            evidence_refs: vec!["target/provider.json".into()],
        }],
        consumed_outcomes: vec![ConsumedOutcome {
            provider_work_item_id: "WI-PROVIDER".into(),
            outcome_id: "provider-api".into(),
            minimum_stage: OutcomeStage::InterfaceStable,
            verification_required: true,
        }],
        resource_claims: vec![ResourceClaim {
            resource_id: "crates/cockpit-protocol/src/lib.rs".into(),
            mode: ResourceClaimMode::Exclusive,
            serial: true,
        }],
        integration_responsibility: IntegrationResponsibility {
            responsible_work_item_id: "WI-INTEGRATION".into(),
            target_branch: "main".into(),
            composition_order: vec!["WI-PROVIDER".into(), "WI-CONSUMER".into()],
            rationale: "provider before consumer".into(),
        },
        composition_verification: cockpit_protocol::CompositionVerification {
            compatibility_constraints: vec!["api-v1".into()],
            required_scenarios: vec!["composition_premerge_failure".into()],
            reusable_nodes: vec!["workspace-format".into()],
        },
    }
}

fn runtime_binding() -> RuntimeCapabilityBinding {
    RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: "0.2.113".into(),
        runtime_digest: digest("candidate-runtime"),
        capability: COLLABORATION_CAPABILITY.into(),
    }
}

#[test]
fn collaboration_identities_round_trip_strictly() {
    let registration = WorktreeRegistration {
        schema_version: 1,
        repository_id: digest("repo"),
        work_item_id: "WI-CONSUMER".into(),
        contract_digest: digest("contract"),
        worktree_path: "/tmp/worktree".into(),
        branch: "codex/consumer".into(),
        head: "0123456789012345678901234567890123456789".into(),
        generation: 2,
        declaration: declaration(),
        runtime: runtime_binding(),
        environment: None,
    };
    let encoded = serde_json::to_value(&registration).expect("encode");
    let decoded: WorktreeRegistration = serde_json::from_value(encoded.clone()).expect("decode");
    assert_eq!(decoded, registration);
    let mut unknown = encoded;
    unknown["unknownField"] = serde_json::json!(true);
    assert!(serde_json::from_value::<WorktreeRegistration>(unknown).is_err());
}

#[test]
fn coordination_event_accepts_runtime_observed_environment_binding() {
    let event = serde_json::json!({
        "schemaVersion": 1,
        "eventId": "environment-drift-WI-PROVIDER-1-test",
        "repositoryId": digest("repo"),
        "workItemId": "WI-PROVIDER",
        "generation": 1,
        "kind": "execution_changed",
        "source": "runtime-observed-environment-drift",
        "evidenceRefs": [],
        "evidenceDigests": {},
        "outcomeIds": ["provider-api"],
        "environmentChange": {
            "schemaVersion": 1,
            "repositoryId": digest("repo"),
            "commonDirectoryId": digest("common-dir"),
            "providerGeneration": 1,
            "sequence": 1,
            "previousEventId": null,
            "previousEnvironmentDigest": digest("environment-before"),
            "currentEnvironmentDigest": digest("environment-after"),
            "observedInputs": ["process-environment", "repository-dependencies"],
            "affectedOutcomeIds": ["provider-api"],
            "eventId": "environment-drift-WI-PROVIDER-1-test"
        }
    });

    let parsed: CoordinationEvent = serde_json::from_value(event)
        .expect("coordination events must preserve the Runtime-observed environment binding");
    let encoded = serde_json::to_value(parsed).expect("encode typed event");
    assert_eq!(
        encoded["environmentChange"]["previousEnvironmentDigest"],
        serde_json::json!(digest("environment-before"))
    );
    assert_eq!(
        encoded["environmentChange"]["currentEnvironmentDigest"],
        serde_json::json!(digest("environment-after"))
    );
    assert_eq!(
        encoded["environmentChange"]["affectedOutcomeIds"],
        serde_json::json!(["provider-api"])
    );
}

#[test]
fn environment_drift_request_rejects_caller_supplied_environment_facts() {
    let request = serde_json::json!({
        "schemaVersion": 1,
        "workItemId": "WI-PROVIDER",
        "expectedGeneration": 1
    });
    let parsed: EnvironmentDriftRequest =
        serde_json::from_value(request.clone()).expect("strict drift request parses");
    parsed.validate().expect("valid request identity");

    let mut forged = request;
    forged["currentEnvironmentDigest"] = serde_json::json!(digest("caller-claim"));
    assert!(serde_json::from_value::<EnvironmentDriftRequest>(forged).is_err());
}

#[test]
fn composable_head_is_not_merged_target_and_old_contracts_remain_readable() {
    assert!(OutcomeStage::InterfaceStable.can_transition_to(OutcomeStage::ComposableHead));
    assert!(OutcomeStage::ComposableHead.can_transition_to(OutcomeStage::MergedTarget));
    assert!(!OutcomeStage::ComposableHead.satisfies(OutcomeStage::MergedTarget));
    assert!(OutcomeStage::ComposableHead.satisfies(OutcomeStage::InterfaceStable));

    let legacy = serde_json::json!({
        "protocolVersion": 1,
        "repositoryId": "sha256:repo",
        "intent": "legacy intent",
        "goal": "legacy goal",
        "scope": ["src/**"],
        "outOfScope": [],
        "risk": "normal",
        "authority": "authorized",
        "acceptanceCriteria": ["legacy acceptance"],
        "requiredEvidenceClasses": [],
        "baseRevision": "legacy-base",
        "projectProfileDigest": "sha256:profile",
        "repositorySnapshotDigest": "sha256:snapshot"
    });
    let contract: Contract = serde_json::from_value(legacy).expect("legacy contract");
    contract.validate().expect("legacy contract validates");
}

#[test]
fn mismatched_runtime_binding_is_rejected_before_collaboration() {
    let old = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: "0.2.105".into(),
        runtime_digest: digest("fixed-runtime"),
        capability: "lifecycle_v1".into(),
    };
    let error = old.validate_candidate().expect_err("old runtime rejected");
    assert!(error.to_string().contains("unsupported_runtime_capability"));
}

#[test]
fn composition_binding_round_trips_with_exact_participant_order() {
    let binding = CompositionBinding {
        schema_version: 1,
        repository_id: digest("repo"),
        binding_id: "composition-1".into(),
        target_branch: "main".into(),
        target_sha: "0123456789012345678901234567890123456789".into(),
        participant_work_items: vec!["WI-PROVIDER".into(), "WI-CONSUMER".into()],
        participant_heads: vec![
            "1111111111111111111111111111111111111111".into(),
            "2222222222222222222222222222222222222222".into(),
        ],
        contract_digests: vec![digest("provider-contract"), digest("consumer-contract")],
        verifier: runtime_binding(),
    };
    let encoded = serde_json::to_string(&binding).expect("encode");
    assert_eq!(
        serde_json::from_str::<CompositionBinding>(&encoded).unwrap(),
        binding
    );
}

#[test]
fn environment_drift_binding_copies_identity_without_granting_authority() {
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "0.2.105".into(),
        protocol_version: 1,
        runtime_digest: digest("fixture"),
    };
    let binding = RuntimeCapabilityBinding::environment_drift(&runtime);
    assert_eq!(binding.runtime_digest, runtime.runtime_digest);
    assert_eq!(binding.runtime_version, runtime.runtime_version);
    assert_eq!(
        binding.schema_version,
        cockpit_protocol::COLLABORATION_SCHEMA_VERSION
    );
    assert_eq!(
        binding.capability,
        cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY
    );
    assert!(binding.validate_candidate().is_err());
}

#[test]
fn runtime_capability_binding_rejects_noncanonical_wire_digest_without_changing_raw_decode() {
    use cockpit_protocol::RuntimeCapabilityError;
    let binding = runtime_binding();
    assert_eq!(binding.validate_candidate(), Ok(()));
    for malformed in [
        "",
        "not-a-digest",
        "sha256:short",
        "sha256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        let mut wire = serde_json::to_value(&binding).unwrap();
        wire["runtimeDigest"] = serde_json::json!(malformed);
        let decoded: RuntimeCapabilityBinding = serde_json::from_value(wire).unwrap();
        assert_eq!(decoded.runtime_digest.as_str(), malformed);
        assert_eq!(
            decoded.validate_candidate(),
            Err(RuntimeCapabilityError::IdentityMismatch)
        );
    }
    let mut malformed = binding;
    malformed.runtime_digest = serde_json::from_value(serde_json::json!("not-a-digest")).unwrap();
    malformed.schema_version = 2;
    assert_eq!(
        malformed.validate_candidate(),
        Err(RuntimeCapabilityError::UnsupportedSchema(2))
    );
    malformed.schema_version = 1;
    malformed.capability = "unsupported".into();
    assert_eq!(
        malformed.validate_candidate(),
        Err(RuntimeCapabilityError::UnsupportedCapability)
    );
    malformed.capability = COLLABORATION_CAPABILITY.into();
    malformed.runtime_version = "0.2.105".into();
    assert_eq!(
        malformed.validate_candidate(),
        Err(RuntimeCapabilityError::FixedLifecycleRuntime(
            "0.2.105".into()
        ))
    );
}

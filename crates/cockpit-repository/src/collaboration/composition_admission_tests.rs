use super::super::{
    CollaborationProjection, composition_admission_seed, composition_registration_matches,
};
use cockpit_core::Digest;
use cockpit_protocol::{
    CollaborationDeclaration, ConsumedOutcome, ENVIRONMENT_DRIFT_CAPABILITY,
    IntegrationResponsibility, OutcomeStage, RuntimeCapabilityBinding, WorktreeRegistration,
};

fn registration(consumed: &[(&str, &str)]) -> WorktreeRegistration {
    WorktreeRegistration {
        schema_version: 1,
        repository_id: Digest::sha256_bytes(b"repository"),
        work_item_id: "WI-B".into(),
        contract_digest: Digest::sha256_bytes(b"contract"),
        worktree_path: "/tmp/WI-B".into(),
        branch: "wi-b".into(),
        head: "head-1".into(),
        generation: 7,
        declaration: CollaborationDeclaration {
            consumed_outcomes: consumed
                .iter()
                .map(|(provider, outcome)| ConsumedOutcome {
                    provider_work_item_id: (*provider).into(),
                    outcome_id: (*outcome).into(),
                    minimum_stage: OutcomeStage::ComposableHead,
                    verification_required: true,
                })
                .collect(),
            integration_responsibility: IntegrationResponsibility {
                responsible_work_item_id: "WI-B".into(),
                target_branch: "main".into(),
                composition_order: Vec::new(),
                rationale: "test".into(),
            },
            ..CollaborationDeclaration::default()
        },
        runtime: RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: "2.0.0".into(),
            runtime_digest: Digest::sha256_bytes(b"runtime"),
            capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
        },
        environment: None,
    }
}

fn projection(registrations: Vec<WorktreeRegistration>) -> CollaborationProjection {
    CollaborationProjection {
        registrations,
        ..CollaborationProjection::default()
    }
}

#[test]
fn composition_seed_reads_one_fresh_projection_and_keeps_the_complete_outcome_set() {
    for consumed in [
        vec![],
        vec![("WI-A", "api")],
        vec![("WI-A", "api"), ("WI-C", "schema"), ("WI-A", "api")],
    ] {
        let registration = registration(&consumed);
        let expected = registration
            .declaration
            .consumed_outcomes
            .iter()
            .map(|item| (item.provider_work_item_id.clone(), item.outcome_id.clone()))
            .collect::<std::collections::BTreeSet<_>>();
        let mut reads = 0;
        let (action, snapshot, _) = composition_admission_seed("WI-B", 7, || {
            reads += 1;
            Ok(projection(vec![registration.clone()]))
        })
        .unwrap();

        assert_eq!(reads, 1);
        assert_eq!(snapshot, Some(registration));
        assert_eq!(action.outcomes.len(), expected.len());
        assert_eq!(
            action
                .outcomes
                .iter()
                .map(|item| { (item.provider_work_item_id.clone(), item.outcome_id.clone(),) })
                .collect::<std::collections::BTreeSet<_>>(),
            expected
        );
    }
}

#[test]
fn composition_seed_fails_closed_for_wrong_generation_duplicate_or_stale_registration() {
    let mut wrong_generation = registration(&[("WI-A", "api")]);
    wrong_generation.generation = 8;
    let mut stale = projection(vec![registration(&[("WI-A", "api")])]);
    stale
        .stale_head_registrations
        .insert("WI-B".into(), registration(&[("WI-A", "api")]));
    for projection in [projection(vec![wrong_generation]), stale] {
        let (action, _, _) = composition_admission_seed("WI-B", 7, || Ok(projection)).unwrap();
        assert!(action.outcomes.is_empty());
    }
    assert!(
        composition_admission_seed("WI-B", 7, || {
            Ok(projection(vec![registration(&[("WI-A", "api")]); 2]))
        })
        .is_err()
    );
}

#[test]
fn composition_snapshot_revalidation_rejects_any_registration_or_identity_drift() {
    let original = registration(&[("WI-A", "api")]);
    assert!(composition_registration_matches(
        Some(&original),
        &projection(vec![original.clone()]),
        "WI-B",
        7
    ));

    let mut changed_declaration = original.clone();
    changed_declaration
        .declaration
        .consumed_outcomes
        .push(ConsumedOutcome {
            provider_work_item_id: "WI-C".into(),
            outcome_id: "new".into(),
            minimum_stage: OutcomeStage::ComposableHead,
            verification_required: false,
        });
    let mut changed_identity = original.clone();
    changed_identity.head = "head-2".into();
    let mut changed_contract = original.clone();
    changed_contract.contract_digest = Digest::sha256_bytes(b"different contract");
    for current in [changed_declaration, changed_identity, changed_contract] {
        assert!(!composition_registration_matches(
            Some(&original),
            &projection(vec![current]),
            "WI-B",
            7
        ));
    }
    assert!(!composition_registration_matches(
        Some(&original),
        &projection(Vec::new()),
        "WI-B",
        7
    ));
    assert!(!composition_registration_matches(
        None,
        &projection(vec![original.clone()]),
        "WI-B",
        7
    ));
    assert!(!composition_registration_matches(
        Some(&original),
        &projection(vec![original.clone(), original.clone()]),
        "WI-B",
        7
    ));
    let mut stale = projection(vec![original.clone()]);
    stale
        .stale_head_registrations
        .insert("WI-B".into(), original.clone());
    assert!(!composition_registration_matches(
        Some(&original),
        &stale,
        "WI-B",
        7
    ));
}

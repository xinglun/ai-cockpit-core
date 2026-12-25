use cockpit_core::Digest;
use cockpit_protocol::{
    ReleaseEvidenceBinding, ReleaseMode, ReleasePlan, ReleasePlanEnvelope, ReleasePlanError,
    ReleasePublishTarget, ReleaseRequest, ReleaseRequestInput, ReleaseStage,
};

fn normal_request() -> ReleaseRequest {
    ReleaseRequest {
        source_release_evidence: None,
        schema_version: 1,
        repository_id: "repo-1".into(),
        work_item_id: Some("WI-967-release-plan-ssot".into()),
        source_work_item_id: None,
        mode: ReleaseMode::NormalRelease,
        publish_target: None,
        publish_selected_platform: false,
        head_revision: "head-sha".into(),
        source_revision: "source-sha".into(),
        base_revision: "base-sha".into(),
        contract_path: Some(".ai/work-items/active/WI-967-release-plan-ssot.contract.json".into()),
        contract_digest: Some(Digest::sha256_bytes(b"contract")),
        from_tag: Some("v0.2.104".into()),
        version: Some("0.2.105".into()),
        tag: Some("v0.2.105".into()),
        handoff_run_id: None,
        reuse_run_id: None,
        reuse_acceptance_run_id: None,
        source_contract_path: Some(
            ".ai/work-items/active/WI-967-release-plan-ssot.contract.json".into(),
        ),
        source_contract_digest: Some(Digest::sha256_bytes(b"contract")),
        recovery_evidence: Vec::new(),
        requested_stage: None,
    }
}

#[test]
fn normal_release_resolves_to_one_canonical_route() {
    let plan = ReleasePlan::resolve(normal_request()).expect("normal plan");
    assert_eq!(plan.mode(), ReleaseMode::NormalRelease);
    assert_eq!(
        plan.allowed_stages(),
        &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build,
            ReleaseStage::CandidateAcceptance,
            ReleaseStage::Publish,
            ReleaseStage::PublicAcceptance,
            ReleaseStage::Close,
        ]
    );

    let envelope = ReleasePlanEnvelope::new(plan).expect("envelope");
    envelope.verify().expect("digest is self-consistent");
    let encoded = serde_json::to_vec(&envelope).expect("JSON");
    let decoded: ReleasePlanEnvelope = serde_json::from_slice(&encoded).expect("roundtrip");
    assert_eq!(decoded, envelope);
}

#[test]
fn historical_recovery_requires_immutable_evidence_and_cannot_be_normal() {
    let mut request = normal_request();
    request.mode = ReleaseMode::HistoricalTagRecovery;
    request.recovery_evidence.clear();
    assert!(matches!(
        ReleasePlan::resolve(request),
        Err(ReleasePlanError::MissingRecoveryEvidence)
    ));

    let mut request = normal_request();
    request.mode = ReleaseMode::HistoricalTagRecovery;
    request.recovery_evidence = vec![ReleaseEvidenceBinding {
        class: "archived_recovery".into(),
        path: ".ai/decisions/recovery.json".into(),
        digest: Digest::sha256_bytes(b"recovery"),
    }];
    let plan = ReleasePlan::resolve(request).expect("historical recovery plan");
    assert_eq!(
        plan.allowed_stages(),
        &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Publish,
            ReleaseStage::PublicAcceptance,
            ReleaseStage::Close,
        ]
    );
}

#[test]
fn mode_specific_fields_are_rejected_instead_of_combined_flags() {
    let mut request = normal_request();
    request.mode = ReleaseMode::CloseOnly;
    request.recovery_evidence = vec![ReleaseEvidenceBinding {
        class: "archived_recovery".into(),
        path: ".ai/decisions/recovery.json".into(),
        digest: Digest::sha256_bytes(b"recovery"),
    }];
    request.reuse_acceptance_run_id = Some("123".into());
    assert!(matches!(
        ReleasePlan::resolve(request),
        Err(ReleasePlanError::ConflictingField(_))
    ));
}

#[test]
fn tampered_plan_digest_is_rejected_and_close_is_a_fixed_point() {
    let plan = ReleasePlan::resolve(normal_request()).expect("normal plan");
    assert_eq!(plan.next_stage(ReleaseStage::Close), None);

    let mut envelope = ReleasePlanEnvelope::new(plan).expect("envelope");
    envelope.plan.request.version = Some("0.2.999".into());
    assert!(matches!(
        envelope.verify(),
        Err(ReleasePlanError::PlanDigestMismatch)
    ));
}

#[test]
fn recovery_modes_bind_their_reusable_run_identity() {
    let mut post = normal_request();
    post.mode = ReleaseMode::PostReleaseAcceptance;
    assert!(matches!(
        ReleasePlan::resolve(post.clone()),
        Err(ReleasePlanError::MissingField("reuse_run_id"))
    ));
    post.reuse_run_id = Some("123".into());
    let post_plan = ReleasePlan::resolve(post).expect("post-release plan");
    assert_eq!(post_plan.mode(), ReleaseMode::PostReleaseAcceptance);

    let mut close = normal_request();
    close.mode = ReleaseMode::CloseOnly;
    assert!(matches!(
        ReleasePlan::resolve(close.clone()),
        Err(ReleasePlanError::MissingField("reuse_acceptance_run_id"))
    ));
    close.reuse_acceptance_run_id = Some("456".into());
    let close_plan = ReleasePlan::resolve(close).expect("close-only plan");
    assert_eq!(
        close_plan.allowed_stages(),
        &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Close
        ]
    );
}

#[test]
fn plan_generation_is_deterministic_for_the_same_request() {
    let first = ReleasePlanEnvelope::new(ReleasePlan::resolve(normal_request()).unwrap()).unwrap();
    let second = ReleasePlanEnvelope::new(ReleasePlan::resolve(normal_request()).unwrap()).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.plan_digest, second.plan_digest);
}

#[test]
fn raw_dispatch_flags_are_resolved_once_into_disjoint_modes() {
    let input = ReleaseRequestInput {
        source_release_evidence: None,
        schema_version: 1,
        repository_id: "repo-1".into(),
        event: "workflow_dispatch".into(),
        head_revision: "head-sha".into(),
        base_revision: "base-sha".into(),
        source_revision: "source-sha".into(),
        version: Some("0.2.105".into()),
        from_tag: Some("v0.2.104".into()),
        to_tag: Some("v0.2.105".into()),
        publish_existing_tag: true,
        publish_candidate: false,
        publish_target: None,
        publish_selected_platform: false,
        post_release_acceptance: false,
        close_only: false,
        work_item_id: Some("WI-967-release-plan-ssot".into()),
        source_work_item_id: None,
        contract_path: None,
        contract_digest: None,
        source_contract_path: None,
        source_contract_digest: None,
        recovery_evidence: vec![ReleaseEvidenceBinding {
            class: "archived_recovery".into(),
            path: ".ai/decisions/recovery.json".into(),
            digest: Digest::sha256_bytes(b"recovery"),
        }],
        reuse_run_id: Some("123".into()),
        reuse_acceptance_run_id: None,
        handoff_run_id: None,
        requested_mode: None,
    };
    let plan = ReleasePlan::resolve_input(input).expect("historical mode");
    assert_eq!(plan.mode(), ReleaseMode::HistoricalTagRecovery);

    let independent = ReleaseRequestInput {
        source_release_evidence: None,
        schema_version: 1,
        repository_id: "repo-1".into(),
        event: "workflow_dispatch".into(),
        head_revision: "head-sha".into(),
        base_revision: "base-sha".into(),
        source_revision: "source-sha".into(),
        version: Some("0.2.105".into()),
        from_tag: Some("v0.2.104".into()),
        to_tag: Some("v0.2.105".into()),
        publish_existing_tag: false,
        publish_candidate: false,
        publish_target: None,
        publish_selected_platform: false,
        post_release_acceptance: false,
        close_only: false,
        work_item_id: None,
        source_work_item_id: None,
        contract_path: None,
        contract_digest: None,
        source_contract_path: None,
        source_contract_digest: None,
        recovery_evidence: Vec::new(),
        reuse_run_id: None,
        reuse_acceptance_run_id: None,
        handoff_run_id: Some("456".into()),
        requested_mode: None,
    };
    assert_eq!(
        ReleasePlan::resolve_input(independent.clone())
            .unwrap()
            .mode(),
        ReleaseMode::IndependentPublicAcceptance
    );

    let normal = ReleaseRequestInput {
        source_release_evidence: None,
        publish_existing_tag: false,
        publish_candidate: true,
        post_release_acceptance: false,
        close_only: false,
        work_item_id: Some("WI-967-release-plan-ssot".into()),
        contract_path: Some(".ai/work-items/active/WI-967-release-plan-ssot.contract.json".into()),
        contract_digest: Some(Digest::sha256_bytes(b"contract")),
        source_contract_path: None,
        source_contract_digest: None,
        source_work_item_id: None,
        recovery_evidence: Vec::new(),
        handoff_run_id: None,
        reuse_run_id: None,
        reuse_acceptance_run_id: None,
        requested_mode: None,
        ..independent
    };
    assert_eq!(
        ReleasePlan::resolve_input(normal).unwrap().mode(),
        ReleaseMode::NormalRelease
    );
}

#[test]
fn selected_plan_binds_target_and_cannot_authorize_publish_or_reuse() {
    let mut request = normal_request();
    request.publish_target = Some(ReleasePublishTarget::X86_64AppleDarwin);
    let plan = ReleasePlan::resolve(request.clone()).unwrap();
    assert_eq!(
        plan.allowed_stages(),
        &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build,
            ReleaseStage::CandidateAcceptance
        ]
    );
    let envelope = ReleasePlanEnvelope::new(plan).unwrap();
    envelope.verify().unwrap();
    let mut tampered = envelope;
    tampered.plan.request.publish_target = Some(ReleasePublishTarget::Aarch64AppleDarwin);
    assert_eq!(tampered.verify(), Err(ReleasePlanError::PlanDigestMismatch));

    for (mode, reuse) in [
        (ReleaseMode::HistoricalTagRecovery, None),
        (ReleaseMode::NormalRelease, Some("123")),
    ] {
        let mut rejected = request.clone();
        rejected.mode = mode;
        rejected.reuse_run_id = reuse.map(str::to_owned);
        assert!(matches!(
            ReleasePlan::resolve(rejected),
            Err(ReleasePlanError::ConflictingField(_))
        ));
    }
}

#[test]
fn selected_intel_publication_requires_explicit_intent_and_an_earlier_stable_tag() {
    let mut request = normal_request();
    request.publish_target = Some(ReleasePublishTarget::X86_64AppleDarwin);
    let candidate = ReleasePlan::resolve(request.clone()).unwrap();
    assert!(!candidate.allowed_stages.contains(&ReleaseStage::Publish));
    assert!(
        serde_json::to_value(&request)
            .unwrap()
            .get("publishSelectedPlatform")
            .is_none()
    );

    request.publish_selected_platform = true;
    let publishable = ReleasePlan::resolve(request.clone()).unwrap();
    for stage in [
        ReleaseStage::Publish,
        ReleaseStage::PublicAcceptance,
        ReleaseStage::Close,
    ] {
        assert!(publishable.allowed_stages.contains(&stage));
    }
    for from in [
        None,
        Some("v0.2.105"),
        Some("v0.2.106"),
        Some("v0.2.104-rc.1"),
        Some("v00.2.104"),
    ] {
        let mut invalid = request.clone();
        invalid.from_tag = from.map(str::to_owned);
        assert!(ReleasePlan::resolve(invalid).is_err());
    }
    let mut mismatched = request.clone();
    mismatched.version = Some("0.2.106".into());
    assert!(ReleasePlan::resolve(mismatched).is_err());
    request.publish_target = Some(ReleasePublishTarget::X86_64UnknownLinuxGnu);
    assert!(ReleasePlan::resolve(request).is_err());
}

struct ScopedAuthority<'a>(Option<cockpit_protocol::release_plan::ScopedPublicationBinding<'a>>);

impl cockpit_protocol::release_plan::ScopedPublicationAuthority for ScopedAuthority<'_> {
    fn verified_publication(
        &self,
    ) -> Option<cockpit_protocol::release_plan::ScopedPublicationBinding<'_>> {
        self.0
    }
}

#[test]
fn scoped_publication_preflight_binds_authority_without_promoting_the_arm_plan() {
    use cockpit_protocol::release_plan::{
        ScopedPublicationAttempt, ScopedPublicationBinding,
        ScopedPublicationPreflightError as Error,
    };
    use std::num::NonZeroU64;

    let mut request = normal_request();
    request.publish_target = Some(ReleasePublishTarget::Aarch64AppleDarwin);
    let arm = ReleasePlanEnvelope::new(ReleasePlan::resolve(request.clone()).unwrap()).unwrap();
    let number = |value| NonZeroU64::new(value).unwrap();
    let attempt = ScopedPublicationAttempt {
        run_id: number(21),
        run_attempt: number(2),
    };
    let scope = ScopedPublicationBinding {
        repository_id: "repo-1",
        workflow_head: "head-sha",
        source_revision: "source-sha",
        target: ReleasePublishTarget::Aarch64AppleDarwin,
        tag: "v0.2.105",
        predecessor: "v0.2.104",
        plan_digest: &arm.plan_digest,
        attempt,
    };
    assert_eq!(
        arm.bind_scoped_publication_authorization(attempt, None)
            .unwrap_err(),
        Error::AuthorizationUnavailable
    );
    assert_eq!(
        arm.bind_scoped_publication_authorization(attempt, Some(&ScopedAuthority(None)))
            .unwrap_err(),
        Error::AuthorizationUnavailable
    );

    let other_digest = Digest::sha256_bytes(b"another approved plan");
    for wrong in [
        ScopedPublicationBinding {
            repository_id: "other-repository",
            ..scope
        },
        ScopedPublicationBinding {
            workflow_head: "other-workflow-head",
            ..scope
        },
        ScopedPublicationBinding {
            source_revision: "other-source",
            ..scope
        },
        ScopedPublicationBinding {
            target: ReleasePublishTarget::X86_64AppleDarwin,
            ..scope
        },
        ScopedPublicationBinding {
            tag: "v0.2.106",
            ..scope
        },
        ScopedPublicationBinding {
            predecessor: "v0.2.103",
            ..scope
        },
        ScopedPublicationBinding {
            plan_digest: &other_digest,
            ..scope
        },
        ScopedPublicationBinding {
            attempt: ScopedPublicationAttempt {
                run_id: number(22),
                ..attempt
            },
            ..scope
        },
        ScopedPublicationBinding {
            attempt: ScopedPublicationAttempt {
                run_attempt: number(1),
                ..attempt
            },
            ..scope
        },
    ] {
        let authority = ScopedAuthority(Some(wrong));
        assert_eq!(
            arm.bind_scoped_publication_authorization(attempt, Some(&authority))
                .unwrap_err(),
            Error::AuthorizationMismatch
        );
    }
    let authority = ScopedAuthority(Some(scope));
    let verified = arm
        .bind_scoped_publication_authorization(attempt, Some(&authority))
        .unwrap();
    assert_eq!(verified.binding(), scope);
    assert!(!arm.plan.allowed_stages.contains(&ReleaseStage::Publish));
    request.publish_selected_platform = true;
    assert!(ReleasePlan::resolve(request.clone()).is_err());

    let mut changed = arm.clone();
    changed.plan.request.tag = Some("v0.2.106".into());
    assert_eq!(
        changed
            .bind_scoped_publication_authorization(attempt, Some(&authority))
            .unwrap_err(),
        Error::InvalidPlan(ReleasePlanError::PlanDigestMismatch)
    );

    request.publish_target = Some(ReleasePublishTarget::X86_64AppleDarwin);
    let intel = ReleasePlanEnvelope::new(ReleasePlan::resolve(request).unwrap()).unwrap();
    let intel_scope = ScopedPublicationBinding {
        target: ReleasePublishTarget::X86_64AppleDarwin,
        plan_digest: &intel.plan_digest,
        ..scope
    };
    assert_eq!(
        intel
            .bind_scoped_publication_authorization(attempt, Some(&authority))
            .unwrap_err(),
        Error::AuthorizationMismatch
    );
    assert_eq!(
        intel
            .bind_scoped_publication_authorization(
                attempt,
                Some(&ScopedAuthority(Some(intel_scope)))
            )
            .unwrap()
            .binding(),
        intel_scope
    );
}

fn clean_source_request() -> ReleaseRequest {
    use cockpit_protocol::source_release::{SourceReleaseEvidence, SourceReleaseTarget};
    use std::num::NonZeroU64;

    let mut request = normal_request();
    request.mode = ReleaseMode::SourceOnlyRelease;
    request.work_item_id = None;
    request.contract_path = None;
    request.contract_digest = None;
    request.source_contract_path = None;
    request.source_contract_digest = None;
    request.repository_id = "101".into();
    request.source_revision = "a".repeat(40);
    request.head_revision = request.source_revision.clone();
    request.base_revision = "b".repeat(40);
    request.source_release_evidence = Some(SourceReleaseEvidence {
        target: SourceReleaseTarget {
            repository_id: NonZeroU64::new(101).unwrap(),
            default_branch: "main".into(),
            source_revision: request.source_revision.clone(),
            source_tree: "c".repeat(40),
            pull_request: NonZeroU64::new(2).unwrap(),
            required_workflow: NonZeroU64::new(3).unwrap(),
        },
        base_revision: request.base_revision.clone(),
        reviewed_revision: "d".repeat(40),
        tested_revision: "e".repeat(40),
        required_ci_run: NonZeroU64::new(4).unwrap(),
        branch_binding: None,
    });
    request
}

#[test]
fn clean_source_plan_digests_public_evidence_and_preserves_public_acceptance() {
    let request = clean_source_request();
    let plan = ReleasePlan::resolve(request).unwrap();
    assert_eq!(plan.mode(), ReleaseMode::SourceOnlyRelease);
    assert_eq!(
        plan.allowed_stages(),
        &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build,
            ReleaseStage::CandidateAcceptance,
            ReleaseStage::Publish,
            ReleaseStage::PublicAcceptance,
        ]
    );
    let mut envelope = ReleasePlanEnvelope::new(plan).unwrap();
    envelope.verify().unwrap();
    envelope
        .plan
        .request
        .source_release_evidence
        .as_mut()
        .unwrap()
        .target
        .source_tree = "f".repeat(40);
    assert!(envelope.verify().is_err());
}

#[test]
fn clean_source_plan_refuses_missing_or_conflicting_governance_modes() {
    let mut request = clean_source_request();
    request.source_release_evidence = None;
    assert_eq!(
        ReleasePlan::resolve(request),
        Err(ReleasePlanError::MissingField("source_release_evidence"))
    );

    let mut request = clean_source_request();
    request.base_revision = "f".repeat(40);
    assert!(ReleasePlan::resolve(request).is_err());

    let mut request = clean_source_request();
    request.work_item_id = normal_request().work_item_id;
    assert!(ReleasePlan::resolve(request).is_err());

    let mut request = normal_request();
    request.source_release_evidence = clean_source_request().source_release_evidence;
    assert!(ReleasePlan::resolve(request).is_err());
}

#[test]
fn source_only_preview_can_build_but_cannot_request_publication() {
    let mut request = clean_source_request();
    request.mode = ReleaseMode::SourceOnlyPreview;
    let plan = ReleasePlan::resolve(request.clone()).unwrap();
    assert_eq!(
        plan.allowed_stages(),
        &[
            ReleaseStage::Resolve,
            ReleaseStage::Preflight,
            ReleaseStage::Build
        ]
    );
    request.requested_stage = Some(ReleaseStage::Publish);
    assert_eq!(
        ReleasePlan::resolve(request),
        Err(ReleasePlanError::RequestedStageNotAllowed)
    );
}

fn independent_release_branch_request() -> serde_json::Value {
    let mut request = serde_json::to_value(clean_source_request()).unwrap();
    request["sourceRevision"] = serde_json::json!("f".repeat(40));
    request["headRevision"] = request["sourceRevision"].clone();
    request["baseRevision"] = request["sourceReleaseEvidence"]["target"]["sourceRevision"].clone();
    request["sourceReleaseEvidence"]["branchBinding"] = serde_json::json!({
        "branch": "release/v0.2.105",
        "candidateRevision": "f".repeat(40),
        "candidateTree": "1".repeat(40),
        "workflowRevision": "f".repeat(40),
        "manifestDigest": Digest::sha256_bytes(b"release-manifest"),
        "runId": 21,
        "runAttempt": 1,
        "actor": "release-owner",
    });
    request
}

#[test]
fn independent_release_branch_retains_accepted_main_as_anchor_not_candidate_ci() {
    let request: ReleaseRequest =
        serde_json::from_value(independent_release_branch_request()).unwrap();
    let plan = ReleasePlan::resolve(request).unwrap();
    let envelope = ReleasePlanEnvelope::new(plan).unwrap();
    envelope.verify().unwrap();
    let request = &envelope.plan.request;
    assert_eq!(request.mode, ReleaseMode::SourceOnlyRelease);
    assert_eq!(request.source_revision, "f".repeat(40));
    assert_eq!(request.base_revision, "a".repeat(40));
    let evidence = request.source_release_evidence.as_ref().unwrap();
    assert_eq!(evidence.target.source_revision, "a".repeat(40));
    assert_eq!(evidence.required_ci_run.get(), 4);
    assert!(
        envelope
            .plan
            .allowed_stages()
            .contains(&ReleaseStage::Publish)
    );
}

#[test]
fn independent_release_branch_refuses_wrong_source_anchor_or_dispatch_identity() {
    let valid = independent_release_branch_request();
    for (field, value) in [
        ("branch", serde_json::json!("main")),
        ("candidateRevision", serde_json::json!("8".repeat(40))),
        ("candidateTree", serde_json::json!("0".repeat(40))),
        ("workflowRevision", serde_json::json!("9".repeat(40))),
        ("runId", serde_json::json!(0)),
        ("runAttempt", serde_json::json!(0)),
        ("runAttempt", serde_json::json!(2)),
        ("manifestDigest", serde_json::json!("bad")),
        ("actor", serde_json::json!("")),
    ] {
        let mut request = valid.clone();
        request["sourceReleaseEvidence"]["branchBinding"][field] = value;
        if let Ok(request) = serde_json::from_value::<ReleaseRequest>(request) {
            assert!(ReleasePlan::resolve(request).is_err(), "{field}");
        }
    }
    let mut request = valid.clone();
    request["baseRevision"] = serde_json::json!("b".repeat(40));
    assert!(ReleasePlan::resolve(serde_json::from_value(request).unwrap()).is_err());
    let mut request = valid;
    request["mode"] = serde_json::json!("source_only_preview");
    assert!(ReleasePlan::resolve(serde_json::from_value(request).unwrap()).is_err());
}

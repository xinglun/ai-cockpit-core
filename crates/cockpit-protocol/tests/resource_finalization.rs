use cockpit_core::Digest;
use cockpit_protocol::{
    Contract, FinalizationActionId, FinalizationActionProjection, FinalizationAuthorization,
    FinalizationError, FinalizationErrorCode, FinalizationObservationState, FinalizationSafety,
    HistoricalFinalization, HistoricalFinalizationKind, OutcomeFinalizationProjection,
    RESOURCE_FINALIZATION_CODE_AMBIGUOUS_STATE, RESOURCE_FINALIZATION_CODE_DIRTY_WORKTREE,
    RESOURCE_FINALIZATION_CODE_PROTECTED_BRANCH, RESOURCE_FINALIZATION_CODE_UNMERGED_PULL_REQUEST,
    ResourceFinalizationBranchIdentity, ResourceFinalizationBranchState,
    ResourceFinalizationContext, ResourceFinalizationDisposition, ResourceFinalizationError,
    ResourceFinalizationPullRequestIdentity, ResourceFinalizationPullRequestState,
    ResourceFinalizationReceipt, ResourceFinalizationResult, ResourceFinalizationState,
    ResourceFinalizationTransitionReceipt, ResourceFinalizationWorktreeIdentity,
    ResourceFinalizationWorktreeState, validate_resource_finalization_context,
    validate_resource_finalization_receipt, validate_resource_finalization_receipt_for,
    validate_resource_finalization_replay, validate_resource_finalization_transition,
};

const REPOSITORY_ID: &str =
    "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const WORK_ITEM_ID: &str = "WI-158-resource-finalization-protocol";

fn receipt() -> ResourceFinalizationReceipt {
    ResourceFinalizationReceipt {
        schema_version: 1,
        receipt_id: "receipt-1".into(),
        operation_id: "operation-1".into(),
        repository_id: REPOSITORY_ID.into(),
        work_item_id: WORK_ITEM_ID.into(),
        runtime_version: "0.2.17".into(),
        runtime_digest: Digest::sha256_bytes(b"runtime"),
        provider: "github".into(),
        pull_request: ResourceFinalizationPullRequestIdentity {
            number: 158,
            url: "https://github.example/acme/project/pull/158".into(),
            head_revision: "head-158".into(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            base_revision: "base-785112b".into(),
            merge_commit: Some("merge-158".into()),
        },
        branch: ResourceFinalizationBranchIdentity {
            name: "codex/wi-158-resource-finalization-protocol".into(),
            remote: "origin".into(),
            head_revision: "head-158".into(),
        },
        worktree: ResourceFinalizationWorktreeIdentity {
            worktree_id: "worktree-158".into(),
            path: "/private/tmp/ai-cockpit-wi158-resource-finalization-protocol".into(),
            branch: "codex/wi-158-resource-finalization-protocol".into(),
            head_revision: "head-158".into(),
        },
        before: ResourceFinalizationState {
            pull_request: ResourceFinalizationPullRequestState::Merged,
            branch: ResourceFinalizationBranchState::Present,
            worktree: ResourceFinalizationWorktreeState::Clean,
        },
        after: ResourceFinalizationState {
            pull_request: ResourceFinalizationPullRequestState::Merged,
            branch: ResourceFinalizationBranchState::Deleted,
            worktree: ResourceFinalizationWorktreeState::Removed,
        },
        result: ResourceFinalizationResult {
            disposition: ResourceFinalizationDisposition::Deleted,
            failure_codes: vec![],
            unknown_codes: vec![],
        },
        actor: "human:maintainer".into(),
        authority_source: "repository-policy:merge-cleanup".into(),
        reason: "reviewed merge and exact resource cleanup".into(),
        timestamp: "2026-08-23T00:00:00Z".into(),
        contract_digest: Some(Digest::sha256_bytes(b"contract")),
        contract_base_revision: None,
        resource_context: Some(ResourceFinalizationContext {
            branch: "codex/wi-158-resource-finalization-protocol".into(),
            worktree: "/private/tmp/ai-cockpit-wi158-resource-finalization-protocol".into(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.example/acme/project/pull/158".into(),
        }),
        historical: None,
        post_merge_sync: None,
    }
}

fn typed_action(id: FinalizationActionId) -> FinalizationActionProjection {
    FinalizationActionProjection {
        id,
        authorization: FinalizationAuthorization::None,
        safety: FinalizationSafety::ObserveOnly,
        argv: None,
        evidence_refs: vec![],
    }
}

fn typed_projection(
    state: FinalizationObservationState,
    error: Option<FinalizationError>,
    disposition: Option<ResourceFinalizationDisposition>,
    action: FinalizationActionProjection,
    reliable: bool,
) -> OutcomeFinalizationProjection {
    OutcomeFinalizationProjection {
        state: "legacy_state".into(),
        error_code: error.as_ref().map(|_| "legacy_error".into()),
        disposition: disposition
            .as_ref()
            .map(|value| match value {
                ResourceFinalizationDisposition::Deleted => "deleted",
                ResourceFinalizationDisposition::Abandoned => "abandoned",
                ResourceFinalizationDisposition::Retained => "retained",
                ResourceFinalizationDisposition::Blocked => "blocked",
                ResourceFinalizationDisposition::Unknown => "unknown",
            })
            .map(str::to_owned),
        action: "legacy_action".into(),
        reliable,
        observation_state: Some(state),
        error,
        next_action: Some(action),
        cleanup: None,
    }
}

#[test]
fn typed_finalization_states_cover_all_observation_outcomes() {
    let cases = [
        (
            FinalizationObservationState::NotRequired,
            FinalizationActionId::RecordCloseDecision,
        ),
        (
            FinalizationObservationState::NotObserved,
            FinalizationActionId::InspectCurrentObservation,
        ),
        (
            FinalizationObservationState::ReceiptMissing,
            FinalizationActionId::RecordFinalizationReceipt,
        ),
        (
            FinalizationObservationState::RecordCorrupt,
            FinalizationActionId::InspectRecoveryConditions,
        ),
        (
            FinalizationObservationState::IdentityMismatch,
            FinalizationActionId::InspectRecoveryConditions,
        ),
        (
            FinalizationObservationState::CleanupPending,
            FinalizationActionId::CleanupExternalResource,
        ),
        (
            FinalizationObservationState::Verified,
            FinalizationActionId::RecordCloseDecision,
        ),
        (
            FinalizationObservationState::VerifiedRetained,
            FinalizationActionId::PreserveHistoricalEvidence,
        ),
        (
            FinalizationObservationState::VerifiedDeleted,
            FinalizationActionId::RecordCloseDecision,
        ),
        (
            FinalizationObservationState::VerifiedAbandoned,
            FinalizationActionId::RecordCloseDecision,
        ),
        (
            FinalizationObservationState::HistoricalVerified,
            FinalizationActionId::PreserveHistoricalEvidence,
        ),
        (
            FinalizationObservationState::Unknown,
            FinalizationActionId::StopAndPreserveEvidence,
        ),
    ];

    for (state, action) in cases {
        let projection = typed_projection(state, None, None, typed_action(action), false);
        let value = serde_json::to_value(&projection).unwrap();
        let parsed: OutcomeFinalizationProjection = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.observation_state, Some(state));
        assert_eq!(
            parsed.next_action.as_ref().map(|value| &value.id),
            Some(&action)
        );
    }
}

#[test]
fn typed_finalization_dispositions_cover_retained_deleted_abandoned_and_non_terminal_results() {
    for (disposition, action) in [
        (
            ResourceFinalizationDisposition::Retained,
            FinalizationActionId::CleanupExternalResource,
        ),
        (
            ResourceFinalizationDisposition::Deleted,
            FinalizationActionId::RecordCloseDecision,
        ),
        (
            ResourceFinalizationDisposition::Abandoned,
            FinalizationActionId::RecordCloseDecision,
        ),
        (
            ResourceFinalizationDisposition::Blocked,
            FinalizationActionId::InspectRecoveryConditions,
        ),
        (
            ResourceFinalizationDisposition::Unknown,
            FinalizationActionId::StopAndPreserveEvidence,
        ),
    ] {
        let projection = typed_projection(
            FinalizationObservationState::Verified,
            None,
            Some(disposition.clone()),
            typed_action(action),
            true,
        );
        assert_eq!(
            projection.disposition.as_deref(),
            Some(format!("{:?}", disposition).to_lowercase().as_str())
        );
        assert_eq!(projection.next_action.as_ref().unwrap().id, action);
    }
}

#[test]
fn resource_finalization_errors_expose_stable_typed_codes_without_display_matching() {
    let cases = [
        (
            ResourceFinalizationError::UnsupportedSchema,
            FinalizationErrorCode::UnsupportedSchema,
        ),
        (
            ResourceFinalizationError::EmptyField("provider"),
            FinalizationErrorCode::EmptyField,
        ),
        (
            ResourceFinalizationError::InvalidDigest("runtimeDigest"),
            FinalizationErrorCode::InvalidDigest,
        ),
        (
            ResourceFinalizationError::InvalidCode("dirty_worktree".into()),
            FinalizationErrorCode::InvalidCode,
        ),
        (
            ResourceFinalizationError::IdentityMismatch("repositoryId"),
            FinalizationErrorCode::IdentityMismatch,
        ),
        (
            ResourceFinalizationError::InvalidState("state"),
            FinalizationErrorCode::InvalidState,
        ),
        (
            ResourceFinalizationError::InvalidDisposition("disposition"),
            FinalizationErrorCode::InvalidDisposition,
        ),
        (
            ResourceFinalizationError::ReplayMismatch("digest"),
            FinalizationErrorCode::ReplayMismatch,
        ),
    ];

    for (error, expected) in cases {
        let typed = FinalizationError::from_resource_error(&error);
        assert_eq!(typed.code, expected);
        assert!(typed.diagnostic.is_some());
        assert_eq!(error.finalization_error_code(), expected);
    }
}

#[test]
fn legacy_finalization_projection_json_remains_readable_without_typed_fields() {
    let legacy = serde_json::json!({
        "state": "receipt_missing",
        "errorCode": "receipt_missing",
        "disposition": null,
        "action": "inspect_resources_and_record_receipt",
        "reliable": false
    });

    let projection: OutcomeFinalizationProjection = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(projection.observation_state, None);
    assert_eq!(projection.error, None);
    assert_eq!(projection.next_action, None);
    assert_eq!(
        serde_json::to_value(projection).unwrap(),
        serde_json::json!({
            "state": "receipt_missing",
            "errorCode": "receipt_missing",
            "action": "inspect_resources_and_record_receipt",
            "reliable": false
        })
    );
}

#[test]
fn typed_finalization_projection_is_additive_and_round_trips_with_legacy_fields() {
    let projection = typed_projection(
        FinalizationObservationState::ReceiptMissing,
        Some(FinalizationError {
            code: FinalizationErrorCode::ReceiptMissing,
            diagnostic: Some("human diagnostic is not a classifier input".into()),
        }),
        None,
        FinalizationActionProjection {
            id: FinalizationActionId::RecordFinalizationReceipt,
            authorization: FinalizationAuthorization::HumanRequired,
            safety: FinalizationSafety::RepositoryRecordOnly,
            argv: Some(vec![
                "ai-cockpit".into(),
                "work-item".into(),
                "finalize".into(),
            ]),
            evidence_refs: vec![".ai/decisions/example.finalize.json".into()],
        },
        false,
    );

    let value = serde_json::to_value(&projection).unwrap();
    assert_eq!(value["state"], "legacy_state");
    assert_eq!(value["action"], "legacy_action");
    assert_eq!(value["observationState"], "receipt_missing");
    assert_eq!(value["error"]["code"], "receipt_missing");
    assert_eq!(value["nextAction"]["id"], "record_finalization_receipt");
    assert_eq!(value["nextAction"]["authorization"], "human_required");
    assert_eq!(value["nextAction"]["safety"], "repository_record_only");

    let parsed: OutcomeFinalizationProjection = serde_json::from_value(value).unwrap();
    assert_eq!(parsed, projection);
}

#[test]
fn typed_finalization_error_and_action_identifiers_round_trip_exhaustively() {
    let error_codes = [
        FinalizationErrorCode::ContractMissing,
        FinalizationErrorCode::ContractInvalid,
        FinalizationErrorCode::ReceiptMissing,
        FinalizationErrorCode::ReceiptUnreadable,
        FinalizationErrorCode::RecordCorrupt,
        FinalizationErrorCode::UnsupportedSchema,
        FinalizationErrorCode::EmptyField,
        FinalizationErrorCode::InvalidDigest,
        FinalizationErrorCode::InvalidCode,
        FinalizationErrorCode::IdentityMismatch,
        FinalizationErrorCode::InvalidState,
        FinalizationErrorCode::InvalidDisposition,
        FinalizationErrorCode::ReplayMismatch,
        FinalizationErrorCode::TransitionForked,
        FinalizationErrorCode::TransitionStale,
        FinalizationErrorCode::CleanupPending,
        FinalizationErrorCode::RuntimeMismatch,
        FinalizationErrorCode::BaseMismatch,
        FinalizationErrorCode::HistoricalRecoveryRequired,
        FinalizationErrorCode::ObservationUnavailable,
        FinalizationErrorCode::Unknown,
    ];
    for code in error_codes {
        let value = serde_json::to_value(FinalizationError {
            code,
            diagnostic: None,
        })
        .unwrap();
        let parsed: FinalizationError = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.code, code);
    }

    let action_ids = [
        FinalizationActionId::InspectCurrentObservation,
        FinalizationActionId::RecordFinalizationReceipt,
        FinalizationActionId::VerifyFinalizationReceipt,
        FinalizationActionId::InspectRecoveryConditions,
        FinalizationActionId::RecordHistoricalRecovery,
        FinalizationActionId::CleanupExternalResource,
        FinalizationActionId::RecordCloseDecision,
        FinalizationActionId::PreserveHistoricalEvidence,
        FinalizationActionId::StopAndPreserveEvidence,
    ];
    for id in action_ids {
        let action = typed_action(id);
        let value = serde_json::to_value(&action).unwrap();
        let parsed: FinalizationActionProjection = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.id, id);
    }
}

#[test]
fn historical_shared_worktree_retained_is_explicit_and_valid() {
    let mut value = receipt();
    value.result.disposition = ResourceFinalizationDisposition::Retained;
    value.after = ResourceFinalizationState {
        pull_request: ResourceFinalizationPullRequestState::Merged,
        branch: ResourceFinalizationBranchState::Present,
        worktree: ResourceFinalizationWorktreeState::Clean,
    };
    value.historical = Some(HistoricalFinalization {
        kind: HistoricalFinalizationKind::SharedWorktreeRetained,
        assurance: "historical_low".into(),
        merge_commit: None,
        merge_parents: vec![],
        base_revision: "base-785112b".into(),
        contract_base_revision: None,
    });
    validate_resource_finalization_receipt(&value).unwrap();
}

#[test]
fn historical_direct_merge_without_pr_uses_zero_sentinel_only_with_binding() {
    let mut value = receipt();
    value.pull_request.number = 0;
    value.pull_request.url = "historical://direct-merge/merge-158".into();
    value.provider = "historical".into();
    value.resource_context = Some(ResourceFinalizationContext {
        branch: value.branch.name.clone(),
        worktree: value.worktree.path.clone(),
        base_branch: value.pull_request.base_branch.clone(),
        base_remote: value.pull_request.base_remote.clone(),
        provider: "historical".into(),
        pull_request: value.pull_request.url.clone(),
    });
    value.historical = Some(HistoricalFinalization {
        kind: HistoricalFinalizationKind::DirectMergeNoPr,
        assurance: "historical_low".into(),
        merge_commit: Some("merge-158".into()),
        merge_parents: vec!["base-785112b".into(), "parent-b".into()],
        base_revision: "base-785112b".into(),
        contract_base_revision: None,
    });
    validate_resource_finalization_receipt(&value).unwrap();
    value.historical = None;
    assert!(validate_resource_finalization_receipt(&value).is_err());
}

fn transition(previous: &ResourceFinalizationReceipt) -> ResourceFinalizationTransitionReceipt {
    let mut next = previous.clone();
    next.receipt_id = "receipt-2".into();
    next.operation_id = "operation-2".into();
    next.pull_request.merge_commit = Some("merge-158".into());
    next.before = previous.after.clone();
    next.after.pull_request = ResourceFinalizationPullRequestState::Merged;
    next.result = ResourceFinalizationResult {
        disposition: ResourceFinalizationDisposition::Retained,
        failure_codes: vec![],
        unknown_codes: vec![],
    };
    ResourceFinalizationTransitionReceipt {
        schema_version: 1,
        transition_id: "transition-1".into(),
        sequence: 1,
        predecessor_receipt_digest: cockpit_protocol::digest_json(
            &serde_json::to_value(previous).unwrap(),
        )
        .unwrap(),
        governance_append_revision: None,
        receipt: next,
    }
}

#[test]
fn merge_observation_requires_explicit_governance_append_for_head_drift() {
    let mut previous = receipt();
    previous.pull_request.merge_commit = None;
    previous.before.pull_request = ResourceFinalizationPullRequestState::Unmerged;
    previous.after = previous.before.clone();
    previous.result.disposition = ResourceFinalizationDisposition::Blocked;
    previous.result.failure_codes = vec![RESOURCE_FINALIZATION_CODE_UNMERGED_PULL_REQUEST.into()];

    let mut observed = transition(&previous);
    for head in [
        &mut observed.receipt.pull_request.head_revision,
        &mut observed.receipt.branch.head_revision,
        &mut observed.receipt.worktree.head_revision,
    ] {
        *head = "governance-append-head".into();
    }
    assert!(validate_resource_finalization_transition(&previous, &observed, 1).is_err());
    observed.governance_append_revision = Some("different-append-head".into());
    assert!(validate_resource_finalization_transition(&previous, &observed, 1).is_err());
    observed.governance_append_revision = Some("governance-append-head".into());
    validate_resource_finalization_transition(&previous, &observed, 1).unwrap();

    let mut append_without_head_change = transition(&previous);
    append_without_head_change.governance_append_revision = Some("governance-append-head".into());
    assert!(
        validate_resource_finalization_transition(&previous, &append_without_head_change, 1)
            .is_err()
    );

    let mut branch_only = transition(&previous);
    branch_only.receipt.branch.head_revision = "governance-append-head".into();
    branch_only.governance_append_revision = Some("governance-append-head".into());
    assert!(validate_resource_finalization_transition(&previous, &branch_only, 1).is_err());

    let mut worktree_only = transition(&previous);
    worktree_only.receipt.worktree.head_revision = "governance-append-head".into();
    worktree_only.governance_append_revision = Some("governance-append-head".into());
    assert!(validate_resource_finalization_transition(&previous, &worktree_only, 1).is_err());

    let mut arbitrary = transition(&observed.receipt);
    arbitrary.sequence = 2;
    arbitrary.transition_id = "transition-2".into();
    arbitrary.receipt.pull_request.head_revision = "arbitrary-head".into();
    arbitrary.receipt.branch.head_revision = "arbitrary-head".into();
    arbitrary.receipt.worktree.head_revision = "arbitrary-head".into();
    arbitrary.governance_append_revision = Some("arbitrary-head".into());
    assert!(validate_resource_finalization_transition(&observed.receipt, &arbitrary, 2).is_err());
}

#[test]
fn blocked_unmerged_receipt_can_advance_to_merged_deleted_transition() {
    let mut previous = receipt();
    previous.pull_request.merge_commit = None;
    previous.before.pull_request = ResourceFinalizationPullRequestState::Unmerged;
    previous.after = previous.before.clone();
    previous.result.disposition = ResourceFinalizationDisposition::Blocked;
    previous.result.failure_codes = vec![RESOURCE_FINALIZATION_CODE_UNMERGED_PULL_REQUEST.into()];

    let observed = transition(&previous);
    validate_resource_finalization_transition(&previous, &observed, 1).unwrap();

    let mut deleted = transition(&observed.receipt);
    deleted.sequence = 2;
    deleted.receipt.before = observed.receipt.after.clone();
    deleted.receipt.after.branch = ResourceFinalizationBranchState::Deleted;
    deleted.receipt.after.worktree = ResourceFinalizationWorktreeState::Removed;
    deleted.receipt.result.disposition = ResourceFinalizationDisposition::Deleted;
    validate_resource_finalization_transition(&observed.receipt, &deleted, 2).unwrap();
}

#[test]
fn abandoned_unmerged_cleanup_receipt_is_a_truthful_terminal_state() {
    let mut value = serde_json::to_value(receipt()).unwrap();
    value["pullRequest"]["mergeCommit"] = serde_json::Value::Null;
    value["before"] = serde_json::json!({
        "pullRequest": "unmerged",
        "branch": "present",
        "worktree": "clean"
    });
    value["after"] = serde_json::json!({
        "pullRequest": "unmerged",
        "branch": "deleted",
        "worktree": "removed"
    });
    value["result"] = serde_json::json!({
        "disposition": "abandoned",
        "failureCodes": ["unmerged_pull_request"],
        "unknownCodes": []
    });

    let receipt: ResourceFinalizationReceipt = serde_json::from_value(value).unwrap();
    validate_resource_finalization_receipt(&receipt).unwrap();
}

#[test]
fn abandoned_receipt_rejects_merge_claims_and_wrong_failure_codes() {
    let mut value = serde_json::to_value(receipt()).unwrap();
    value["pullRequest"]["mergeCommit"] = serde_json::Value::Null;
    value["before"] = serde_json::json!({
        "pullRequest": "unmerged",
        "branch": "present",
        "worktree": "clean"
    });
    value["after"] = serde_json::json!({
        "pullRequest": "merged",
        "branch": "deleted",
        "worktree": "removed"
    });
    value["result"] = serde_json::json!({
        "disposition": "abandoned",
        "failureCodes": ["unmerged_pull_request"],
        "unknownCodes": []
    });
    let merge_claim: ResourceFinalizationReceipt = serde_json::from_value(value.clone()).unwrap();
    assert!(validate_resource_finalization_receipt(&merge_claim).is_err());

    value["after"]["pullRequest"] = "unmerged".into();
    value["result"]["failureCodes"] = serde_json::json!(["dirty_worktree"]);
    let wrong_failure: ResourceFinalizationReceipt = serde_json::from_value(value).unwrap();
    assert!(validate_resource_finalization_receipt(&wrong_failure).is_err());
}

#[test]
fn transition_rejects_stale_predecessor_and_identity_drift() {
    let previous = receipt();
    let mut next = transition(&previous);
    next.predecessor_receipt_digest = Digest::sha256_bytes(b"stale");
    assert!(validate_resource_finalization_transition(&previous, &next, 1).is_err());

    let mut next = transition(&previous);
    next.receipt.branch.name = "codex/foreign".into();
    assert!(validate_resource_finalization_transition(&previous, &next, 1).is_err());

    let mut gap = transition(&previous);
    gap.sequence = 3;
    assert!(validate_resource_finalization_transition(&previous, &gap, 1).is_err());

    let terminal = receipt();
    assert!(
        validate_resource_finalization_transition(&terminal, &transition(&terminal), 1).is_err()
    );
}

#[test]
fn valid_receipt_round_trips_and_binds_contract_context() {
    let receipt = receipt();
    validate_resource_finalization_receipt(&receipt).unwrap();
    let value = serde_json::to_value(&receipt).unwrap();
    let parsed: ResourceFinalizationReceipt = serde_json::from_value(value).unwrap();
    assert_eq!(parsed, receipt);
    validate_resource_finalization_receipt_for(
        &parsed,
        REPOSITORY_ID,
        WORK_ITEM_ID,
        receipt.contract_digest.as_ref(),
        receipt.resource_context.as_ref(),
    )
    .unwrap();
}

#[test]
fn contract_base_revision_is_an_optional_independent_identity() {
    let mut receipt = receipt();
    receipt.pull_request.base_revision = "provider-comparison-base".into();
    receipt.contract_base_revision = Some("contract-baseline".into());
    validate_resource_finalization_receipt(&receipt)
        .expect("a provider comparison base may differ from the Contract baseline");

    let mut invalid = receipt;
    invalid.contract_base_revision = Some("  ".into());
    assert_eq!(
        validate_resource_finalization_receipt(&invalid),
        Err(ResourceFinalizationError::EmptyField(
            "contractBaseRevision"
        ))
    );
}

#[test]
fn historical_receipts_cannot_use_provider_contract_base_binding() {
    let mut historical = receipt();
    historical.pull_request.number = 0;
    historical.pull_request.url = "historical://direct-merge/merge-158".into();
    historical.provider = "historical".into();
    historical.historical = Some(HistoricalFinalization {
        kind: HistoricalFinalizationKind::DirectMergeNoPr,
        assurance: "historical_low".into(),
        merge_commit: Some("merge-158".into()),
        merge_parents: vec!["base-785112b".into(), "parent-b".into()],
        base_revision: historical.pull_request.base_revision.clone(),
        contract_base_revision: Some("contract-baseline".into()),
    });
    historical.contract_base_revision = Some("contract-baseline".into());

    assert_eq!(
        validate_resource_finalization_receipt(&historical),
        Err(ResourceFinalizationError::InvalidState(
            "historical finalization must bind Contract base in historical.contractBaseRevision",
        ))
    );
}

#[test]
fn contract_resource_context_is_optional_but_strict_when_declared() {
    let context = serde_json::json!({
        "branch": "codex/wi-158-resource-finalization-protocol",
        "worktree": "/private/tmp/ai-cockpit-wi158-resource-finalization-protocol",
        "baseBranch": "main",
        "baseRemote": "origin",
        "provider": "github",
        "pullRequest": "https://github.example/acme/project/pull/158"
    });
    let value = serde_json::json!({
        "protocolVersion": 1,
        "repositoryId": REPOSITORY_ID,
        "workItemId": WORK_ITEM_ID,
        "intent": "retain resource identity",
        "goal": "bind finalization",
        "scope": ["crates/cockpit-protocol/**"],
        "outOfScope": [],
        "risk": "high",
        "authority": "authorized",
        "acceptanceCriteria": ["resource context is bound"],
        "requiredEvidenceClasses": ["verification"],
        "baseRevision": "base-785112b",
        "projectProfileDigest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "repositorySnapshotDigest": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        "resourceContext": context
    });
    let contract: Contract = serde_json::from_value(value.clone()).unwrap();
    assert!(contract.resource_context.is_some());
    contract.validate().unwrap();

    let mut invalid = value;
    invalid["resourceContext"]["branch"] = serde_json::json!("");
    let contract: Contract = serde_json::from_value(invalid).unwrap();
    let errors = contract.validate().expect_err("empty context must stop");
    assert!(
        errors
            .iter()
            .any(|error| error.contains("resourceContext.branch"))
    );

    let parsed_context: ResourceFinalizationContext = serde_json::from_value(context).unwrap();
    validate_resource_finalization_context(&parsed_context).unwrap();
}

#[test]
fn provisional_context_is_distinguished_from_explicit_plan_context() {
    let mut provisional = ResourceFinalizationContext {
        branch: "codex/wi-187".into(),
        worktree: "/private/tmp/wi-187".into(),
        base_branch: "unknown".into(),
        base_remote: "unknown".into(),
        provider: "unknown".into(),
        pull_request: "unknown".into(),
    };
    assert!(provisional.is_provisional());
    provisional.base_branch = "main".into();
    provisional.base_remote = "origin".into();
    provisional.provider = "github".into();
    provisional.pull_request = "https://github.example/acme/project/pull/187".into();
    assert!(!provisional.is_provisional());
    validate_resource_finalization_context(&provisional).unwrap();
}

#[test]
fn pending_provider_context_is_provisional_until_reviewed_resource_is_bound() {
    let mut pending = ResourceFinalizationContext {
        branch: "codex/wi-472".into(),
        worktree: "/private/tmp/wi-472".into(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "pending:WI-472-finalization-context-compatibility".into(),
    };
    assert!(pending.is_provisional());

    pending.pull_request = "https://github.example/acme/project/pull/472".into();
    assert!(!pending.is_provisional());
    validate_resource_finalization_context(&pending).unwrap();
}

#[test]
fn bare_pending_provider_context_is_provisional() {
    let pending = ResourceFinalizationContext {
        branch: "codex/wi-479-wi478-doc-promotion".into(),
        worktree: "/private/tmp/wi-479".into(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "pending".into(),
    };

    assert!(pending.is_provisional());
}

#[test]
fn unknown_top_level_and_nested_fields_fail_closed() {
    let mut value = serde_json::to_value(receipt()).unwrap();
    value["unexpected"] = serde_json::json!(true);
    assert!(serde_json::from_value::<ResourceFinalizationReceipt>(value).is_err());

    let mut value = serde_json::to_value(receipt()).unwrap();
    value["pullRequest"]["providerToken"] = serde_json::json!("secret");
    assert!(serde_json::from_value::<ResourceFinalizationReceipt>(value).is_err());

    let mut value = serde_json::to_value(receipt()).unwrap();
    value["result"]["providerResult"] = serde_json::json!("must not pass");
    assert!(serde_json::from_value::<ResourceFinalizationReceipt>(value).is_err());
}

#[test]
fn post_merge_sync_schema_v2_requires_two_pr_evidence_and_preserves_v1_boundary() {
    let value = serde_json::to_value(receipt()).unwrap();
    let source_pr = serde_json::json!({
        "number": 9001,
        "url": "https://github.com/example/fixture/pull/9001",
        "headRevision": "b0e98ae9efe54cde951bb8f547762736411c1628",
        "baseBranch": "main",
        "baseRemote": "origin",
        "baseRevision": "095e185b710b0c0016c655d3792f1b3438a62bac",
        "mergeCommit": "686a71a07cc0bd6f3d76ab7261c829067db7ee26"
    });
    let sync_pr = serde_json::json!({
        "number": 9002,
        "url": "https://github.com/example/fixture/pull/9002",
        "headRevision": "0f1d54b334104a67eb383f5946ce2305b7b0ba94",
        "baseBranch": "main",
        "baseRemote": "origin",
        "baseRevision": "686a71a07cc0bd6f3d76ab7261c829067db7ee26",
        "mergeCommit": "ae1d0db0221c3afed297b05a0af34b4cd5f0b6c9"
    });
    let branch_name = "codex/test-post-merge-sync";
    let mut value = value;
    value["schemaVersion"] = 2.into();
    value["pullRequest"] = source_pr.clone();
    value["branch"] = serde_json::json!({
        "name": branch_name,
        "remote": "origin",
        "headRevision": sync_pr["headRevision"]
    });
    value["worktree"] = serde_json::json!({
        "worktreeId": "test-sync-worktree",
        "path": "/tmp/ai-cockpit-sync-fixture",
        "branch": branch_name,
        "headRevision": sync_pr["headRevision"]
    });
    value["before"] = serde_json::json!({
        "pullRequest": "merged",
        "branch": "present",
        "worktree": "clean"
    });
    value["after"] = value["before"].clone();
    value["result"] = serde_json::json!({
        "disposition": "retained",
        "failureCodes": [],
        "unknownCodes": []
    });
    value["resourceContext"] = serde_json::json!({
        "branch": branch_name,
        "worktree": "/tmp/ai-cockpit-sync-fixture",
        "baseBranch": "main",
        "baseRemote": "origin",
        "provider": "github",
        "pullRequest": source_pr["url"]
    });
    value["postMergeSync"] = serde_json::json!({
        "sourcePullRequest": source_pr,
        "syncPullRequest": sync_pr,
        "sourceEvidenceDigest": Digest::sha256_bytes(b"fixture source PR delegated observation").to_string(),
        "syncEvidenceDigest": Digest::sha256_bytes(b"fixture sync PR delegated observation").to_string(),
        "finishRevision": "d651f93d4a8bcbe9413d055d501ceae6f7d0132e",
        "archiveRevision": "700f6cd5dcb81833aa63d38913908c5543865a8d",
        "docsRevision": "0f1d54b334104a67eb383f5946ce2305b7b0ba94",
        "currentMainRevision": "ae1d0db0221c3afed297b05a0af34b4cd5f0b6c9",
        "remoteBranchRef": format!("refs/heads/{branch_name}"),
        "remoteBranchState": "present",
        "remoteEvidenceDigest": Digest::sha256_bytes(b"remote branch observation").to_string(),
        "gitCommonDir": "/tmp/ai-cockpit/.git",
        "worktreeGitDir": "/tmp/ai-cockpit-sync-fixture/.git/worktrees/test-sync-worktree"
    });

    let root_receipt: ResourceFinalizationReceipt = serde_json::from_value(value.clone())
        .expect("schema-v2 post-merge-sync receipt should deserialize");
    validate_resource_finalization_receipt(&root_receipt)
        .expect("complete two-PR schema-v2 root should validate");

    let mut wrong_source_identity = root_receipt.clone();
    wrong_source_identity.pull_request = wrong_source_identity
        .post_merge_sync
        .as_ref()
        .unwrap()
        .sync_pull_request
        .clone();
    assert!(
        validate_resource_finalization_receipt(&wrong_source_identity).is_err(),
        "the canonical receipt keeps the frozen source PR while branch/worktree identify the sync PR"
    );

    let mut deleted_transition = value.clone();
    deleted_transition["after"]["branch"] = "deleted".into();
    deleted_transition["after"]["worktree"] = "removed".into();
    deleted_transition["result"]["disposition"] = "deleted".into();
    deleted_transition["postMergeSync"]["remoteBranchState"] = "deleted".into();
    deleted_transition["postMergeSync"]["remoteEvidenceDigest"] =
        Digest::sha256_bytes(b"remote branch deleted observation")
            .to_string()
            .into();
    let parsed: ResourceFinalizationReceipt =
        serde_json::from_value(deleted_transition).expect("deleted v2 transition parses");
    validate_resource_finalization_receipt(&parsed)
        .expect("deleted transition must retain the two-PR merge proof");
    let transition = ResourceFinalizationTransitionReceipt {
        schema_version: 1,
        transition_id: "wi1076-cleanup-transition".into(),
        sequence: 1,
        predecessor_receipt_digest: cockpit_protocol::digest_json(
            &serde_json::to_value(&root_receipt).unwrap(),
        )
        .unwrap(),
        governance_append_revision: None,
        receipt: parsed.clone(),
    };
    validate_resource_finalization_transition(&root_receipt, &transition, 1)
        .expect("retained v2 root may append a fresh deleted-branch transition");

    let mut altered_transition = transition.clone();
    altered_transition
        .receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .source_evidence_digest = Digest::sha256_bytes(b"replacement source evidence");
    assert!(
        validate_resource_finalization_transition(&root_receipt, &altered_transition, 1).is_err(),
        "cleanup transition must preserve source and sync PR evidence"
    );
    let mut runtime_mismatch = transition;
    runtime_mismatch.receipt.runtime_digest = Digest::sha256_bytes(b"another runtime");
    assert!(
        validate_resource_finalization_transition(&root_receipt, &runtime_mismatch, 1).is_err(),
        "schema-v2 cleanup transition must preserve the executing Runtime identity"
    );

    let mut mismatched_merge_chain = value.clone();
    mismatched_merge_chain["postMergeSync"]["syncPullRequest"]["baseRevision"] =
        "095e185b710b0c0016c655d3792f1b3438a62bac".into();
    let parsed: ResourceFinalizationReceipt =
        serde_json::from_value(mismatched_merge_chain).expect("mismatched proof parses");
    assert!(
        validate_resource_finalization_receipt(&parsed).is_err(),
        "the sync PR base must bind to the source PR merge"
    );

    let mut missing_post_merge_sync = value.clone();
    missing_post_merge_sync
        .as_object_mut()
        .unwrap()
        .remove("postMergeSync");
    let parsed: ResourceFinalizationReceipt = serde_json::from_value(missing_post_merge_sync)
        .expect("optional field is structurally readable before validation");
    assert!(
        validate_resource_finalization_receipt(&parsed).is_err(),
        "schema-v2 must not fall back to the v1 receipt rules when postMergeSync is absent"
    );

    value["schemaVersion"] = 1.into();
    let parsed: ResourceFinalizationReceipt =
        serde_json::from_value(value).expect("schema-v1 receipt is structurally readable");
    assert!(
        validate_resource_finalization_receipt(&parsed).is_err(),
        "schema-v1 must not accept a v2-only postMergeSync payload"
    );
}

#[test]
fn empty_and_invalid_identity_fields_are_rejected() {
    let mut empty = receipt();
    empty.provider.clear();
    assert_eq!(
        validate_resource_finalization_receipt(&empty),
        Err(ResourceFinalizationError::EmptyField("provider"))
    );

    let mut invalid_digest = receipt();
    invalid_digest.runtime_digest = serde_json::from_value(serde_json::json!("not-a-digest"))
        .expect("Digest deserialization accepts data that validation rejects");
    assert_eq!(
        validate_resource_finalization_receipt(&invalid_digest),
        Err(ResourceFinalizationError::InvalidDigest("runtimeDigest"))
    );

    let mut invalid_code = receipt();
    invalid_code.result.disposition = ResourceFinalizationDisposition::Blocked;
    invalid_code.result.failure_codes = vec!["Dirty Worktree".into()];
    assert!(matches!(
        validate_resource_finalization_receipt(&invalid_code),
        Err(ResourceFinalizationError::InvalidCode(_))
    ));
}

#[test]
fn foreign_repository_and_work_item_are_rejected() {
    let receipt = receipt();
    assert_eq!(
        validate_resource_finalization_receipt_for(
            &receipt,
            "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            WORK_ITEM_ID,
            None,
            None,
        ),
        Err(ResourceFinalizationError::IdentityMismatch("repositoryId"))
    );
    assert_eq!(
        validate_resource_finalization_receipt_for(
            &receipt,
            REPOSITORY_ID,
            "WI-foreign",
            None,
            None,
        ),
        Err(ResourceFinalizationError::IdentityMismatch("workItemId"))
    );

    let mut context = receipt.resource_context.clone().unwrap();
    context.branch = "codex/foreign".into();
    let mut foreign_context = receipt;
    foreign_context.resource_context = Some(context);
    assert_eq!(
        validate_resource_finalization_receipt(&foreign_context),
        Err(ResourceFinalizationError::IdentityMismatch(
            "resourceContext.branch",
        ))
    );
}

#[test]
fn historical_direct_merge_can_rebind_legacy_local_context_narrowly() {
    let mut historical = receipt();
    historical.pull_request.number = 0;
    historical.pull_request.url = "historical://direct-merge/merge-158".into();
    historical.provider = "historical".into();
    historical.resource_context = Some(ResourceFinalizationContext {
        branch: historical.branch.name.clone(),
        worktree: historical.worktree.path.clone(),
        base_branch: historical.pull_request.base_branch.clone(),
        base_remote: historical.pull_request.base_remote.clone(),
        provider: "historical".into(),
        pull_request: historical.pull_request.url.clone(),
    });
    historical.historical = Some(HistoricalFinalization {
        kind: HistoricalFinalizationKind::DirectMergeNoPr,
        assurance: "historical_low".into(),
        merge_commit: Some("merge-158".into()),
        merge_parents: vec!["base-785112b".into(), "parent-b".into()],
        base_revision: historical.pull_request.base_revision.clone(),
        contract_base_revision: None,
    });
    let mut legacy_context = historical.resource_context.clone().unwrap();
    legacy_context.provider = "local".into();
    legacy_context.pull_request = "https://github.example/acme/project/pull/158".into();
    validate_resource_finalization_receipt_for(
        &historical,
        REPOSITORY_ID,
        WORK_ITEM_ID,
        Some(&Digest::sha256_bytes(b"contract")),
        Some(&legacy_context),
    )
    .expect("explicit historical direct-merge compatibility should be accepted");

    let mut foreign = legacy_context.clone();
    foreign.worktree = "/private/tmp/foreign-worktree".into();
    assert_eq!(
        validate_resource_finalization_receipt_for(
            &historical,
            REPOSITORY_ID,
            WORK_ITEM_ID,
            Some(&Digest::sha256_bytes(b"contract")),
            Some(&foreign),
        ),
        Err(ResourceFinalizationError::IdentityMismatch(
            "resourceContext.worktree",
        ))
    );
}

#[test]
fn historical_direct_merge_can_rebind_archived_github_context_narrowly() {
    let mut historical = receipt();
    historical.pull_request.number = 0;
    historical.pull_request.url = "historical://direct-merge/merge-158".into();
    historical.provider = "historical".into();
    historical.resource_context = Some(ResourceFinalizationContext {
        branch: historical.branch.name.clone(),
        worktree: historical.worktree.path.clone(),
        base_branch: historical.pull_request.base_branch.clone(),
        base_remote: historical.pull_request.base_remote.clone(),
        provider: "historical".into(),
        pull_request: historical.pull_request.url.clone(),
    });
    historical.historical = Some(HistoricalFinalization {
        kind: HistoricalFinalizationKind::DirectMergeNoPr,
        assurance: "historical_low".into(),
        merge_commit: Some("merge-158".into()),
        merge_parents: vec!["base-785112b".into(), "parent-b".into()],
        base_revision: historical.pull_request.base_revision.clone(),
        contract_base_revision: None,
    });
    let mut archived_context = historical.resource_context.clone().unwrap();
    archived_context.provider = "github".into();
    archived_context.pull_request = "https://github.example/acme/project/pull/158".into();
    validate_resource_finalization_receipt_for(
        &historical,
        REPOSITORY_ID,
        WORK_ITEM_ID,
        Some(&Digest::sha256_bytes(b"contract")),
        Some(&archived_context),
    )
    .expect("historical direct merge may rebind the archived GitHub context");

    let mut foreign = archived_context.clone();
    foreign.worktree = "/private/tmp/foreign-worktree".into();
    assert_eq!(
        validate_resource_finalization_receipt_for(
            &historical,
            REPOSITORY_ID,
            WORK_ITEM_ID,
            Some(&Digest::sha256_bytes(b"contract")),
            Some(&foreign),
        ),
        Err(ResourceFinalizationError::IdentityMismatch(
            "resourceContext.worktree",
        ))
    );

    let mut unsupported = archived_context;
    unsupported.provider = "gitlab".into();
    assert_eq!(
        validate_resource_finalization_receipt_for(
            &historical,
            REPOSITORY_ID,
            WORK_ITEM_ID,
            Some(&Digest::sha256_bytes(b"contract")),
            Some(&unsupported),
        ),
        Err(ResourceFinalizationError::IdentityMismatch(
            "resourceContext.provider",
        ))
    );
}

#[test]
fn historical_direct_merge_accepts_unchanged_archived_local_context() {
    let mut historical = receipt();
    let mut archived_context = historical.resource_context.clone().unwrap();
    archived_context.provider = "local".into();
    historical.pull_request.number = 0;
    historical.pull_request.url = "historical://direct-merge/merge-158".into();
    historical.provider = "historical".into();
    historical.historical = Some(HistoricalFinalization {
        kind: HistoricalFinalizationKind::DirectMergeNoPr,
        assurance: "historical_low".into(),
        merge_commit: Some("merge-158".into()),
        merge_parents: vec!["base-785112b".into(), "parent-b".into()],
        base_revision: historical.pull_request.base_revision.clone(),
        contract_base_revision: None,
    });
    historical.resource_context = Some(archived_context.clone());
    validate_resource_finalization_receipt(&historical)
        .expect("historical direct merge may preserve the archived context");
    validate_resource_finalization_receipt_for(
        &historical,
        REPOSITORY_ID,
        WORK_ITEM_ID,
        Some(&Digest::sha256_bytes(b"contract")),
        Some(&archived_context),
    )
    .expect("unchanged archived context remains repository-bound");

    let mut foreign = archived_context;
    foreign.worktree = "/private/tmp/foreign-worktree".into();
    assert!(
        validate_resource_finalization_receipt(&ResourceFinalizationReceipt {
            contract_base_revision: None,
            resource_context: Some(foreign),
            ..historical
        })
        .is_err()
    );
}

#[test]
fn historical_direct_merge_can_bind_provisional_legacy_context() {
    let mut historical = receipt();
    historical.pull_request.number = 0;
    historical.pull_request.url = "historical://direct-merge/merge-158".into();
    historical.provider = "historical".into();
    historical.resource_context = Some(ResourceFinalizationContext {
        branch: historical.branch.name.clone(),
        worktree: historical.worktree.path.clone(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "historical".into(),
        pull_request: historical.pull_request.url.clone(),
    });
    historical.historical = Some(HistoricalFinalization {
        kind: HistoricalFinalizationKind::DirectMergeNoPr,
        assurance: "historical_low".into(),
        merge_commit: Some("merge-158".into()),
        merge_parents: vec!["base-785112b".into(), "parent-b".into()],
        base_revision: historical.pull_request.base_revision.clone(),
        contract_base_revision: None,
    });
    let mut provisional = historical.resource_context.clone().unwrap();
    provisional.base_branch = "unknown".into();
    provisional.base_remote = "pending:remote".into();
    provisional.provider = "unknown".into();
    provisional.pull_request = "unknown".into();
    validate_resource_finalization_receipt_for(
        &historical,
        REPOSITORY_ID,
        WORK_ITEM_ID,
        Some(&Digest::sha256_bytes(b"contract")),
        Some(&provisional),
    )
    .expect("historical direct merge may resolve provisional legacy identity");
}

#[test]
fn dirty_unmerged_protected_and_ambiguous_states_cannot_be_deleted() {
    let mut dirty = receipt();
    dirty.before.worktree = ResourceFinalizationWorktreeState::Dirty;
    dirty.after.worktree = ResourceFinalizationWorktreeState::Dirty;
    dirty.after.branch = ResourceFinalizationBranchState::Present;
    dirty.result.disposition = ResourceFinalizationDisposition::Blocked;
    dirty.result.failure_codes = vec![RESOURCE_FINALIZATION_CODE_DIRTY_WORKTREE.into()];
    validate_resource_finalization_receipt(&dirty).unwrap();
    dirty.result.disposition = ResourceFinalizationDisposition::Deleted;
    dirty.result.failure_codes.clear();
    assert!(validate_resource_finalization_receipt(&dirty).is_err());

    let mut unmerged = receipt();
    unmerged.before.pull_request = ResourceFinalizationPullRequestState::Unmerged;
    unmerged.after.pull_request = ResourceFinalizationPullRequestState::Unmerged;
    unmerged.after.branch = ResourceFinalizationBranchState::Present;
    unmerged.pull_request.merge_commit = None;
    unmerged.result.disposition = ResourceFinalizationDisposition::Blocked;
    unmerged.result.failure_codes = vec![RESOURCE_FINALIZATION_CODE_UNMERGED_PULL_REQUEST.into()];
    validate_resource_finalization_receipt(&unmerged).unwrap();
    unmerged.result.disposition = ResourceFinalizationDisposition::Deleted;
    unmerged.result.failure_codes.clear();
    assert!(validate_resource_finalization_receipt(&unmerged).is_err());

    let mut protected = receipt();
    protected.before.branch = ResourceFinalizationBranchState::Protected;
    protected.after.branch = ResourceFinalizationBranchState::Protected;
    protected.result.disposition = ResourceFinalizationDisposition::Blocked;
    protected.result.failure_codes = vec![RESOURCE_FINALIZATION_CODE_PROTECTED_BRANCH.into()];
    validate_resource_finalization_receipt(&protected).unwrap();
    protected.result.disposition = ResourceFinalizationDisposition::Deleted;
    protected.result.failure_codes.clear();
    assert!(validate_resource_finalization_receipt(&protected).is_err());

    let mut ambiguous = receipt();
    ambiguous.after.branch = ResourceFinalizationBranchState::Unknown;
    ambiguous.after.worktree = ResourceFinalizationWorktreeState::Unknown;
    ambiguous.result.disposition = ResourceFinalizationDisposition::Unknown;
    ambiguous.result.unknown_codes = vec![RESOURCE_FINALIZATION_CODE_AMBIGUOUS_STATE.into()];
    validate_resource_finalization_receipt(&ambiguous).unwrap();
    ambiguous.result.disposition = ResourceFinalizationDisposition::Deleted;
    ambiguous.result.unknown_codes.clear();
    assert!(validate_resource_finalization_receipt(&ambiguous).is_err());
}

#[test]
fn retained_and_unknown_are_explicit_non_green_results() {
    let mut retained = receipt();
    retained.after.branch = ResourceFinalizationBranchState::Present;
    retained.after.worktree = ResourceFinalizationWorktreeState::Clean;
    retained.result.disposition = ResourceFinalizationDisposition::Retained;
    validate_resource_finalization_receipt(&retained).unwrap();
    retained.before.pull_request = ResourceFinalizationPullRequestState::Unmerged;
    retained.pull_request.merge_commit = None;
    assert!(validate_resource_finalization_receipt(&retained).is_err());

    let mut unknown = receipt();
    unknown.after.branch = ResourceFinalizationBranchState::Unknown;
    unknown.after.worktree = ResourceFinalizationWorktreeState::Unknown;
    unknown.result.disposition = ResourceFinalizationDisposition::Unknown;
    unknown.result.unknown_codes = vec![RESOURCE_FINALIZATION_CODE_AMBIGUOUS_STATE.into()];
    validate_resource_finalization_receipt(&unknown).unwrap();
}

#[test]
fn duplicate_finalization_replay_is_idempotent_only_for_same_operation_and_result() {
    let original = receipt();
    let mut replay = original.clone();
    replay.receipt_id = "receipt-retry".into();
    replay.timestamp = "2026-08-23T00:01:00Z".into();
    validate_resource_finalization_replay(&original, &replay).unwrap();

    replay.operation_id = "operation-other".into();
    assert_eq!(
        validate_resource_finalization_replay(&original, &replay),
        Err(ResourceFinalizationError::ReplayMismatch("operationId"))
    );
}

#[test]
fn disposition_codes_and_states_are_strict() {
    let mut blocked_without_reason = receipt();
    blocked_without_reason.result.disposition = ResourceFinalizationDisposition::Blocked;
    assert!(validate_resource_finalization_receipt(&blocked_without_reason).is_err());

    let mut unknown_without_code = receipt();
    unknown_without_code.result.disposition = ResourceFinalizationDisposition::Unknown;
    assert!(validate_resource_finalization_receipt(&unknown_without_code).is_err());

    let mut deleted_with_code = receipt();
    deleted_with_code.result.failure_codes =
        vec![RESOURCE_FINALIZATION_CODE_AMBIGUOUS_STATE.into()];
    assert!(validate_resource_finalization_receipt(&deleted_with_code).is_err());
}

fn layout_receipt_value() -> serde_json::Value {
    let value = serde_json::to_value(receipt()).unwrap();
    let source_pr = serde_json::json!({
        "number": 9001,
        "url": "https://github.com/example/fixture/pull/9001",
        "headRevision": "b0e98ae9efe54cde951bb8f547762736411c1628",
        "baseBranch": "main",
        "baseRemote": "origin",
        "baseRevision": "095e185b710b0c0016c655d3792f1b3438a62bac",
        "mergeCommit": "686a71a07cc0bd6f3d76ab7261c829067db7ee26"
    });
    let sync_pr = serde_json::json!({
        "number": 9002,
        "url": "https://github.com/example/fixture/pull/9002",
        "headRevision": "0f1d54b334104a67eb383f5946ce2305b7b0ba94",
        "baseBranch": "main",
        "baseRemote": "origin",
        "baseRevision": "686a71a07cc0bd6f3d76ab7261c829067db7ee26",
        "mergeCommit": "ae1d0db0221c3afed297b05a0af34b4cd5f0b6c9"
    });
    let branch_name = "codex/test-post-merge-sync";
    let mut value = value;
    value["schemaVersion"] = 2.into();
    value["pullRequest"] = source_pr.clone();
    value["branch"] = serde_json::json!({
        "name": branch_name,
        "remote": "origin",
        "headRevision": sync_pr["headRevision"]
    });
    value["worktree"] = serde_json::json!({
        "worktreeId": "test-sync-worktree",
        "path": "/tmp/ai-cockpit-sync-fixture",
        "branch": branch_name,
        "headRevision": sync_pr["headRevision"]
    });
    value["before"] = serde_json::json!({
        "pullRequest": "merged",
        "branch": "present",
        "worktree": "clean"
    });
    value["after"] = value["before"].clone();
    value["result"] = serde_json::json!({
        "disposition": "retained",
        "failureCodes": [],
        "unknownCodes": []
    });
    value["resourceContext"] = serde_json::json!({
        "branch": branch_name,
        "worktree": "/tmp/ai-cockpit-sync-fixture",
        "baseBranch": "main",
        "baseRemote": "origin",
        "provider": "github",
        "pullRequest": source_pr["url"]
    });
    value["postMergeSync"] = serde_json::json!({
        "sourcePullRequest": source_pr,
        "syncPullRequest": sync_pr,
        "sourceEvidenceDigest": Digest::sha256_bytes(b"fixture source PR delegated observation").to_string(),
        "syncEvidenceDigest": Digest::sha256_bytes(b"fixture sync PR delegated observation").to_string(),
        "finishRevision": "d651f93d4a8bcbe9413d055d501ceae6f7d0132e",
        "archiveRevision": "700f6cd5dcb81833aa63d38913908c5543865a8d",
        "docsRevision": "0f1d54b334104a67eb383f5946ce2305b7b0ba94",
        "currentMainRevision": "ae1d0db0221c3afed297b05a0af34b4cd5f0b6c9",
        "remoteBranchRef": format!("refs/heads/{branch_name}"),
        "remoteBranchState": "present",
        "remoteEvidenceDigest": Digest::sha256_bytes(b"remote branch observation").to_string(),
        "gitCommonDir": "/tmp/ai-cockpit/.git",
        "worktreeGitDir": "/tmp/ai-cockpit-sync-fixture/.git/worktrees/test-sync-worktree"
    });

    value
}

#[test]
fn post_merge_sync_v3_explicit_layout_preserves_legacy_boundary() {
    let mut value = layout_receipt_value();
    value["schemaVersion"] = 3.into();
    value["postMergeSync"]["lifecycleLayout"] = "combined".into();
    value["postMergeSync"]["documentation"] = "absent".into();
    let head = value["postMergeSync"]["syncPullRequest"]["headRevision"].clone();
    value["postMergeSync"]["finishRevision"] = head.clone();
    value["postMergeSync"]["archiveRevision"] = head;
    value["postMergeSync"]["syncPullRequest"]["baseRevision"] =
        "d1a731570fb0af2ee5142e13b5d7cf9a7d4b0b50".into();
    let parsed: ResourceFinalizationReceipt =
        serde_json::from_value(value.clone()).expect("explicit v3 layout should deserialize");
    validate_resource_finalization_receipt(&parsed)
        .expect("combined lifecycle and advanced base are explicit v3 shapes");
    for field in ["lifecycleLayout", "documentation"] {
        let mut missing = value.clone();
        missing["postMergeSync"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let parsed: ResourceFinalizationReceipt = serde_json::from_value(missing).unwrap();
        assert!(validate_resource_finalization_receipt(&parsed).is_err());
    }
    let mut legacy = parsed.clone();
    legacy.schema_version = 2;
    assert!(validate_resource_finalization_receipt(&legacy).is_err());
    let mut wrong = value.clone();
    wrong["postMergeSync"]["lifecycleLayout"] = "separate".into();
    assert!(
        validate_resource_finalization_receipt(&serde_json::from_value(wrong).unwrap()).is_err()
    );
}

#[test]
fn post_merge_sync_v4_default_target_keeps_same_named_retained_branch_compatible() {
    let mut receipt = configured_post_merge_v4("github");
    let sync = receipt.post_merge_sync.as_mut().unwrap();
    for identity in [&mut sync.source_pull_request, &mut sync.sync_pull_request] {
        identity.base_branch = "main".into();
        identity.base_remote = "origin".into();
    }
    sync.remote_branch_ref = "refs/heads/main".into();
    receipt.pull_request = sync.source_pull_request.clone();
    receipt.branch.name = "main".into();
    receipt.branch.remote = "origin".into();
    receipt.worktree.branch = "main".into();
    let context = receipt.resource_context.as_mut().unwrap();
    context.branch = "main".into();
    context.base_branch = "main".into();
    context.base_remote = "origin".into();

    validate_resource_finalization_receipt_for(
        &receipt,
        &receipt.repository_id,
        &receipt.work_item_id,
        receipt.contract_digest.as_ref(),
        receipt.resource_context.as_ref(),
    )
    .expect("old origin/main retained receipts allow the same source branch name");
}

fn configured_post_merge_v4(provider: &str) -> ResourceFinalizationReceipt {
    let mut value = layout_receipt_value();
    value["schemaVersion"] = 4.into();
    value["provider"] = provider.into();
    value["resourceContext"]["provider"] = provider.into();
    value["postMergeSync"]["lifecycleLayout"] = "separate".into();
    value["postMergeSync"]["documentation"] = "projected".into();
    let selector = |label: &str| {
        serde_json::json!({
            "schemaVersion": 1,
            "observationDigest": Digest::sha256_bytes(label.as_bytes()),
            "receiptDigest": Digest::sha256_bytes(format!("{label}:receipt").as_bytes()),
        })
    };
    value["postMergeSync"]["observationSelectors"] = serde_json::json!({
        "source": selector("fixture:source"),
        "sync": selector("fixture:sync"),
        "remote": selector("fixture:remote"),
    });
    if provider == "gitlab" {
        for (role, number) in [("sourcePullRequest", 9001), ("syncPullRequest", 9002)] {
            value["postMergeSync"][role]["url"] =
                format!("https://gitlab.example.invalid/example/fixture/-/merge_requests/{number}")
                    .into();
        }
    }
    for role in ["sourcePullRequest", "syncPullRequest"] {
        value["postMergeSync"][role]["baseBranch"] = "develop".into();
        value["postMergeSync"][role]["baseRemote"] = "upstream".into();
    }
    value["pullRequest"] = value["postMergeSync"]["sourcePullRequest"].clone();
    value["branch"]["remote"] = "upstream".into();
    value["resourceContext"]["baseBranch"] = "develop".into();
    value["resourceContext"]["baseRemote"] = "upstream".into();
    value["resourceContext"]["pullRequest"] = value["pullRequest"]["url"].clone();
    serde_json::from_value(value).unwrap()
}

#[test]
fn post_merge_sync_v4_uses_the_configured_base_without_unbinding_scope() {
    for provider in ["github", "gitlab"] {
        let receipt = configured_post_merge_v4(provider);
        let context = receipt.resource_context.as_ref().unwrap();
        let check = |candidate: &ResourceFinalizationReceipt,
                     expected: Option<&ResourceFinalizationContext>,
                     repo: &str| {
            validate_resource_finalization_receipt_for(
                candidate,
                repo,
                &receipt.work_item_id,
                receipt.contract_digest.as_ref(),
                expected,
            )
        };
        check(&receipt, Some(context), &receipt.repository_id).unwrap_or_else(|error| {
            panic!("{provider}: configured upstream/develop was refused: {error}")
        });
        assert!(check(&receipt, None, &receipt.repository_id).is_err());
        assert!(check(&receipt, Some(context), "sha256:unrelated-repository").is_err());

        for (branch, remote) in [("main", "upstream"), ("develop", "origin")] {
            let mut wrong = context.clone();
            wrong.base_branch = branch.into();
            wrong.base_remote = remote.into();
            assert!(check(&receipt, Some(&wrong), &receipt.repository_id).is_err());
        }
        for field in [
            "baseBranch",
            "baseRemote",
            "headRevision",
            "remoteBranchRef",
        ] {
            let mut wrong = serde_json::to_value(&receipt).unwrap();
            if field == "remoteBranchRef" {
                wrong["postMergeSync"][field] = "refs/heads/unrelated".into();
            } else {
                wrong["postMergeSync"]["syncPullRequest"][field] = match field {
                    "baseBranch" => "unrelated".into(),
                    "baseRemote" => "origin".into(),
                    _ => "b".repeat(40).into(),
                };
            }
            let wrong = serde_json::from_value(wrong).unwrap();
            assert!(
                check(&wrong, Some(context), &receipt.repository_id).is_err(),
                "{field}"
            );
        }
        let mut protects_base = receipt.clone();
        protects_base.branch.name = context.base_branch.clone();
        protects_base.worktree.branch = context.base_branch.clone();
        protects_base
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_branch_ref = format!("refs/heads/{}", context.base_branch);
        let mut wrong_context = context.clone();
        wrong_context.branch = context.base_branch.clone();
        protects_base.resource_context = Some(wrong_context.clone());
        assert!(check(&protects_base, Some(&wrong_context), &receipt.repository_id).is_err());

        if provider == "github" {
            for legacy_schema in [2, 3] {
                let mut legacy = receipt.clone();
                legacy.schema_version = legacy_schema;
                let sync = legacy.post_merge_sync.as_mut().unwrap();
                sync.observation_selectors = None;
                if legacy_schema == 2 {
                    sync.lifecycle_layout = None;
                    sync.documentation = None;
                }
                assert!(check(&legacy, Some(context), &receipt.repository_id).is_err());
            }
        }
    }
}

#[test]
fn finalization_error_wire_codes_match_the_published_protocol() {
    let known = [
        (FinalizationErrorCode::ContractMissing, "contract_missing"),
        (FinalizationErrorCode::ContractInvalid, "contract_invalid"),
        (FinalizationErrorCode::ReceiptMissing, "receipt_missing"),
        (
            FinalizationErrorCode::ReceiptUnreadable,
            "receipt_unreadable",
        ),
        (FinalizationErrorCode::RecordCorrupt, "record_corrupt"),
        (
            FinalizationErrorCode::UnsupportedSchema,
            "unsupported_schema",
        ),
        (FinalizationErrorCode::EmptyField, "empty_field"),
        (FinalizationErrorCode::InvalidDigest, "invalid_digest"),
        (FinalizationErrorCode::InvalidCode, "invalid_code"),
        (FinalizationErrorCode::IdentityMismatch, "identity_mismatch"),
        (FinalizationErrorCode::InvalidState, "invalid_state"),
        (
            FinalizationErrorCode::InvalidDisposition,
            "invalid_disposition",
        ),
        (FinalizationErrorCode::ReplayMismatch, "replay_mismatch"),
        (FinalizationErrorCode::TransitionForked, "transition_forked"),
        (FinalizationErrorCode::TransitionStale, "transition_stale"),
        (FinalizationErrorCode::CleanupPending, "cleanup_pending"),
        (FinalizationErrorCode::RuntimeMismatch, "runtime_mismatch"),
        (FinalizationErrorCode::BaseMismatch, "base_mismatch"),
        (
            FinalizationErrorCode::HistoricalRecoveryRequired,
            "historical_recovery_required",
        ),
        (
            FinalizationErrorCode::HistoricalMaterialRecipeUnsupported,
            "historical_material_recipe_unsupported",
        ),
        (
            FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable,
            "historical_archive_authority_unavailable",
        ),
        (
            FinalizationErrorCode::ObservationUnavailable,
            "observation_unavailable",
        ),
        (FinalizationErrorCode::Unknown, "unknown"),
    ];
    for (code, wire) in known {
        assert_eq!(code.as_str(), wire);
        assert_eq!(FinalizationErrorCode::from_wire(wire), Some(code));
        assert_eq!(serde_json::to_value(code).unwrap(), serde_json::json!(wire));
        assert_eq!(
            serde_json::from_value::<FinalizationErrorCode>(serde_json::json!(wire)).unwrap(),
            code
        );
        let historical = matches!(
            code,
            FinalizationErrorCode::HistoricalMaterialRecipeUnsupported
                | FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable
        );
        assert_eq!(
            code.historical_unverifiable_reason(),
            historical.then_some(wire)
        );
    }
    for wire in [
        "",
        "Unknown",
        "unknown ",
        "resource_finalization_pending",
        "future_code",
    ] {
        assert_eq!(FinalizationErrorCode::from_wire(wire), None);
        assert!(serde_json::from_value::<FinalizationErrorCode>(serde_json::json!(wire)).is_err());
    }
}

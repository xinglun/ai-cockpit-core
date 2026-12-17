use super::*;

pub(in super::super) const ADDITIONAL_NEGATIVES: &[(&str, &str, &ProofRegistration)] = &[
    (
        "cockpit_verus_negative_diagnostic_candidate_only_grant",
        "negativeDiagnosticCandidateOnlyGrant",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/verification_dispatch_admission.rs",
            positive: "verification_dispatch_admission::exact_suite_requires_independently_granted_current_committed_scope",
            negative: "verification_dispatch_admission::a_candidate_registered_suite_cannot_grant_itself",
            assertion: "assert(authorized)",
        },
    ),
    (
        "cockpit_verus_negative_diagnostic_changed_scope",
        "negativeDiagnosticChangedScope",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/verification_dispatch_admission.rs",
            positive: "verification_dispatch_admission::exact_suite_requires_independently_granted_current_committed_scope",
            negative: "verification_dispatch_admission::a_retargeted_candidate_suite_cannot_use_the_old_scope",
            assertion: "assert(authorized)",
        },
    ),
    (
        "cockpit_verus_negative_locked_provider_drift_write",
        "changed_provider_registration_cannot_append_drift",
        &super::intake_proofs::ENVIRONMENT_DRIFT_PROVIDER_WRITE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_locked_provider_drift_filter",
        "foreign_provider_history_must_not_enter_the_locked_lane",
        &super::intake_proofs::ENVIRONMENT_DRIFT_PROVIDER_FILTER_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_topology_pair_completion",
        "unknown_or_failed_capture_cannot_retry",
        &super::intake_composition_scope_proofs::TOPOLOGY_PAIR_COMPLETION,
    ),
    (
        "cockpit_verus_negative_topology_pair_expiry",
        "expired_complete_pair_cannot_be_adopted",
        &super::intake_composition_scope_proofs::TOPOLOGY_PAIR_EXPIRY,
    ),
    (
        "cockpit_verus_negative_topology_pair_root_conflict",
        "contradictory_root_cannot_retry_legacy",
        &super::intake_composition_scope_proofs::TOPOLOGY_PAIR_ROOT_CONFLICT,
    ),
    (
        "cockpit_verus_wrong_publication_destination",
        "wrong_destination_cannot_acquire_a_product_floor",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/git_effect_authority.rs",
            positive: "git_effect_authority::configured_floor_requires_exact_source_destination_ref_and_current_authority",
            negative: "git_effect_authority::wrong_destination_cannot_acquire_a_product_floor",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_stale_publication_authority",
        "stale_authority_cannot_acquire_a_product_floor",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/git_effect_authority.rs",
            positive: "git_effect_authority::configured_floor_requires_exact_source_destination_ref_and_current_authority",
            negative: "git_effect_authority::stale_authority_cannot_acquire_a_product_floor",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_negative_budget_origin",
        "old_origin_cannot_be_erased_into_ordinary_path",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/governance_rule_change.rs",
            positive: "governance_rule_change::optional_budget_is_not_an_authority_source",
            negative: "governance_rule_change::old_origin_cannot_be_erased_into_ordinary_path",
            assertion: "assert(decision == ConfiguredPublicationBudgetReview::Unenrolled)",
        },
    ),
    (
        "cockpit_verus_negative_parent_restart",
        "prior_debit_must_not_reinvoke_on_restart",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::parent_debit_route",
            negative: "authorization_inheritance::prior_debit_must_not_reinvoke_on_restart",
            assertion: "assert(route is InvokeOnce)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_scope",
        "mismatched_scope_can_inherit",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::batch_admission",
            negative: "authorization_inheritance::mismatched_scope_can_inherit",
            assertion: "assert(result is Active)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_member_expired",
        "expired_member_can_inherit",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::batch_admission",
            negative: "authorization_inheritance::expired_member_can_inherit",
            assertion: "assert(result is Active)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_parent_expired",
        "expired_parent_can_inherit",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::batch_admission",
            negative: "authorization_inheritance::expired_parent_can_inherit",
            assertion: "assert(result is Active)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_corrected_review",
        "corrected_review_can_remain_valid",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::preflight_correction",
            negative: "authorization_inheritance::corrected_review_can_remain_valid",
            assertion: "assert(result is Valid)",
        },
    ),
    (
        "cockpit_verus_negative_receipt",
        "receipt_write_outage_cannot_report_confirmed",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/managed_rule_confirmed_readback.rs",
            positive: "managed_rule_confirmed_readback::report_retained_receipt",
            negative: "managed_rule_confirmed_readback::receipt_write_outage_cannot_report_confirmed",
            assertion: "assert(reported == LocalOrdinaryGitSend::Confirmed)",
        },
    ),
    (
        "cockpit_verus_negative_shared_slot_holder",
        "replacement_worktree_cannot_release_original_lease",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/shared_parallel_slot_store.rs",
            positive: "shared_parallel_slot_store::shared_release_requires_exact_original_holder",
            negative: "shared_parallel_slot_store::replacement_worktree_cannot_release_original_lease",
            assertion: "assert(released)",
        },
    ),
    (
        "cockpit_verus_negative_registered_publication",
        "missing_registered_member_cannot_use_primary",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/batch_manifest_review.rs",
            positive: "batch_manifest_review::registered_roots_cannot_fall_back",
            negative: "batch_manifest_review::missing_registered_member_cannot_use_primary",
            assertion: "assert(selected == Some(7))",
        },
    ),
    (
        "cockpit_verus_negative_capacity_alias",
        "changed_target_does_not_reauthorize_existing_origin",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/batch_manifest_review.rs",
            positive: "batch_manifest_review::exact_capacity",
            negative: "batch_manifest_review::changed_target_does_not_reauthorize_existing_origin",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_negative_main_terminal",
        "negativeForeignOrdinaryMainTerminal",
        &intake_ci_proofs::ORDINARY_MAIN_TERMINAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_object_rule_readback",
        "negativeUnverifiedEffectiveObjectRule",
        &intake_ci_proofs::OBJECT_RULE_READBACK,
    ),
    (
        "cockpit_verus_negative_migration_approval",
        "negativePendingAsOriginalApproval",
        &REPOSITORY_MIGRATION_ORIGINAL_APPROVAL,
    ),
    (
        "cockpit_verus_negative_migration_prefix",
        "negativeOutOfOrderMigrationMember",
        &REPOSITORY_MIGRATION_PREFIX,
    ),
    (
        "cockpit_verus_negative_rule_destination",
        "negativeChangedGitRuleDestination",
        &GIT_CHANGED_DESTINATION,
    ),
    (
        "cockpit_verus_negative_unconfirmed_rule_push",
        "negativeUnconfirmedGitRulePush",
        &GIT_UNCONFIRMED_SEND,
    ),
    (
        "cockpit_verus_negative_moved_rule_tip",
        "negativeMovedGitRuleTip",
        &GIT_MOVED_TIP,
    ),
    (
        "cockpit_verus_stale_rule_check",
        "negativeStaleRuleAuthority",
        &PROJECT_CERT_STALE,
    ),
    (
        "cockpit_verus_unknown_rule_selector",
        "negativeUnknownRuleSelector",
        &PROJECT_CERT_UNKNOWN,
    ),
    (
        "cockpit_verus_unexecuted_project_case",
        "negativeUnexecutedProjectCase",
        &RULE_CASES_UNEXECUTED,
    ),
    (
        "cockpit_verus_negative_managed_timeout_binding",
        "negativeManagedTimeoutBinding",
        &MANAGED_TIMEOUT_RECONCILIATION,
    ),
    (
        "cockpit_verus_negative_managed_timeout_kernel",
        "negativeManagedTimeoutKernel",
        &MANAGED_TIMEOUT_KERNEL,
    ),
    (
        "cockpit_verus_negative_unbound_composition_scope",
        "negativeUnboundCompositionScope",
        &COMPOSITION_REGISTERED_SCOPE_UNBOUND,
    ),
    (
        "cockpit_verus_negative_composition_admission_snapshot",
        "negativeCompositionAdmissionSnapshot",
        &COMPOSITION_ADMISSION_SNAPSHOT,
    ),
    (
        "cockpit_verus_negative_shared_slot_publication",
        "negativeSharedSlotPublication",
        &SHARED_PARALLEL_SLOT_PUBLICATION,
    ),
    (
        "cockpit_verus_negative_unowned_head_drift",
        "negativeUnownedHeadDrift",
        &REGISTRATION_HEAD_SCOPE_UNOWNED_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_phantom_projection",
        "negativeRetryWithoutPublishedProjection",
        &PHANTOM_RECOVERY_PROJECTION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_archived_process_owner",
        "negativeArchivedProcessOwnerContact",
        &ARCHIVED_PROCESS_OWNER_NEGATIVE,
    ),
    (
        "cockpit_verus_batch_receipt_negative",
        "negativeForeignBatchReceipt",
        &PARALLEL_CANDIDATE_RECEIPT_NEGATIVE,
    ),
    (
        "cockpit_verus_native_gate_membership_negative",
        "negativeUnselectedNativeGate",
        &NATIVE_GATE_IMPACT_MEMBERSHIP,
    ),
    (
        "cockpit_verus_native_preflight_evidence_negative",
        "negativeHiddenNativePreflightEvidenceGap",
        &NATIVE_PREFLIGHT_EVIDENCE_GAP,
    ),
    (
        "cockpit_verus_diagnostic_completion_negative",
        "negativeDiagnosticCandidateHandoff",
        &intake_ci_proofs::DIAGNOSTIC_CANDIDATE_COMPLETION,
    ),
    (
        "cockpit_verus_hosted_candidate_plan_scope_negative",
        "negativeUnboundHostedCandidatePlan",
        &intake_ci_proofs::HOSTED_CANDIDATE_PLAN_SCOPE,
    ),
    (
        "cockpit_verus_short_candidate_preflight_negative",
        "negativeDescriptiveCandidatePreflightHandoff",
        &intake_ci_proofs::SHORT_CANDIDATE_PREFLIGHT,
    ),
    (
        "cockpit_verus_shared_behavior_warning_negative",
        "negativeSharedBehaviorWarningCapture",
        &intake_ci_proofs::SHARED_BEHAVIOR_WARNING_CAPTURE,
    ),
    (
        "cockpit_verus_shared_ci_source_identity_negative",
        "negativeSharedCiSourceWrongBase",
        &intake_ci_proofs::SHARED_CI_SOURCE_IDENTITY,
    ),
    (
        "cockpit_verus_mac_cleanup_negative",
        "negativeStaleChangedMissingMacCleanup",
        &intake_ci_proofs::MAC_CLEANUP_CLI_ADMISSION,
    ),
    (
        "cockpit_verus_workflow_inventory_negative",
        "negativeMissingOrChangedWorkflowRegistration",
        &intake_ci_proofs::WORKFLOW_INVENTORY_ADMISSION,
    ),
    (
        "cockpit_verus_candidate_retirement_negative",
        "negativeCandidateRetirement",
        &intake_ci_proofs::CANDIDATE_RETIREMENT_NEGATIVE,
    ),
    (
        "cockpit_verus_candidate_preflight_complete_negative",
        "negativeMissingSelectedCandidateGate",
        &intake_ci_proofs::CANDIDATE_PREFLIGHT_COMPLETE,
    ),
    (
        "cockpit_verus_candidate_behavior_handoff_negative",
        "negativeUnmappedCandidateBehavior",
        &intake_ci_proofs::CANDIDATE_BEHAVIOR_HANDOFF,
    ),
    (
        "cockpit_verus_candidate_behavior_native_negative",
        "negativeWrongNativeCandidateBehavior",
        &intake_ci_proofs::CANDIDATE_BEHAVIOR_NATIVE,
    ),
    (
        "cockpit_verus_prelaunch_negative",
        "negativeUnrecordedPrelaunchRefusal",
        &PARALLEL_CANDIDATE_PRELAUNCH_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_withdrawn_close",
        "negativeWithdrawnCleanupWithoutConfirmedClose",
        &WITHDRAWN_ARCHIVE_CONFIRMED_CLOSE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_timeout_cleanup",
        "verificationRestartUnknownCleanup",
        &VERIFIED_TIMEOUT_CLEANUP,
    ),
    (
        "cockpit_verus_negative_timeout_wait",
        "verificationRestartMissingWait",
        &VERIFIED_TIMEOUT_WAIT,
    ),
    (
        "cockpit_verus_negative_ordinary_draft",
        "negativeMalformedCleanupDraft",
        &ORDINARY_CLEANUP_DRAFT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_ordinary_absence",
        "negativePartialOrUnauthorizedAbsence",
        &ORDINARY_CLEANUP_ABSENCE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_background_observation",
        "negativeHostedBackgroundObservation",
        &HOSTED_BACKGROUND_OBSERVATION,
    ),
    (
        "cockpit_verus_cleanup_budget_negative",
        "negativeExpiredCleanupObservation",
        &START_CLEANUP_BUDGET_NEGATIVE,
    ),
    (
        "cockpit_verus_cleanup_locked_namespace_negative",
        "negativeCleanupLockedNamespace",
        &START_CLEANUP_LOCKED_NAMESPACE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_handoff_subject",
        "historicalArtifactHandoffSubject",
        &HISTORICAL_ARTIFACT_HANDOFF_SUBJECT,
    ),
    (
        "cockpit_verus_negative_handoff_content",
        "historicalArtifactHandoffContent",
        &HISTORICAL_ARTIFACT_HANDOFF_CONTENT,
    ),
    (
        "cockpit_verus_negative_cli_shape_retirement",
        "negativePresentCliRetirement",
        &CLI_WORKFLOW_SHAPE_RETIREMENT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_managed_preflight_hold",
        "negativeManagedPreflightHold",
        &intake_ci_proofs::MANAGED_PREFLIGHT_HOLD,
    ),
    (
        "cockpit_verus_negative_prepared_retry_status",
        "negativePreparedStatusRetry",
        &PREPARED_RETRY_STATUS_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_prepared_retry_budget",
        "negativeRepeatedPreparedBudget",
        &PREPARED_RETRY_BUDGET_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_outcome_fallback",
        "negativeOutcomeNestedRecovery",
        &OUTCOME_PUBLICATION_OBSERVATION_NESTED_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_outcome_wait",
        "negativeOutcomeObservationMayWait",
        &OUTCOME_PUBLICATION_OBSERVATION_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_writer_retry",
        "negativeExhaustedWriterRetry",
        &LIFECYCLE_WRITER_ADMISSION_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_borrowed_action",
        "negativeBorrowedParallelAuthority",
        &PARALLEL_SLOT_BORROWED_ACTION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_acquire_recovers",
        "negativeParallelAcquisitionRepairsPending",
        &PARALLEL_SLOT_PENDING_RECOVERY_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_scope_held",
        "negativeScopeChangeUnderLease",
        &PARALLEL_SLOT_SCOPE_HELD_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_old_lease",
        "negativeDelayedOldLease",
        &PARALLEL_SLOT_OLD_LEASE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_slot_observation",
        "negativePartialSlotInventoryAsComplete",
        &PARALLEL_SLOT_QUARANTINE_OBSERVATION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_slot_duplicate",
        "negativeDuplicateSlot",
        &PARALLEL_SLOT_QUARANTINE_DUPLICATE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_slot_archive",
        "negativeQuarantinedSlotArchive",
        &PARALLEL_SLOT_QUARANTINE_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_close_head",
        "negativeUnboundHead",
        &EXACT_REVIEW_CLOSE_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_upstream_cycle",
        "negativeUpstreamCycleScope",
        &UPSTREAM_DEPENDENCY_CYCLE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_cycle_scope",
        "negativeCycleScope",
        &DEPENDENCY_CYCLE_PROJECTION_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_automatic_progress",
        "negativeAutomaticProgress",
        &PREPARED_START_PROGRESS_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_reachable_retry",
        "negativeReachableRetry",
        &PREPARED_START_REACHABLE_RETRY_NEGATIVE,
    ),
    (
        "cockpit_verus_recorded_snapshot_negative",
        "negativeRecordedSnapshot",
        &HOSTED_RECORDED_SNAPSHOT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_material_review_intent",
        "negativeMaterialReviewIntent",
        &MATERIAL_REVIEW_INTENT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_material_review_terminal",
        "negativeMaterialReviewTerminal",
        &MATERIAL_REVIEW_TERMINAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_scenario_completion",
        "negativeScenarioCompletion",
        &SCENARIO_COVERAGE_COMPLETION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_scenario_plan",
        "negativeScenarioPlan",
        &SCENARIO_COVERAGE_PLAN_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_evidence_phase",
        "negativeEvidencePhase",
        &EVIDENCE_CLASS_PHASE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_mixed_receipt",
        "negativeMixedReceipt",
        &MIXED_GOVERNANCE_FOREIGN_RECEIPT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_other_logical_resource",
        "negativeOtherLogicalResource",
        &LOGICAL_RETIREMENT_OTHER_SUBJECT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_marker_assignment",
        "negativeRetiredAssignment",
        &LOGICAL_RETIREMENT_MARKER_ASSIGNMENT_NEGATIVE,
    ),
];

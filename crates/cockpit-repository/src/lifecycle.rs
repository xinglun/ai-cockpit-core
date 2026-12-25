use super::tracked_development_base::TrackedDevelopmentBase;
use super::{
    AttachedProfile, CheckpointEvidence, Contract, DecisionState, Digest, EvidencePersistence,
    EvidenceState, GovernanceDecision, HumanBenefitReport, LifecycleReceipt,
    MAX_EXTERNAL_EVIDENCE_BYTES, NEXT_ATOMIC_WRITE_ID, ObservationPhase, ObserverError,
    OutcomeState, OutcomeV2, RecoveryDecisionReceipt, RepositoryExecutionContext,
    RepositorySnapshot, RepositoryVerificationRequest, RepositoryVerificationRun, RuntimeContext,
    SelectedSuccessorLineageRecoveryReceipt, TaskOutcomeReport, TaskOutcomeReportInput,
    VerificationCaptureMode, VerificationEvidenceEnvelope, WorkItemScaffoldFacts,
    WorkItemScaffoldReceipt, WorkItemStartAdvisory, WorkItemStartObligation, WorkItemStartOptions,
    WorkItemStartRemoteBranch, WorkItemStartWorktree, WorkItemStatusSnapshot,
    acquire_lifecycle_lock, apply_preflight_review_evidence, atomic_json, atomic_write, attach,
    attached_profile_digest, close_decision_is_valid_for_status,
    closed_finalization_projection_kind, effective_resource_context,
    effective_verification_timeout_seconds, ensure_resource_finalization_base_binding, git_text,
    git_worktree_records, governance_controls_gaps_for_finish,
    governance_decision_for_pre_execution_boundary, is_regular_non_symlink, load_recovery_decision,
    now, optional_regular_artifact, persist_blocked_lifecycle_outcome,
    prepare_repository_verification_command, read_contract, read_evidence_retention_policy,
    read_json, read_resource_finalization_receipt, recovery_decision_candidate_paths,
    recovery_scaffold_exists, reject_duplicate_json_keys, repository_id, repository_relative_path,
    require_explicit_resource_finalization_plan, require_green_governance,
    require_green_governance_with_runtime, required_verification_checks,
    resolve_resource_finalization_head, resource_finalization_decision_path, snapshot_digest,
    task_outcome_report, valid_git_object_id, valid_sha256_digest,
    validate_checkpoint_evidence_bindings, validate_historical_finalization,
    validate_recovery_archive_manifest_binding, validate_required_evidence_classes,
    validate_resource_finalization_receipt_for, validate_selected_successor_lineage_recovery,
    validate_start_entry, validate_work_item_governance_controls,
    validate_work_item_governance_controls_with_runtime, validate_work_item_id,
    verification_evidence_state, verify_archive_manifest, work_item_status_snapshot_with_runtime,
    write_task_outcome_artifacts,
};
use cockpit_core::ActiveWorkItemSummaryState;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightResult {
    #[serde(flatten)]
    pub decision: GovernanceDecision,
    pub changed_paths: Vec<String>,
    pub execution_checklist: super::ExecutionChecklist,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action_admission: Option<WorkItemStatusSnapshot>,
}

#[path = "archived_derivative_rule.rs"]
mod archived_derivative_rule;

#[path = "verification_attempt_advisory_rule.rs"]
mod verification_attempt_advisory_rule;
use verification_attempt_advisory_rule::project_attempt_advisory;

#[cfg(test)]
#[test]
fn knowledge_scope_only_preflight_write_failure_does_not_block_current_admission() {
    let directory = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(directory.path()).unwrap();
    let git = |args: &[&str]| {
        let result = std::process::Command::new("git")
            .current_dir(&root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "-qm",
        "initial",
    ]);
    attach(&root).unwrap();
    let id = "WI-PREFLIGHT-OPTIONAL-SCOPE";
    start_work_item_with_options(
        &root,
        id,
        "scope advice fixture",
        "accepted preflight",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let decision = preflight_work_item(&root, &contract_path).unwrap();
    assert_ne!(decision.state, DecisionState::Red);
    assert!(decision.human_decision_request.is_none());
    let contract = read_contract(&contract_path).unwrap();
    let observer = RepositoryExecutionContext::capture(&root).unwrap();
    let observation = observer
        .observe_phase_with_contract_uncached(
            ObservationPhase::BeforeGovernance,
            None,
            &contract_path,
        )
        .unwrap();
    let raw = raw_preflight_decision(&root, &contract, None, &observation).unwrap();
    let actual = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let original = fs::read(&actual).unwrap();
    let mut summary = read_json(&actual).unwrap();
    assert!(
        summary
            .as_object_mut()
            .unwrap()
            .remove("knowledgeScopeRecommendationState")
            .is_some()
    );
    let possible_knowledge = super::execution_checklist::knowledge_scope_projection_needed(
        &summary,
        &read_json(&contract_path).unwrap(),
    );
    assert!(possible_knowledge);
    let blocked_target = root.join("nonreplaceable-summary-directory");
    fs::create_dir(&blocked_target).unwrap();
    let mut notice = None;
    let optional = update_preflight_summary(
        &blocked_target,
        &contract_path,
        &mut summary.clone(),
        &decision,
        &raw,
        observation.snapshot(),
        &mut notice,
    )
    .expect("an optional projection failure cannot turn current preflight into a failure");
    assert!(!optional);
    assert!(notice.is_none());
    assert_eq!(fs::read(&actual).unwrap(), original);
    assert!(!fs::read_dir(&root).unwrap().flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with(".amendment-replace-")
    }));
    summary
        .as_object_mut()
        .unwrap()
        .remove("preflightContractDigest");
    assert!(
        update_preflight_summary(
            &blocked_target,
            &contract_path,
            &mut summary,
            &decision,
            &raw,
            observation.snapshot(),
            &mut notice,
        )
        .is_err(),
        "failed mandatory persistence is still a preflight failure"
    );
}

#[cfg(test)]
#[path = "lifecycle/legacy_terminal_projection_marker_tests.rs"]
mod legacy_terminal_projection_marker_tests;

#[cfg(all(test, unix))]
#[path = "lifecycle/execution_checkpoint_publication_tests.rs"]
mod execution_checkpoint_publication_tests;

#[cfg(test)]
#[path = "lifecycle/recovery_retry_consumption_tests.rs"]
mod recovery_retry_consumption_tests;

#[cfg(test)]
#[path = "lifecycle/cross_checkout_closeout_tests.rs"]
mod cross_checkout_closeout_tests;

#[cfg(all(test, unix))]
#[path = "lifecycle/local_reuse_dependency_guard_tests.rs"]
mod local_reuse_dependency_guard_tests;

mod amendment;
mod archived_verification_admission;
mod archived_verification_publication;
mod checkpoint;
pub(crate) use checkpoint::prepared_retry_hold;
mod cross_checkout_closeout;
mod finish;
mod legacy_successor;
mod legacy_verification;
mod local_evidence;
mod local_node;
mod preflight;
mod preflight_binding;
mod processes;
mod recovery_admission;
mod retry;
mod selected_lineage;
mod start;
mod start_cleanup_rule;
mod successor;
mod verification_attempt;
mod verification_attempt_projection;
mod verification_checkpoint;
mod verification_publication;
pub(super) use amendment::{KnowledgeScopeRevision, revalidate_contract_amendment_with_scope};
pub use amendment::{
    amend_work_item_contract, amend_work_item_contract_with_runtime,
    apply_work_item_contract_amendment, revalidate_contract_amendment,
};
pub(crate) use amendment::{
    contract_amendment_verification_started, validate_contract_amendment_revalidation_ready,
};
pub(super) use archived_verification_admission::archived_verification_recovery_authorization_request;
pub(crate) use archived_verification_admission::archived_verification_recovery_state;
pub use archived_verification_admission::{
    ArchivedContractRevalidationRequest, ArchivedVerificationRecoveryEvidence,
    ArchivedVerificationRecoveryReceipt, ArchivedVerificationRecoveryRequest,
    record_archived_verification_recovery_with_runtime,
    require_archived_verification_recovery_preconditions,
    revalidate_archived_work_item_with_caller, revalidate_archived_work_item_with_runtime,
};
use archived_verification_admission::{
    archived_verification_recovery_error, load_archived_verification_recovery_context,
    validate_archived_verification_recovery_candidate,
};
pub(super) use archived_verification_publication::{
    ArchivedVerificationNode, require_protected_archived_verification_start_under_lock,
};
pub use archived_verification_publication::{
    ArchivedVerificationRunPermit, prepare_protected_archived_verification_run,
    record_archived_verification_recovery_from_run,
    record_archived_verification_recovery_with_caller,
    require_protected_archived_verification_start,
};
use checkpoint::{
    append_checkpoint_evidence, checkpoint_passed_check_count, checkpoint_required_check_names,
    synchronize_scenario_coverage_projection,
};
pub use checkpoint::{checkpoint_work_item, checkpoint_work_item_with_caller};
#[cfg(test)]
use cross_checkout_closeout::{
    CloseoutRecoveryStep, build_closeout_recovery_plan, closeout_recovery_error,
    closeout_recovery_origin, closeout_recovery_receipt, recover_cross_checkout_closeout_with_hook,
};
pub(super) use cross_checkout_closeout::{
    closeout_recovery_payload_matches, legacy_source_history_inventory,
};
pub use cross_checkout_closeout::{
    plan_cross_checkout_closeout_recovery, recover_cross_checkout_closeout,
};
#[cfg(test)]
use finish::snapshot_finish_artifact;
pub use finish::{finish_work_item, finish_work_item_with_caller, finish_work_item_with_runtime};
use legacy_successor::validate_legacy_successor_terminal_evidence;
pub use legacy_verification::record_verification;
pub(crate) use local_evidence::local_profile_cache_requires_fresh;
use local_evidence::{
    local_fact_has_execution_pair, local_historical_parent_reuse_valid, local_receipt_records_match,
};
pub(super) use local_node::read_local_json_directory;
pub use local_node::{
    LocalNodeCandidate, LocalNodeDecision, LocalNodeExecutionContext, LocalRunAttemptWrite,
    LocalVerificationRunIdentity, plan_local_node_reuse, require_local_node_candidates_current,
    require_local_node_candidates_current_in_run,
    reuse_frozen_local_node_in_run_with_task_authorization,
    reuse_local_node_in_run_with_task_authorization, reuse_local_node_with_task_authorization,
};
pub(crate) use local_node::{
    capture_local_node_input, local_node_fact_links, publish_validated_local_node,
};
use local_node::{
    local_causal_gap, local_dependency_reuse_supported, local_facts, local_node_error,
    local_observation_matches, local_parent_inventory_valid, local_run_completed,
    local_run_parent_binding_matches, successful_local_record,
};
pub(super) use preflight::current_preflight_supports_knowledge_advice;
pub use preflight::{
    preflight_activation_recovery_with_caller, preflight_work_item, preflight_work_item_report,
    preflight_work_item_with_caller, preflight_work_item_with_runtime,
    preflight_work_item_with_runtime_report, preflight_work_item_with_synced_scope,
    preflight_work_item_with_task_authorization,
};
#[cfg(test)]
use preflight::{raw_preflight_decision, update_preflight_summary};
use preflight_binding::require_green_or_yellow_preflight_governance;
pub(super) use preflight_binding::{
    contract_digest, contract_digest_for_evidence, decision_state_name,
};
use processes::work_item_artifact_path_optional;
pub(super) use processes::{
    ACTIVE_PROCESS_CLEANUP_SCOPE, record_process_results, record_process_start,
    work_item_artifact_path,
};
pub use processes::{work_item_process_cleanup_report, work_item_process_cleanup_with_caller};
use recovery_admission::{
    LegacyTerminalArchiveCapture, RecoveryPredecessor, existing_active_successor_binding,
    recovery_path_successor_receipt, reject_current_task_outcome_markers_in_legacy_archive,
    validate_recovery_bindings,
};
pub(super) use recovery_admission::{
    RECOVERY_DECISION_INVALID, recovery_decision_error, validate_archived_revalidation_evidence,
    validate_recovery_predecessor_bindings, validate_recovery_successor_binding,
};
pub(crate) use recovery_admission::{
    require_current_retry_recovery_binding, supersede_contract_matches,
};
#[cfg(test)]
use retry::prepare_retry_summary;
use retry::{
    preserve_task_outcome_projection_predecessor, project_committed_retry, publish_retry_decision,
    versioned_recovery_path,
};
pub use selected_lineage::selected_successor_lineage_recovery_resolves_pending_close;
use selected_lineage::validate_selected_successor_lineage_binding;
use start::{
    CommonScaffoldIntent, ContractScaffoldInput, SCAFFOLD_INTENT_LIMIT, prepare_work_item_scaffold,
    require_finish_bound_usage_origin, scaffold_intent_path, scaffold_record_bytes,
};
#[cfg(test)]
use start::{PREPARED_START_STATUS_FAULT, observe_prepared_checkpoint_status};
pub(super) use start::{
    discard_terminal_finish_bound_usage_origin, exact_native_activation_scaffold_origin,
    retire_exact_closed_usage_origin,
};
pub use start::{
    scaffold_work_item, start_work_item, start_work_item_prepared, start_work_item_with_options,
    start_work_item_with_options_and_runtime, start_work_item_with_preparation,
    start_work_item_with_preparation_and_caller,
    start_work_item_with_preparation_and_cleanup_discovery,
    start_work_item_with_preparation_and_hosted_handoff, start_work_item_with_synced_scope,
    work_item_start_advisory,
};
#[cfg(all(test, target_os = "linux"))]
use successor::EXIT_AT_RETRY_WRITE;
pub(super) use successor::recovery_link_owner_baseline;
use successor::require_recovery_decision_authority;
#[cfg(test)]
use successor::{EXIT_AT_SUCCESSOR_WRITE, SuccessorWritePoint, successor_intent_path};
#[cfg(test)]
use successor::{RetryWritePoint, retry_write_point};
pub use successor::{
    record_recovery_decision, record_recovery_decision_with_caller,
    record_selected_successor_lineage_recovery,
    record_selected_successor_lineage_recovery_with_caller, reopen_archived_work_item_with_caller,
};
pub(crate) use verification_attempt::CurrentVerificationAttemptProjection;
use verification_attempt::{
    CurrentVerificationAttemptObservations, contract_execution_scope_digest,
    observed_attempt_command_result, persist_verification_attempt_internal,
    select_current_verification_attempt_observations, summarize_cleanup_unknown_command_results,
    verification_attempt_content_digest_matches,
};
#[cfg(test)]
use verification_attempt::{
    VerificationAttemptCandidate, select_current_verification_attempt_projection,
};
pub use verification_attempt::{
    load_reusable_verification_attempt, persist_verification_attempt,
    persist_verification_attempt_superseding,
};
#[cfg(test)]
use verification_attempt_projection::FAIL_ATTEMPT_ADVISORY_READ;
pub(crate) use verification_attempt_projection::{
    VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE, VerificationAttemptAdvisory,
    current_verification_attempt_projection,
};
#[cfg(all(test, unix))]
use verification_checkpoint::BEFORE_EXECUTION_CHECKPOINT_PUBLISH;
use verification_checkpoint::VERIFICATION_ATTEMPT_SCHEMA_VERSION;
pub(crate) use verification_checkpoint::VerificationExecutionCheckpoint;
pub use verification_checkpoint::VerificationRunCheckpoint;
#[cfg(test)]
use verification_publication::{
    BEFORE_VERIFICATION_PUBLICATION, MAX_RECOVERY_PROJECTION_MESSAGE_BYTES,
    MAX_RECOVERY_UNKNOWN_DIAGNOSTIC_BYTES, bounded_recovery_projection_message,
    bounded_recovery_unknowns, recovery_projection_rejection,
    refresh_active_outcome_after_recovery_verification,
};
#[cfg(all(test, target_os = "linux"))]
use verification_publication::{EXIT_AT_PUBLICATION, LEGACY_PUBLICATION_FIXTURE, PublicationPoint};
use verification_publication::{
    MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES, MAX_VERIFICATION_ATTEMPT_RECORD_BYTES,
    bind_typed_verification_receipt, truncate_diagnostic_text,
};
pub(super) use verification_publication::{
    SignedHistoricalVerificationObservation, project_signed_historical_first_verification,
};
pub use verification_publication::{
    record_existing_verification_attempt, record_verification_with_attempt,
    record_verification_with_caller, record_verification_with_runtime,
    record_verification_with_snapshot, verification_pending_attempt_hint,
};
#[cfg(test)]
pub(super) use verification_publication::{
    verification_after_fence, verification_before_fence, verification_file_staged,
    verification_generation_selected, verification_report_projected,
};

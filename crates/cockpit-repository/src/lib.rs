use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions as CapOpenOptions};
use chrono::{DateTime, Utc};
use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
use cockpit_core::authorized_scope::{
    decide_path_scope, exact_path_is_under_prefix, normalized_scope_pattern, path_membership,
    scope_pattern_has_glob, scope_pattern_is_unsafe, simple_scope_prefix,
    static_prefixes_are_disjoint, static_scope_prefix,
};
use cockpit_core::{
    ActionKind, AuthorityState, DecisionState, Digest, EvidenceState, GovernanceDecision,
    GovernanceInput, evaluate,
};
use cockpit_git::{ChangeContentState, ChangeKind, RepositorySnapshot};
use cockpit_protocol::{
    ActiveWorkItemRetirementArtifact, ActiveWorkItemRetirementReceipt,
    ActiveWorkItemRetirementRequest, AdopterCapabilityState, AdopterCapabilityTruth,
    AgentAdapterCompatibility, AgentInterfaceAvailability, AgentInterfaceManifest, AgentInterfaces,
    AgentRootBinding, ApprovalMode, AuditEvent, AuditExportManifest, CapabilityConfidence,
    CapabilityExclusion, CapabilityOwnership, CapabilityTruth, CapabilityTruthRegistry,
    CheckpointEvidence, ConcurrencyBoundary, Contract, DataClassification, DelegatedEvidence,
    DelegatedEvidenceObservation, DelegatedEvidenceObservationReceipt,
    DelegatedEvidenceObservationSelector, DelegatedEvidenceReceipt, DiagnosisState,
    EvidenceAssurance, EvidenceDisposition, EvidenceDispositionItem, EvidencePersistence,
    EvidenceRetention, EvidenceRetentionPolicy, EvidenceValidity, FactOrigin,
    FinalizationErrorCode, GovernanceCost, GovernancePolicy, GovernancePolicyDocument,
    HumanBenefitReport, HumanDecision, OutcomeClaim, OutcomeReleaseProjection,
    OutcomeReportBindings, OutcomeReportSections, OutcomeState, OutcomeV2,
    PARALLEL_SLOT_LEASE_SCHEMA_VERSION, ParallelSlotLease, PerformanceCounters,
    PerformanceDiagnosis, PerformancePhase, PolicyLayer, ProjectGovernanceProjection,
    QualityCommand, RecoveryDecisionReceipt, RepositoryConfig, ResourceFinalizationContext,
    ResourceFinalizationReceipt, ResourceFinalizationTransitionReceipt, RuntimeContext,
    SchemaMigrationStep, SelectedSuccessorLineageRecoveryReceipt, TaskOutcomeEvent,
    TaskOutcomeReport, TruthState, VerificationStage, VerificationTier, WorkItemActionExplanation,
    WorkItemActionIssue, WorkItemActionIssueKind, WorkItemAdmissionState, WorkItemCompatibility,
    WorkItemEvidenceFreshness, WorkItemIntelligence, WorkItemStatusIndex, WorkItemStatusIndexEntry,
    WorkItemStatusSnapshot, default_repository_schema_version, merge_policy_layers,
    repository_schema_migration_chain, validate_evidence_retention, validate_protocol_version,
    validate_resource_finalization_receipt_for, validate_selected_successor_lineage_recovery,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as ShaDigest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;

mod action_admission;
mod test_finding_review;
mod tracked_development_base;
pub use test_finding_review::{
    TestFindingDecision, TestFindingDisposition, TestFindingEligibility,
    TestFindingEligibilityFacts, TestFindingItem, TestFindingPlan, classify_test_finding,
    plan_work_item_test_finding_review, validate_test_finding_decision,
};
pub use tracked_development_base::development_base_choices;
mod archived_reopen;
pub use archived_reopen::{
    DelegatedObservationUnavailable, DelegatedReopenAttempt, DelegatedReopenDestination,
    DelegatedReopenObservation, DelegatedReopenObservationPort, DelegatedReopenPlan,
    DelegatedReopenRun, DelegatedReopenRunState, DelegatedReopenTargetIntent,
    DelegatedReopenTargetKind, GithubQuery, QueryFailure, prepare_delegated_archived_reopen,
    prepare_delegated_archived_reopen_with_observer, record_reopen_delegation,
    reopen_archived_work_item, reopen_archived_work_item_delegated,
    reopen_archived_work_item_delegated_with_test_hooks, reopen_archived_work_item_with_test_hooks,
    resume_delegated_archived_reopen, resume_delegated_archived_reopen_with_observer,
    review_scope_amendment_delegated,
};
mod audit_query;
mod authorization_rules;
mod ci_admission;
mod collaboration;
mod composition_egress;
pub use composition_egress::{
    composition_invocation_refused, composition_mutation_response,
    composition_scope_conflict_response,
};
mod coordination_egress;
pub use coordination_egress::coordination_mutation_response;
mod composition_scope_store;
mod contract_amendment;
mod coordination_store;
mod documentation_status;
mod evidence_store;
mod execution_context;
mod final_effect_authority;
mod governance_controls;
mod historical_compatibility;
mod knowledge_projection;
mod legacy_closeout_source;
mod registered_worktree_evidence;
#[doc(hidden)]
pub use legacy_closeout_source::read_install_source_project_digest;
#[cfg(windows)]
pub use legacy_closeout_source::read_pinned_directory_identity;
mod lifecycle;
pub mod ordinary_successor_state;
pub mod pending_parity;
mod promotion_evidence_input;
mod promotion_selection;
mod promotion_terminal;
pub use lifecycle::{work_item_process_cleanup_report, work_item_process_cleanup_with_caller};
mod material_candidate_freeze;
pub use material_candidate_freeze::{
    freeze_local_material_candidate, plan_local_material_candidate,
    preserve_local_material_recovery,
};
mod historical_material_finalization_rule;
pub mod managed_git_effect_audit;
mod material_review;
mod material_source_inventory;
mod observation_ledger;
mod outcome_render;
mod parallel_slot_rule;
mod project_governance;
mod resource_claim_rule;
mod resource_lifecycle;
mod retirement_archive;
mod review_ledger;
pub mod rule_runtime_attempt_journal;
pub mod rule_supervisor_grants;
pub mod rule_supervisor_peer;
pub mod rule_supervisor_transport;
mod rust_material;
mod rust_source_comments;
mod scope_observation;
pub mod superseded_review;
#[cfg(all(test, windows))]
mod test_windows_junction;
pub use rust_source_comments::{CommentScanError, rust_source_comment_and_doc_ranges};
mod cleanup_recheck;
pub use cleanup_recheck::hosted_handoff::{
    HostedHandoffObserver, HostedHandoffRecheck, HostedHandoffRegistration, hosted_handoff_status,
    register_hosted_handoff,
};
mod raw_work_item_records;
pub use raw_work_item_records::{
    RawWorkItemListing, RawWorkItemRecords, get_raw_work_item, list_raw_work_items,
};

pub fn local_cleanup_discovery_needs_refresh(root: &std::path::Path) -> bool {
    cleanup_recheck::cleanup_discovery_needs_refresh(root)
}

pub fn refresh_local_cleanup_discovery(root: &std::path::Path) -> Result<(), ObserverError> {
    cleanup_recheck::refresh_cleanup_discovery(root)
}

pub fn recheck_hosted_cleanup_in_worker(
    root: &std::path::Path,
    request: &cockpit_protocol::CleanupWorkerRequest,
    runtime: &RuntimeContext,
    observer: &HostedHandoffObserver<'_>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(&request.current_work_item)?;
    let provider =
        cleanup_recheck::observe_bound_provider_cleanup_in_worker(root, request, runtime);
    let hosted = cleanup_recheck::hosted_handoff::recheck_after_start(
        root,
        &request.current_work_item,
        runtime,
        request.caller.as_ref(),
        observer,
    );
    Ok(serde_json::json!({"providerCleanup": provider, "hostedHandoff": hosted}))
}

pub fn reconcile_local_cleanup_in_worker(
    root: &std::path::Path,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    refresh_local_cleanup_discovery(root)?;
    serde_json::to_value(cleanup_recheck::observe_local_cleanup_in_worker(
        root, runtime,
    ))
    .map_err(|source| ObserverError::State {
        path: root.into(),
        message: format!("encode cleanup observation: {source}"),
    })
}
mod status_projection;
mod task_authorization;
pub use task_authorization::{
    InitialOwnerBatchPlan, InitialOwnerBatchPlanRequest, InitialOwnerBatchReviewRequest,
    InitialOwnerBatchReviewResult, plan_initial_owner_batch, record_initial_owner_batch,
};
pub mod logical_retirement;
mod repository_file_size;
mod usage;
mod usage_import;
pub mod verification_admission;
mod verification_restart_rule;

pub(crate) fn bound_linux_timeout_wait(
    record: &cockpit_verification::VerificationExecutionRecord,
) -> bool {
    verification_restart_rule::owned_timeout_wait_is_bound!(
        cfg!(target_os = "linux"),
        record,
        cockpit_verification::ObservedCommandResult::Failed
    )
}

pub use repository_file_size::assess_repository_file_sizes;
mod linked_implementer_delivery;
mod verification_input_observation;
mod verification_use_case;
pub use linked_implementer_delivery::LinkedImplementerRecipient;
#[cfg(windows)]
mod windows_unc_checkout;
pub use verification_use_case::{
    ActiveDeclaredPreflight, AggregatePermit, BoundOrdinaryExecutionOutcome,
    BoundOrdinaryHandoffInput, DeclaredVerificationCommandSet, DeclaredVerificationHandoffError,
    DeclaredVerificationPreflightInput, DeclaredVerificationPurpose,
    FrozenDeclaredVerificationPlan, LocalVerificationRequestSchedule,
    ResolvedDeclaredVerificationCommand, UnboundVerificationExecutionInput,
    UnboundVerificationPermit, VerificationAttemptOutcome, VerificationCommandExecutionInput,
    VerificationCommandExecutionMode, VerificationRouteResolutionInput, aggregate_bound_ordinary,
    check_declared_verification_preconditions, detect_default_verification_commands,
    execute_bound_ordinary, execute_unbound_verification_command, execute_verification_command,
    merge_raw_verification_runs, normalize_explicit_work_item_verification_commands_for_preflight,
    record_bound_ordinary_handoff, record_bound_ordinary_mcp,
    resolve_declared_verification_commands, resolve_verification_route_for_execution,
    reuse_bound_ordinary, schedule_local_verification_request,
    try_plan_current_declared_local_node,
};
#[cfg(windows)]
pub use windows_unc_checkout::{
    UncCheckoutObservation, copy_unc_install_checkout, observe_local_install_worktree,
    observe_unc_checkout,
};

pub use ci_admission::archive::{
    EvidenceArchiveError, MAX_EVIDENCE_ARCHIVE_BYTES, MAX_EVIDENCE_ARCHIVE_ENTRIES,
    MAX_EVIDENCE_ARCHIVE_ENTRY_BYTES, MAX_EVIDENCE_EXPANDED_BYTES, MAX_EVIDENCE_EXPANSION_RATIO,
    MAX_EVIDENCE_NODE_CLAIMS, UntrustedEvidenceArchiveInspection, UntrustedEvidenceArchiveMember,
    UntrustedPortableArchiveInspection, inspect_untrusted_evidence_archive,
    inspect_untrusted_portable_archive,
};
pub use ci_admission::plan_portable_evidence;

pub use material_review::{
    MaterialReviewDecisionValidationError, MaterialReviewEntry, MaterialReviewRequest,
    MaterialReviewRequestError, material_review_request, plan_work_item_material_review,
    record_work_item_material_review, record_work_item_material_review_with_caller,
    validate_material_review_decision,
};
pub use review_ledger::{record_review_correction, review_correction_events};
pub use rust_material::MaterialUnknownCause;
use rust_material::{
    RustMaterialAssessment, RustMaterialDiagnosis, contains_strong_instruction_injection,
    diagnose_rust_material,
};

pub use action_admission::{
    require_current_action_admission, require_current_action_admission_with_caller,
};
pub use audit_query::{export_audit_events_filtered, query_audit_events};
pub use collaboration::{
    CollaborationAction, CollaborationActionKind, CollaborationAdmission,
    CollaborationExecutionError, CollaborationOutcomeProjection, CollaborationProjection,
    CompositionLaunchOptions, acknowledge_pause, admit_collaboration_action,
    collaboration_outcome_projection, collaboration_projection, pause_unknown_composition,
    publish_outcome, recover_impact, refresh_and_admit_collaboration_action,
    refresh_dependency_state, release_resources, report_impact, request_safe_pause,
    reserve_resources, resume_and_re_evaluate, run_admitted_composition,
    run_admitted_composition_supervisor, run_admitted_composition_with_retry,
    run_admitted_composition_with_supervisor_executable, run_composition_supervisor_stdio,
    track_unknown_composition,
};
pub use contract_amendment::{
    ContractAmendmentChangedValue, ContractAmendmentReceipt,
    apply_work_item_contract_amendment_with_synced_scope, plan_activation_recovery,
    read_work_item_contract_amendments, record_activation_recovery,
    record_activation_recovery_from_input, render_activation_recovery_prompt,
};
pub use coordination_store::{
    CoordinationError, CoordinationInspection, CoordinationStore, LogicalResourceRetirementReceipt,
    RecoveryReport,
};
pub use documentation_status::{
    check_documentation_status_consistency, retirement_receipt_projection,
};
pub use evidence_store::{
    ReceiptStoreBinding, ReceiptStoreLoad, ReceiptStoreWrite, load_reusable_receipt,
    persist_reusable_receipt,
};
use evidence_store::{
    create_and_open_cap_directory, open_cap_directory_nofollow_strict, open_or_create_cap_nofollow,
    read_cap_file_nofollow_bounded, valid_sha256_digest,
};
pub use execution_context::{
    ObservationConsistency, ObservationContext, ObservationPhase, RepositoryExecutionContext,
    RuntimeSession, VerificationContextInput, VerificationReuseAssessment,
    VerificationReuseAuthorization, assess_verification_reuse,
};
use execution_context::{
    VerificationIdentityCost, assess_verification_reuse_measured,
    build_repository_verification_command, effective_verification_timeout_seconds,
    refresh_verification_context, resolved_executable_identity, valid_git_object_id,
};
#[cfg(test)]
use execution_context::{
    effective_verification_environment, execution_environment_digest_from_values,
};
pub use governance_controls::*;
pub use promotion_evidence_input::{closed_promotion_candidates, read_promotion_evidence_input};
#[doc(hidden)]
pub use promotion_selection::hosted_ordinary_archived_governance_inventory;
pub use promotion_selection::{
    DirectAttachedGovernanceScope, DocumentationProjectionCandidate,
    GovernanceDocumentationProjectionBatch, PromotionCheckAllFailure, PromotionRead,
    check_all_promotion_documents, direct_attached_governance_scope,
    governance_integrity_inventory, governance_integrity_inventory_with_pending_parity,
    is_source_only_governance_repository, ordinary_archived_governance_inventory,
    ordinary_local_active_governance_inventory, read_promotion_policy, select_closed_promotion,
    select_governance_documentation_projection, source_only_governance_ledger_findings,
};
pub use promotion_terminal::{
    PromotionTerminalError, check_promotion_documents, promote_promotion_documents,
    validate_promotion_terminal,
};
#[cfg(windows)]
pub use registered_worktree_evidence::open_windows_output_directory;
pub use task_authorization::{
    assess_task_authorization, inspect_task_authorization_batch_check_outcome,
    inspect_task_authorization_batch_member, prepare_task_authorization_batch_manifest,
    record_task_authorization_batch_check_outcome, record_task_authorization_batch_review,
    reserve_task_authorization_batch_check_attempt, reserve_task_authorization_batch_start,
    task_authorization_timeout, terminate_task_authorization_batch_member,
};

pub fn record_work_item_governance_controls(
    root: &Path,
    work_item_id: &str,
    controls: &serde_json::Value,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let entry_exists = |path: &Path| match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(ObserverError::Read {
            path: path.into(),
            source,
        }),
    };
    for suffix in ["activation-transition", "activation-recovery"] {
        if entry_exists(&root.join(format!(".ai/evidence/{work_item_id}.{suffix}")))? {
            return Err(ObserverError::State { path: root, message: "activation continuity controls require the current Runtime entry point; raw controls cannot record recovery".into() });
        }
    }
    let summary_path = root.join(format!(".ai/work-items/active/{work_item_id}.summary.json"));
    if read_json(&summary_path).is_ok_and(|summary| {
        !summary["activationContinuity"].is_null() || !summary["activationRecovery"].is_null()
    }) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "activation continuity controls require the current Runtime entry point"
                .into(),
        });
    }
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    if entry_exists(&contract_path)? {
        let history = contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?;
        let digest = contract_digest(&contract_path)?;
        contract_amendment::validate_transition_chain(
            &root,
            work_item_id,
            &history,
            Some(&digest),
        )?;
    }
    governance_controls::record_work_item_governance_controls(&root, work_item_id, controls)
}
pub(crate) use historical_compatibility::{
    canonical_close_decisions, close_decision_is_valid_for_status,
    infer_legacy_shared_worktree_retained, is_canonical_close_decision,
    legacy_verification_evidence, load_recovery_decision, load_recovery_decision_with_path,
    read_and_validate_recovery_decision, recovery_decision_candidate_paths,
};
pub use knowledge_projection::{
    generate_knowledge, generate_knowledge_v2, implementation_approach,
    implementation_approach_read_only, query_archive_experience,
};
pub use legacy_closeout_source::{
    plan_legacy_closeout_source, read_legacy_closeout_source_input, record_legacy_closeout_source,
    validate_legacy_closeout_source_wire,
};
pub use lifecycle::*;
mod execution_checklist;
pub use execution_checklist::{
    ExecutionChecklist, PrePushRegressionPlan, pre_push_regression_plan,
};
pub(crate) use lifecycle::{
    RECOVERY_DECISION_INVALID, contract_digest, contract_digest_for_evidence,
    current_verification_attempt_projection, decision_state_name, recovery_decision_error,
    validate_archived_revalidation_evidence, validate_recovery_predecessor_bindings,
    validate_recovery_successor_binding, work_item_artifact_path,
};
pub use outcome_render::{
    ArchiveOutcomeTransport, FinalizationProjection, HumanDecisionProjection,
    OUTCOME_DELIVERY_MAX_SEGMENT_CHARS, OUTCOME_DELIVERY_SCHEMA_VERSION, OutcomeAssemblyMetadata,
    OutcomeRenderInput, OutcomeRenderView, WorkItemOutcomeSnapshot, observe_work_item_outcome,
    outcome_render_input, outcome_render_input_from_outcome, outcome_render_input_with_runtime,
    prepare_archive_outcome_delivery, prepare_archive_outcome_transport, read_work_item_outcome,
    render_collaboration_outcome, render_full_human_outcome, render_human_outcome,
    render_human_outcome_with_timezone, render_human_outcome_with_view,
};
pub use project_governance::*;
pub use resource_lifecycle::{
    OrdinaryCleanupContinuation, OrdinaryCleanupInvocation, OrdinaryCleanupObservation,
    OrdinaryCleanupObservationOrigin, OrdinaryCleanupReceipt, OrdinaryCleanupResult,
    ReleaseArchiveProviderEvidence, historical_finalization_recovery_plan,
    ordinary_cleanup_continuation_with_caller, plan_resource_finalization,
    plan_resource_finalization_with_caller, plan_resource_finalization_with_runtime,
    record_historical_finalization_recovery, record_historical_finalization_recovery_with_caller,
    record_ordinary_cleanup_with_caller, record_ordinary_cleanup_with_runtime,
    record_resource_finalization, record_resource_finalization_with_caller,
    record_resource_finalization_with_gitlab_observer, resume_ordinary_cleanup_with_caller,
    validate_local_archive_transition, validate_release_archive_git_binding,
    validate_release_archive_transition, verify_resource_finalization,
    verify_resource_finalization_with_caller,
};
pub(crate) use resource_lifecycle::{
    archived_contract_digest, capture_ordinary_cleanup_binding,
    closed_finalization_projection_kind, effective_resource_context,
    ensure_resource_finalization_base_binding, git_worktree_records,
    ordinary_cleanup_binding_from_decision, ordinary_cleanup_receipt_head,
    read_resource_finalization_receipt, read_resource_finalization_transition,
    resolve_resource_finalization_head, resolve_resource_finalization_head_with_index,
    resource_cleanup_completion_state, resource_finalization_decision_path,
    validate_historical_finalization, verify_resource_finalization_internal,
};
pub use status_projection::{
    ArchivedDecisionProjection, archived_decision_projection, status, status_with_runtime,
    work_item_status_index_with_runtime, work_item_status_snapshot_with_runtime,
};
use status_projection::{
    discover_worktree_layout, historical_finalization_inventory,
    recovery_successor_resolves_pending_close, repository_readiness, unclosed_archived_work_items,
};
pub use usage::{
    query_work_item_usage, read_work_item_usage, read_work_item_usage_receipts,
    record_work_item_usage,
};
pub use usage_import::import_work_item_usage;

static NEXT_ATOMIC_WRITE_ID: AtomicU64 = AtomicU64::new(0);
static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);
const MAX_RECEIPT_INDEX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REUSABLE_RECEIPT_BYTES: u64 = 1024 * 1024;
const MAX_VERIFICATION_IDENTITY_FILE_BYTES: u64 = 1024 * 1024;
const MAX_EXTERNAL_EVIDENCE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguageSignal {
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Go,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildSystem {
    Cargo,
    Npm,
    Poetry,
    Go,
    Make,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryObservation {
    pub snapshot_digest: Digest,
    pub dependency_fingerprint: Digest,
    pub languages: Vec<LanguageSignal>,
    pub build_systems: Vec<BuildSystem>,
    pub test_roots: Vec<String>,
    pub quality_commands: Vec<QualityCommand>,
    pub ci_surfaces: Vec<String>,
    pub critical_domains: Vec<String>,
    pub files_read: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_configuration: Vec<String>,
    #[serde(default)]
    pub cache_hit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EvolutionClass {
    L0,
    L1,
    L2,
    L3,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionEvent {
    pub class: EvolutionClass,
    pub event_type: String,
    pub path: String,
    pub action: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileUpdateProposal {
    pub from_profile_version: u64,
    pub candidate: String,
    pub reason: String,
    pub requires_human_confirmation: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AttachedProfile {
    pub profile_version: u64,
    pub repository_id: String,
    #[serde(default = "default_repository_schema_version")]
    pub repository_schema_version: u32,
    pub state: String,
    #[serde(default)]
    pub profile_digest: Option<Digest>,
    pub tests: Vec<QualityCommand>,
    pub build_systems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepositoryVerificationPolicy {
    ProfileAuthorized,
    NeverReuse,
    Protected(cockpit_verification::ProtectedGateClass),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryVerificationRequest {
    pub node_id: String,
    pub program: String,
    pub args: Vec<String>,
    pub scope: Vec<String>,
    pub stage: String,
    pub runner: String,
    pub runtime_digest: String,
    pub base_commit: Option<String>,
    pub workers: usize,
    pub work_item_id: Option<String>,
    pub timeout_seconds: Option<u64>,
    pub policy: RepositoryVerificationPolicy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryVerificationRun {
    pub receipt: cockpit_verification::VerificationReceipt,
    pub final_snapshot: RepositorySnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepositoryVerificationPlan {
    pub requests: Vec<RepositoryVerificationRequest>,
    pub coverage_manifest: Option<cockpit_verification::VerificationCoverageManifest>,
}

fn validate_verification_request(
    root: &Path,
    request: &RepositoryVerificationRequest,
) -> Result<VerificationStage, ObserverError> {
    let stage = VerificationStage::parse(&request.stage).map_err(|error| ObserverError::State {
        path: root.to_path_buf(),
        message: error,
    })?;
    if stage.requires_base_revision()
        && request
            .base_commit
            .as_deref()
            .is_none_or(|value| !valid_git_object_id(value))
    {
        return Err(ObserverError::State {
            path: root.to_path_buf(),
            message: format!(
                "verification stage {} requires a valid base revision",
                stage.as_str()
            ),
        });
    }
    authorize_verification_timeout(root, request)?;
    Ok(stage)
}

fn authorize_verification_timeout(
    root: &Path,
    request: &RepositoryVerificationRequest,
) -> Result<(), ObserverError> {
    let Some(timeout_seconds) = request.timeout_seconds else {
        return Ok(());
    };
    cockpit_verification::validate_timeout_seconds(timeout_seconds, &request.program).map_err(
        |error| ObserverError::State {
            path: root.to_path_buf(),
            message: error.to_string(),
        },
    )?;

    let ceiling =
        authorized_timeout_ceiling(root, request.work_item_id.as_deref(), &request.stage)?;
    match ceiling {
        Some(ceiling) if timeout_seconds <= ceiling => Ok(()),
        Some(ceiling) => Err(ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: format!(
                "verification timeout override {}s exceeds the authorized ceiling {}s",
                timeout_seconds, ceiling
            ),
        }),
        None => Err(ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: format!(
                "explicit verification timeout override {}s requires finite Contract or repository policy authorization",
                timeout_seconds
            ),
        }),
    }
}

fn authorized_timeout_ceiling(
    root: &Path,
    work_item_id: Option<&str>,
    stage: &str,
) -> Result<Option<u64>, ObserverError> {
    let (policy, operation) = if let Some(work_item_id) = work_item_id {
        validate_work_item_id(work_item_id)?;
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        let contract = read_contract(&contract_path)?;
        (
            effective_policy_for_contract(root, &contract)?,
            verification_operation_for_contract(&contract).to_owned(),
        )
    } else {
        (effective_repository_policy(root)?, "modify_source".into())
    };
    let Some(policy) = policy else {
        return Ok(None);
    };
    let Some(rule) = policy.rules.iter().find(|rule| rule.operation == operation) else {
        return Ok(None);
    };
    let Some(max_timeout_seconds) = rule
        .verification_requirement
        .as_ref()
        .and_then(|requirement| requirement.max_timeout_seconds)
    else {
        return Ok(None);
    };
    let plan =
        cockpit_verification::plan_policy_requirement(&cockpit_verification::PolicyPlannerInput {
            operation,
            stage: stage.into(),
            protected_gate: None,
            policies: vec![policy],
        })
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: error.to_string(),
        })?;
    debug_assert_eq!(
        plan.requirement.max_timeout_seconds,
        Some(max_timeout_seconds)
    );
    Ok(Some(max_timeout_seconds))
}

fn effective_repository_policy(root: &Path) -> Result<Option<GovernancePolicy>, ObserverError> {
    let Some(document) = policy_document(root)? else {
        return Ok(None);
    };
    let layers = [document.organization.as_ref(), document.project.as_ref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    merge_policy_layers(&layers)
        .map(Some)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: error.to_string(),
        })
}

pub fn plan_repository_verification(
    root: &Path,
    request: &RepositoryVerificationRequest,
) -> Result<RepositoryVerificationPlan, ObserverError> {
    let selection = execution_context::cargo_package_selection(&request.args);
    let is_workspace_route = request.program == "cargo"
        && root.join("Cargo.toml").is_file()
        && selection.workspace
        && !selection.explicit_package;
    if !is_workspace_route {
        return Ok(RepositoryVerificationPlan {
            requests: vec![request.clone()],
            coverage_manifest: None,
        });
    }

    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;

    let mut metadata_command = Command::new("cargo");
    metadata_command
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if root.join("Cargo.lock").is_file() {
        metadata_command.arg("--locked");
    }
    let metadata_output = metadata_command
        .output()
        .map_err(|error| ObserverError::State {
            path: root.join("Cargo.toml"),
            message: format!("cargo metadata could not start: {error}"),
        })?;
    if !metadata_output.status.success() {
        return Err(ObserverError::State {
            path: root.join("Cargo.toml"),
            message: format!(
                "cargo metadata failed with exit code {:?}: {}",
                metadata_output.status.code(),
                bounded_diagnostic(&metadata_output.stderr)
            ),
        });
    }
    let metadata: serde_json::Value =
        serde_json::from_slice(&metadata_output.stdout).map_err(|error| ObserverError::State {
            path: root.join("Cargo.toml"),
            message: format!("cargo metadata returned invalid JSON: {error}"),
        })?;
    let workspace_member_ids = metadata
        .get("workspace_members")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| ObserverError::State {
            path: root.join("Cargo.toml"),
            message: "cargo metadata omitted workspace_members".into(),
        })?
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect::<Option<BTreeSet<_>>>()
        .ok_or_else(|| ObserverError::State {
            path: root.join("Cargo.toml"),
            message: "cargo metadata workspace_members contained a non-string id".into(),
        })?;
    let mut workspace_members = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| ObserverError::State {
            path: root.join("Cargo.toml"),
            message: "cargo metadata omitted packages".into(),
        })?
        .iter()
        .filter_map(|package| {
            let id = package.get("id")?.as_str()?;
            if !workspace_member_ids.contains(id) {
                return None;
            }
            package.get("name")?.as_str().map(str::to_owned)
        })
        .collect::<Vec<_>>();
    workspace_members.sort();
    workspace_members.dedup();
    if workspace_members.is_empty() {
        return Err(ObserverError::State {
            path: root.join("Cargo.toml"),
            message: "cargo workspace has no package members to verify".into(),
        });
    }

    let mut requests = Vec::with_capacity(workspace_members.len());
    let mut node_ids = Vec::with_capacity(workspace_members.len());
    for member in &workspace_members {
        let mut args = Vec::with_capacity(request.args.len() + 2);
        let mut replaced_workspace = false;
        for (index, arg) in request.args.iter().enumerate() {
            if index < selection.cargo_args_len && arg == "--workspace" {
                if !replaced_workspace {
                    args.push("--package".into());
                    args.push(member.clone());
                    replaced_workspace = true;
                }
            } else {
                args.push(arg.clone());
            }
        }
        if !replaced_workspace {
            return Err(ObserverError::State {
                path: root.join("Cargo.toml"),
                message: "workspace verification route lost its --workspace selector".into(),
            });
        }
        let node_id = format!("{}-package-{member}", request.node_id);
        node_ids.push(node_id.clone());
        requests.push(RepositoryVerificationRequest {
            node_id,
            args,
            ..request.clone()
        });
    }
    let planning_args = if root.join("Cargo.lock").is_file() {
        vec![
            "metadata".into(),
            "--no-deps".into(),
            "--format-version".into(),
            "1".into(),
            "--locked".into(),
        ]
    } else {
        vec![
            "metadata".into(),
            "--no-deps".into(),
            "--format-version".into(),
            "1".into(),
        ]
    };
    // Every partitioned request runs the source program, so one pinned identity
    // gives the manifest the same command environment that execution uses.
    let manifest_identity = resolved_executable_identity(&root, &request.program);
    let coverage_manifest = cockpit_verification::VerificationCoverageManifest {
        schema_version: cockpit_verification::VERIFICATION_COVERAGE_MANIFEST_SCHEMA_VERSION,
        source_program: request.program.clone(),
        source_args: request.args.clone(),
        planning_program: "cargo".into(),
        planning_args,
        planning_processes_spawned: 1,
        metadata_digest: Digest::sha256_bytes(&metadata_output.stdout).to_string(),
        workspace_members,
        node_ids,
        command_digests: requests
            .iter()
            .map(|request| {
                execution_context::with_identity_environment(
                    build_repository_verification_command(
                        &root,
                        request,
                        None,
                        cockpit_verification::VerificationReusePolicy::NeverReuse,
                    ),
                    &root,
                    request,
                    manifest_identity.as_ref(),
                )
                .command_digest()
            })
            .collect(),
    };
    coverage_manifest
        .validate()
        .map_err(|message| ObserverError::State {
            path: root.join("Cargo.toml"),
            message,
        })?;
    Ok(RepositoryVerificationPlan {
        requests,
        coverage_manifest: Some(coverage_manifest),
    })
}

fn bounded_diagnostic(bytes: &[u8]) -> String {
    const MAX_DIAGNOSTIC_BYTES: usize = 4096;
    String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_DIAGNOSTIC_BYTES)]).into_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationRoute {
    pub work_item_id: String,
    pub operation: String,
    pub stage: VerificationStage,
    pub policy_plan: Option<cockpit_verification::PolicyVerificationPlan>,
    pub actual_tier: VerificationTier,
    pub actual_assurance: EvidenceAssurance,
    pub base_revision: Option<String>,
    pub affected_paths: Vec<String>,
    pub dependency_confidence: cockpit_verification::DependencyConfidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContractQualityGateReport {
    pub schema_version: u32,
    pub kind: String,
    pub state: String,
    pub repository_id: Digest,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub contract_file_digest: Digest,
    pub repository_snapshot_digest: Digest,
    pub base_revision: String,
    pub comparison_base_revision: String,
    pub head_revision: Option<String>,
    pub changed_paths: Vec<String>,
    pub stage: String,
    pub runner: String,
    pub operation: String,
    pub verification_tier: VerificationTier,
    pub evidence_assurance: EvidenceAssurance,
    pub dependency_confidence: cockpit_verification::DependencyConfidence,
    pub decision_state: String,
    pub blockers: Vec<String>,
    pub unknowns: Vec<String>,
    #[serde(default)]
    pub raw_scanner_unknowns: Vec<String>,
    #[serde(default)]
    pub material_manifest_digest: Option<Digest>,
    #[serde(default)]
    pub review_receipt_digest: Option<Digest>,
    #[serde(default)]
    pub review_assurance: Option<cockpit_protocol::MaterialInspectionReviewAssurance>,
    #[serde(default)]
    pub effective_unknowns: Vec<String>,
    pub required_checks: Vec<String>,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub receipt_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryReadiness {
    pub state: String,
    pub ready_on_base: bool,
    pub blockers: Vec<String>,
    pub unknowns: Vec<String>,
    pub current_branch: Option<String>,
    pub default_remote: Option<String>,
    pub default_branch: Option<String>,
    pub current_revision: Option<String>,
    pub default_revision: Option<String>,
    pub dirty_paths: Vec<String>,
    pub unclosed_archived_work_items: Vec<String>,
    #[serde(default)]
    pub historical_debt: Vec<HistoricalDebtItem>,
    #[serde(default)]
    pub orphaned_active_artifacts: Vec<String>,
    #[serde(default)]
    pub historical_finalization: Vec<HistoricalFinalizationInventoryItem>,
}

impl RepositoryReadiness {
    fn reserves_primary_checkout(&self, worktree_count: usize) -> bool {
        worktree_count > 1
            || (self.default_remote.is_some() && self.current_branch == self.default_branch)
    }

    fn current_branch_is_local_primary_base(&self) -> bool {
        self.default_remote.is_none()
            && self.default_branch.is_some()
            && self.current_branch == self.default_branch
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoricalDebtItem {
    pub work_item_id: String,
    pub category: String,
    pub assurance: String,
    pub recovery_action: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoricalFinalizationInventoryItem {
    pub work_item_id: String,
    pub state: String,
    pub assurance: String,
    pub predecessor_path: String,
    pub predecessor_digest: Option<Digest>,
    pub sequence: u64,
    pub runtime_version: Option<String>,
    pub runtime_digest: Option<Digest>,
    pub historical_kind: Option<String>,
    pub safe_actions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryStatus {
    pub protocol_version: u32,
    pub repository_schema_version: u32,
    pub repository_id: String,
    pub state: String,
    pub profile_version: u64,
    pub active_work_items: usize,
    pub archived_work_items: usize,
    #[serde(default)]
    pub active_artifacts: Vec<String>,
    #[serde(default)]
    pub orphaned_active_artifacts: Vec<String>,
    pub readiness: RepositoryReadiness,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActiveArtifactReconciliationArtifact {
    pub source_path: String,
    pub target_path: String,
    pub digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActiveArtifactReconciliationReceipt {
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub state: String,
    pub archive_manifest_path: String,
    pub moved_artifacts: Vec<ActiveArtifactReconciliationArtifact>,
    pub recorded_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryCompatibility {
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub protocol_version: u32,
    pub repository_schema_version: u32,
    pub required_repository_schema_version: u32,
    pub state: String,
    pub safe_actions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MigrationPlan {
    pub state: String,
    pub current_schema: u32,
    pub target_schema: u32,
    pub migration_type: String,
    pub planned_changes: Vec<String>,
    pub unchanged: Vec<String>,
    pub human_approval_required: bool,
    pub steps: Vec<SchemaMigrationStep>,
    #[serde(default)]
    pub historical_finalization: Vec<HistoricalFinalizationInventoryItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MigrationReceipt {
    pub schema_version: u32,
    pub migration_id: String,
    pub from_schema: u32,
    pub to_schema: u32,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub before_digest: Digest,
    pub after_digest: Digest,
    pub changes: Vec<String>,
    pub result: String,
    pub created_at: String,
    pub step: SchemaMigrationStep,
    pub chain_length: usize,
    pub preserved_evidence_digest: Digest,
    pub preserved_paths: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GovernanceSignalAssessment {
    pub untrusted_material: bool,
    pub test_weakening: bool,
    pub coverage_weakening: bool,
    pub unknowns: Vec<String>,
    pub findings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifecycleReceipt {
    pub work_item_id: String,
    pub state: String,
    pub timestamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_advisory: Option<WorkItemStartAdvisory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_discovery: Option<ArchiveCleanupDiscovery>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveCleanupDiscovery {
    PendingReindexAfterPrimaryCommit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStartAdvisory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation: Option<serde_json::Value>,
    pub schema_version: u32,
    pub repository_id: String,
    pub work_item_id: String,
    pub current_work_item_state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_checklist: Option<ExecutionChecklist>,
    pub classification: String,
    pub current_worktree: Option<WorkItemStartWorktree>,
    pub worktrees: Vec<WorkItemStartWorktree>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_branches: Vec<WorkItemStartRemoteBranch>,
    pub active_work_items: Vec<WorkItemStartObligation>,
    pub pending_cleanup: Vec<WorkItemStartObligation>,
    pub warnings: Vec<String>,
    pub conflicts: Vec<String>,
    pub unknowns: Vec<String>,
    pub next_actions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStartRemoteBranch {
    pub name: String,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStartWorktree {
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub is_primary: bool,
    pub is_current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStartObligation {
    pub work_item_id: String,
    pub state: String,
    pub contract_path: String,
    pub branch: Option<String>,
    pub worktree: Option<String>,
    pub cleanup_required: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkItemStartOptions {
    pub deliverable: Option<cockpit_protocol::WorkItemDeliverable>,
    pub task_authorization: Option<cockpit_protocol::TaskAuthorizationPolicy>,
    pub development_review: Option<cockpit_protocol::DevelopmentReviewPolicy>,
    pub scenario_coverage: Vec<cockpit_protocol::ScenarioCoverageEntry>,
    pub out_of_scope: Vec<String>,
    pub risk: String,
    pub authority: String,
    pub acceptance_criteria: Vec<String>,
    pub required_evidence_classes: Vec<String>,
    pub verification_commands: Vec<String>,
}

pub struct WorkItemStartDeclaration<'a> {
    pub work_item_id: &'a str,
    pub intent: &'a str,
    pub goal: &'a str,
    pub scope: &'a [String],
    pub options: &'a WorkItemStartOptions,
    pub sources: &'a [String],
    pub prepare: bool,
}

pub const SUPPORTED_REQUIRED_EVIDENCE_CLASS_FORMS: &[&str] = &[
    "verification",
    "verification_receipt",
    "verification-receipt",
    "delegated:<provider>",
    "delegated_evidence",
    "external_evidence",
    "custom:<label>",
];

const DEFERRED_LIFECYCLE_EVIDENCE_CLASS_NAMES: &[&str] = &[
    "hosted-ci",
    "release-preflight",
    "public-install",
    "public-upgrade",
    "release-close",
    "cleanup",
];

fn is_valid_custom_required_evidence_class(class: &str) -> bool {
    let normalized = class.trim().to_ascii_lowercase();
    !normalized.is_empty()
        && !normalized.chars().any(char::is_control)
        && !DEFERRED_LIFECYCLE_EVIDENCE_CLASS_NAMES.contains(&normalized.as_str())
}

pub fn validate_required_evidence_classes(classes: &[String]) -> Result<(), String> {
    let unsupported = classes
        .iter()
        .filter(|class| {
            let normalized = class.trim().to_ascii_lowercase();
            let built_in = matches!(
                normalized.as_str(),
                "verification"
                    | "verification_receipt"
                    | "verification-receipt"
                    | "delegated_evidence"
                    | "external_evidence"
            );
            !built_in
                && !normalized
                    .strip_prefix("delegated:")
                    .is_some_and(|provider| {
                        !provider.is_empty() && !provider.chars().any(char::is_whitespace)
                    })
                && !is_valid_custom_required_evidence_class(class)
        })
        .map(|class| class.as_str())
        .collect::<Vec<_>>();
    if unsupported.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "unsupported required evidence class(es): {}; supported forms: {}",
            unsupported.join(", "),
            SUPPORTED_REQUIRED_EVIDENCE_CLASS_FORMS.join(", ")
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkItemScaffoldFacts {
    pub repository_id: String,
    pub base_revision: String,
    pub project_profile_digest: Digest,
    pub repository_snapshot_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkItemScaffoldReceipt {
    pub work_item_id: String,
    pub disposition: WorkItemScaffoldDisposition,
    pub mode: String,
    pub contract_path: String,
    pub state: String,
    pub known_facts: WorkItemScaffoldFacts,
    pub human_input_required: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_advisory: Option<WorkItemStartAdvisory>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkItemScaffoldDisposition {
    Created,
    Recovered,
    AlreadyComplete,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationCaptureMode {
    FullCapture,
    RedactedCapture,
    DigestOnly,
    LegacyUntyped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationEvidenceV2 {
    pub protocol_version: u32,
    pub evidence_schema_version: u32,
    pub work_item_id: String,
    pub repository_id: String,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub repository_snapshot_digest: Digest,
    #[serde(default)]
    pub contract_digest: Option<Digest>,
    pub passed: bool,
    pub receipt_digest: Digest,
    pub capture_mode: VerificationCaptureMode,
    pub created_at: String,
    #[serde(default)]
    pub receipt: Option<cockpit_verification::VerificationReceipt>,
    #[serde(default)]
    pub retention: Option<EvidenceRetentionPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_admission: Option<verification_admission::VerificationAttestation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VerificationEvidenceEnvelope {
    protocol_version: u32,
    evidence_schema_version: u32,
    work_item_id: String,
    repository_id: String,
    runtime_version: String,
    runtime_digest: Digest,
    repository_snapshot_digest: Digest,
    #[serde(default)]
    contract_digest: Option<Digest>,
    passed: bool,
    receipt_digest: Digest,
    capture_mode: VerificationCaptureMode,
    created_at: String,
    #[serde(default)]
    receipt: Option<serde_json::Value>,
    #[serde(default)]
    retention: Option<EvidenceRetentionPolicy>,
    #[serde(default, rename = "verificationAdmission")]
    _verification_admission: Option<verification_admission::VerificationAttestation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerificationCheckpointFailureScope {
    NodeOnly,
    RunWide,
}

#[derive(Debug, Error)]
pub enum ObserverError {
    #[error("rule maintenance at {path} is controlled by AI Cockpit, not object-project rules")]
    ReservedProjectRuleMaintenance { path: PathBuf },
    #[error("failed to read repository entry {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("verification execution checkpoint publication failed: {source}")]
    VerificationCheckpointPublication {
        scope: VerificationCheckpointFailureScope,
        source: Box<ObserverError>,
        observation: Box<serde_json::Value>,
    },
    #[error("repository snapshot root does not match observer root")]
    SnapshotRootMismatch,
    #[error("repository protocol state error at {path}: {message}")]
    State { path: PathBuf, message: String },
    #[error(
        "the Work Item removes the declared critical path {reference:?}; update {declaration} in this submission"
    )]
    LinkedDeclarationStale {
        declaration: &'static str,
        reference: String,
        project_policy_digest: Option<Digest>,
        source_snapshot_digest: Digest,
        contract_digest: Digest,
    },
    #[error(
        "historical material digest recipe is unsupported at {path}; preserve the original evidence; do not retry this Work Item, delete resources, or close it"
    )]
    HistoricalMaterialRecipeUnsupported { path: PathBuf },
    #[error(
        "original historical archive publication authority cannot be proven at {path}; preserve the original evidence; do not retry this Work Item, delete resources, or close it"
    )]
    HistoricalArchiveAuthorityUnavailable { path: PathBuf },
    #[error("resource finalization observation error at {path} ({code:?}): {diagnostic}")]
    FinalizationObservation {
        path: PathBuf,
        code: FinalizationErrorCode,
        diagnostic: String,
    },
}

impl ObserverError {
    pub fn is_node_only_verification_checkpoint_failure(&self) -> bool {
        matches!(
            self,
            Self::VerificationCheckpointPublication {
                scope: VerificationCheckpointFailureScope::NodeOnly,
                ..
            }
        )
    }
}

fn finalization_observation_error(
    path: impl Into<PathBuf>,
    code: FinalizationErrorCode,
    error: impl std::fmt::Display,
) -> ObserverError {
    ObserverError::FinalizationObservation {
        path: path.into(),
        code,
        diagnostic: error.to_string(),
    }
}

fn path_derived_repository_id(root: &Path) -> Digest {
    Digest::sha256_bytes(root.to_string_lossy().as_bytes())
}

fn stored_repository_id(root: &Path) -> Option<Digest> {
    let config = read_governance_text(root.join(".ai/cockpit.toml")).ok()?;
    let config: RepositoryConfig = toml::from_str(&config).ok()?;
    config.repository_id.parse().ok()
}

pub fn repository_id(root: &Path) -> Digest {
    stored_repository_id(root).unwrap_or_else(|| path_derived_repository_id(root))
}

fn new_repository_id() -> Digest {
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    Digest::sha256_bytes(
        format!(
            "ai-cockpit:repository:{}:{}:{}",
            std::process::id(),
            timestamp,
            sequence
        )
        .as_bytes(),
    )
}

mod verification_cache_rule;

#[path = "repository_facade/verification_execution.rs"]
mod verification_execution;
pub(crate) use verification_execution::*;
pub use verification_execution::{
    plan_repository_verification_action, run_repository_verification_with_archived_recovery,
};

#[path = "repository_facade/repository_attachment.rs"]
mod repository_attachment;
pub(crate) use repository_attachment::*;
pub use repository_attachment::{
    AttachedCheckoutIdentity, attach, attach_with_development_base,
    attachment_requires_base_choice, observe_attached_checkout_identity,
    provide_initial_project_rule_template,
};

#[path = "repository_facade/repository_migration.rs"]
mod repository_migration;
pub use repository_migration::{
    apply_migration, compatibility_report, compatibility_report_for_managed_entry, migration_plan,
    migration_plan_with_runtime, pending_repository_migration, resume_pending_migration,
};

#[path = "repository_facade/start_admission.rs"]
mod start_admission;
pub(crate) use start_admission::*;

#[path = "repository_facade/evidence_retention.rs"]
mod evidence_retention;
pub(crate) use evidence_retention::*;
pub use evidence_retention::{
    evidence_purge_plan, read_evidence_retention_policy, set_evidence_retention_policy,
};

#[path = "repository_facade/audit_export.rs"]
mod audit_export;
pub use audit_export::export_audit_events;
pub(crate) use audit_export::*;

#[path = "repository_facade/delegated_evidence.rs"]
mod delegated_evidence;
pub(crate) use delegated_evidence::*;
pub use delegated_evidence::{
    import_delegated_evidence, import_delegated_evidence_observation, list_delegated_evidence,
    list_delegated_evidence_observations,
};

#[path = "repository_facade/source_identity.rs"]
mod source_identity;
pub use source_identity::{
    snapshot_digest, verification_input_snapshot, verification_recording_snapshot,
};

#[path = "repository_facade/verification_route.rs"]
mod verification_route;
pub(crate) use verification_route::*;
pub use verification_route::{
    effective_policy_for_contract, resolve_archived_verification_route, resolve_verification_route,
};

#[path = "repository_facade/verification_quality.rs"]
mod verification_quality;
pub(crate) use verification_quality::*;
pub use verification_quality::{
    evaluate_contract_quality_gate, require_policy_for_verification,
    require_serial_work_item_verification, require_verification_preconditions,
    require_verification_preconditions_with_caller, validate_contract_quality_gate_report,
    validate_contract_quality_gate_report_with_digest, verification_operation_for_contract,
    verification_operation_for_contract_fields,
};

#[path = "repository_facade/test_integrity_signals.rs"]
mod test_integrity_signals;
pub(crate) use test_integrity_signals::*;

#[path = "repository_facade/governance_projection.rs"]
mod governance_projection;
pub(crate) use governance_projection::*;
pub use governance_projection::{
    contract_freshness_findings, derive_governance_signals, governance_decision_for_contract,
    governance_decision_for_contract_with_runtime, governance_decision_for_observation_context,
};

#[cfg(test)]
#[path = "repository_facade/amendment_review_projection_tests.rs"]
mod amendment_review_projection_tests;

#[path = "repository_facade/material_review_projection.rs"]
mod material_review_projection;
pub(crate) use material_review_projection::*;

#[path = "repository_facade/contract_readiness.rs"]
mod contract_readiness;
pub(crate) use contract_readiness::*;

#[path = "repository_facade/verification_evidence.rs"]
mod verification_evidence;
pub(crate) use verification_evidence::*;
pub use verification_evidence::{
    evidence_state_for_contract, evidence_state_for_contract_with_runtime,
};

#[cfg(test)]
#[path = "repository_facade/historical_workspace_command_tests.rs"]
mod historical_workspace_command_tests;

#[path = "repository_facade/archive_publication.rs"]
mod archive_publication;
pub use archive_publication::{
    ArchivePublication, archive_historical_publication_with_runtime,
    archive_historical_work_item_with_runtime, archive_publication_with_caller, archive_work_item,
    archive_work_item_with_caller, archive_work_item_with_runtime,
};

#[path = "repository_facade/active_artifact_recovery.rs"]
mod active_artifact_recovery;
pub use active_artifact_recovery::{
    reconcile_active_artifacts, retire_active_work_item_with_runtime,
};

#[path = "repository_facade/work_item_archiving.rs"]
mod work_item_archiving;
pub(crate) use work_item_archiving::*;

#[cfg(test)]
#[path = "repository_facade/archive_transaction_tests.rs"]
mod archive_transaction_tests;

#[path = "repository_facade/close_usage_rule.rs"]
mod close_usage_rule;
mod retained_human_close_rule;
#[path = "repository_facade/work_item_close.rs"]
mod work_item_close;
pub(crate) use work_item_close::*;
pub use work_item_close::{
    close_work_item, close_work_item_with_decision, close_work_item_with_decision_and_runtime,
    close_work_item_with_structured_decision, close_work_item_with_structured_decision_and_runtime,
};

#[path = "repository_facade/archive_manifest.rs"]
mod archive_manifest;
pub(crate) use archive_manifest::*;

#[path = "repository_facade/archive_outcome_binding.rs"]
mod archive_outcome_binding;
pub(crate) use archive_outcome_binding::*;

#[cfg(test)]
#[path = "repository_facade/archived_outcome_revalidation_binding_tests.rs"]
mod archived_outcome_revalidation_binding_tests;

#[path = "repository_facade/historical_archive.rs"]
mod historical_archive;
pub(crate) use historical_archive::*;

#[path = "repository_facade/archive_artifact_projection.rs"]
mod archive_artifact_projection;
pub(crate) use archive_artifact_projection::*;
pub use archive_artifact_projection::{outcome_v2, outcome_v2_with_runtime};

#[path = "repository_facade/blocked_outcome.rs"]
mod blocked_outcome;
pub(crate) use blocked_outcome::*;

#[cfg(test)]
#[path = "repository_facade/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "repository_facade/task_outcome_projection_diagnostic_tests.rs"]
mod task_outcome_projection_diagnostic_tests;

#[path = "repository_facade/task_outcome.rs"]
mod task_outcome;
pub(crate) use task_outcome::*;

#[path = "repository_facade/task_outcome_events.rs"]
mod task_outcome_events;
pub(crate) use task_outcome_events::*;

#[path = "repository_facade/task_outcome_publication.rs"]
mod task_outcome_publication;
pub(crate) use task_outcome_publication::*;

#[path = "repository_facade/outcome_observation.rs"]
mod outcome_observation;
pub(crate) use outcome_observation::*;

#[path = "repository_facade/capability_diagnostics.rs"]
mod capability_diagnostics;
pub use capability_diagnostics::{
    capability_truth_registry, capability_truth_registry_with_runtime, performance_diagnosis,
};

#[path = "repository_facade/work_item_intelligence.rs"]
mod work_item_intelligence;
pub(crate) use work_item_intelligence::*;
pub use work_item_intelligence::{set_work_item_concurrency_boundary, set_work_item_intelligence};

#[path = "repository_facade/documentation_projection.rs"]
mod documentation_projection;
pub use documentation_projection::documentation_scope_requires_projection;
pub(crate) use documentation_projection::*;

#[path = "repository_facade/parallel_slot_leases.rs"]
mod parallel_slot_leases;
pub(crate) use parallel_slot_leases::*;
pub use parallel_slot_leases::{
    ParallelSlotObservation, ParallelSlotObservationStatus, acquire_parallel_slot,
    acquire_parallel_slot_with_caller, list_parallel_slots, observe_parallel_slots,
    release_parallel_slot,
};

#[path = "repository_facade/scope_compatibility.rs"]
mod scope_compatibility;
pub use scope_compatibility::work_item_compatibility;
pub(crate) use scope_compatibility::*;

fn knowledge_source_digest(archive: &Path) -> Result<String, ObserverError> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(archive).map_err(|source| ObserverError::Read {
        path: archive.into(),
        source,
    })? {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: archive.into(),
            source,
        })?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let relative = path
            .strip_prefix(archive)
            .map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?
            .to_string_lossy()
            .replace('\\', "/");
        let metadata = fs::metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.len() > MAX_RECEIPT_INDEX_BYTES {
            return Err(ObserverError::State {
                path,
                message: "knowledge source file exceeds bounded cache input".into(),
            });
        }
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        entries.push((relative, Digest::sha256_bytes(&bytes).to_string()));
    }
    entries.sort();
    Ok(
        Digest::sha256_bytes(&serde_json::to_vec(&entries).map_err(|error| {
            ObserverError::State {
                path: archive.into(),
                message: error.to_string(),
            }
        })?)
        .to_string(),
    )
}

pub fn validate_work_item_id(id: &str) -> Result<(), ObserverError> {
    if !cockpit_core::is_canonical_work_item_id(id) {
        return Err(ObserverError::State {
            path: PathBuf::from(id),
            message: "invalid work item id".into(),
        });
    }
    Ok(())
}

fn read_governance_bytes(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    let path = path.as_ref();
    match legacy_closeout_source::read_under_query(path) {
        Some(result) => result,
        None => fs::read(path),
    }
}
fn read_governance_text(path: impl AsRef<Path>) -> std::io::Result<String> {
    let path = path.as_ref();
    match legacy_closeout_source::read_under_query(path) {
        Some(result) => String::from_utf8(result?)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
        None => fs::read_to_string(path),
    }
}

fn read_json(path: &Path) -> Result<serde_json::Value, ObserverError> {
    let bytes = read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    parse_governance_json(path, &bytes)
}

fn parse_governance_json(path: &Path, bytes: &[u8]) -> Result<serde_json::Value, ObserverError> {
    reject_duplicate_json_keys(bytes).map_err(|message| ObserverError::State {
        path: path.into(),
        message: format!("invalid JSON: {message}"),
    })?;
    serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
        path: path.into(),
        message: error.to_string(),
    })
}

fn attached_profile_digest(
    profile: &AttachedProfile,
    path: &Path,
) -> Result<Digest, ObserverError> {
    let computed = cockpit_protocol::digest_json(&cockpit_protocol::ProjectProfile {
        profile_version: profile.profile_version,
        repository_id: profile.repository_id.clone(),
        tests: profile.tests.clone(),
        build_systems: profile.build_systems.clone(),
    })
    .map_err(|error| ObserverError::State {
        path: path.into(),
        message: error.to_string(),
    })?;
    if let Some(stored) = &profile.profile_digest
        && stored != &computed
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "attached profile digest does not match profile fields".into(),
        });
    }
    Ok(computed)
}

fn atomic_json(path: &Path, value: &serde_json::Value) -> Result<(), ObserverError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| ObserverError::State {
        path: path.into(),
        message: error.to_string(),
    })?;
    atomic_write(path, &bytes)
}

mod lifecycle_lock_guard;
pub(crate) use lifecycle_lock_guard::LifecycleLockGuard;
pub use lifecycle_lock_guard::archive_transaction::settle_protected_archive_journal;
pub use lifecycle_lock_guard::{WriterWaitCapture, WriterWaitSample, collect_writer_waits};
fn acquire_lifecycle_lock(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleLockGuard, ObserverError> {
    validate_work_item_id(work_item_id)?;
    lifecycle_lock_guard::acquire(root, work_item_id)
}

fn acquire_lifecycle_lock_for_existing_finish(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleLockGuard, ObserverError> {
    validate_work_item_id(work_item_id)?;
    lifecycle_lock_guard::acquire_for(
        root,
        work_item_id,
        lifecycle_lock_guard::WriterPurpose::ExactFinish,
    )
}

fn acquire_lifecycle_lock_for_authority_termination(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleLockGuard, ObserverError> {
    validate_work_item_id(work_item_id)?;
    lifecycle_lock_guard::acquire_for(
        root,
        work_item_id,
        lifecycle_lock_guard::WriterPurpose::TerminateAuthority,
    )
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), ObserverError> {
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("tmp-{}-{sequence}", std::process::id()));
    fs::write(&temporary, bytes).map_err(|source| ObserverError::Read {
        path: temporary.clone(),
        source,
    })?;
    fs::rename(&temporary, path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })
}

#[path = "repository_facade/repository_profile.rs"]
mod repository_profile;
pub use repository_profile::{
    classify_evolution, classify_profile_evolution, confirm_profile_update, observe,
    observe_attached_profile, observe_cached, observe_project_profile, profile_update_proposal,
};

#[cfg(test)]
use crate as repository;
#[cfg(test)]
#[path = "../tests/support/declared_verification_fixture.rs"]
mod declared_verification_fixture;
#[cfg(test)]
#[path = "../tests/support/host_git_config.rs"]
mod host_git_config;
#[cfg(test)]
mod native_test_verification_fixture;
#[cfg(test)]
#[path = "../tests/support/unbound_verification_fixture.rs"]
mod unbound_verification_fixture;

#[cfg(all(test, unix))]
mod verification_cache_identity_controls;

#[cfg(all(test, unix, not(target_os = "macos")))]
#[path = "repository_facade/post_prepare_identity_tests.rs"]
mod post_prepare_identity_tests;

#[cfg(test)]
#[path = "repository_facade/environment_identity_tests.rs"]
mod environment_identity_tests;

#[cfg(test)]
#[path = "repository_facade/canonical_clean_comparison_tests.rs"]
mod canonical_clean_comparison_tests;

#[cfg(test)]
#[path = "repository_facade/scope_pattern_relation_tests.rs"]
mod scope_pattern_relation_tests;

#[cfg(test)]
#[path = "repository_facade/evidence_class_stage_projection_tests.rs"]
mod evidence_class_stage_projection_tests;

#[cfg(test)]
#[path = "repository_facade/same_green_material_gate_tests.rs"]
mod same_green_material_gate_tests;

#[cfg(test)]
#[path = "repository_facade/verification_input_inventory_tests.rs"]
mod verification_input_inventory_tests;

#[cfg(test)]
#[path = "repository_facade/clean_attachment_capability_tests.rs"]
mod clean_attachment_capability_tests;

#[cfg(test)]
#[path = "repository_facade/verification_restart_admission_tests.rs"]
mod verification_restart_admission_tests;

#[cfg(test)]
#[test]
fn finish_preparation_preserves_native_report_and_event_identity() {
    let report = TaskOutcomeReport {
        file_size: None,
        format: "task-outcome".into(),
        schema_version: 1,
        work_item_id: "WI-001".into(),
        status: OutcomeState::Verified,
        human_status_color: DecisionState::Green,
        bindings: cockpit_protocol::OutcomeReportBindings {
            repository_id: "repository".into(),
            work_item_id: "WI-001".into(),
            evidence_refs: vec!["evidence.json".into()],
            repository_snapshot_digest: None,
        },
        sections: Default::default(),
        usage: None,
        release: None,
        failed_gate: None,
        recovery_condition: None,
    };
    let at = "2026-12-09T01:02:03Z";
    let path = Path::new("WI-001.events.jsonl");
    let rows = prepare_task_outcome_events(
        path,
        Vec::new(),
        TaskOutcomeEventSubject {
            repository_id: "repository",
            work_item_id: "WI-001",
        },
        &report,
        false,
        at,
        None,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(
        row.event_id,
        format!(
            "{}-0",
            event_id("completed", "Task Outcome report generated.", at)
        )
    );
    assert_eq!(row.timestamp, at);
    assert_eq!(row.evidence_refs, report.bindings.evidence_refs);
    assert!(row.related_event_ids.is_empty());
    assert!(
        prepare_task_outcome_events(
            path,
            rows,
            TaskOutcomeEventSubject {
                repository_id: "repository",
                work_item_id: "WI-001",
            },
            &report,
            false,
            at,
            None,
        )
        .unwrap_err()
        .to_string()
        .contains("already contains a completion")
    );
    let (json, markdown) = prepare_task_outcome_artifact_bytes(path, &report).unwrap();
    assert_eq!(
        json,
        serde_json::to_vec_pretty(&serde_json::to_value(&report).unwrap()).unwrap()
    );
    assert_eq!(markdown, task_outcome_markdown(&report));
}

mod core_source_coverage;
pub use core_source_coverage::observe_after_verification as observe_core_source_coverage;

pub mod governance;
pub use final_effect_authority::FinalEffectAuthorityRefusal;

#[path = "repository_facade/work_item_intake.rs"]
mod work_item_intake;
pub use work_item_intake::require_managed_work_item_deliverable;

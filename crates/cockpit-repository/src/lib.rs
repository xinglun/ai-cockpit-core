use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions as CapOpenOptions};
use chrono::{DateTime, Utc};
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
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer as _, Serialize};
use sha2::{Digest as ShaDigest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use std::ffi::OsStr;
use std::fmt;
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
    GithubQuery, QueryFailure, record_reopen_delegation, reopen_archived_work_item,
    reopen_archived_work_item_delegated, reopen_archived_work_item_delegated_with_test_hooks,
    reopen_archived_work_item_with_test_hooks, review_scope_amendment_delegated,
};
mod audit_query;
mod authorization_rules;
mod ci_admission;
mod collaboration;
mod contract_amendment;
mod coordination_store;
mod documentation_status;
mod evidence_store;
mod execution_context;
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
mod material_review;
mod observation_ledger;
mod outcome_render;
mod project_governance;
mod resource_lifecycle;
mod retirement_archive;
mod review_ledger;
mod rust_material;
mod rust_source_comments;
pub mod superseded_review;
pub use rust_source_comments::{CommentScanError, rust_source_comment_and_doc_ranges};
mod status_projection;
mod task_authorization;
mod usage;
mod usage_import;
pub mod verification_admission;
mod verification_use_case;
#[cfg(windows)]
mod windows_unc_checkout;
pub use verification_use_case::{
    DeclaredVerificationCommandSet, DeclaredVerificationHandoffError,
    DeclaredVerificationHandoffInput, DeclaredVerificationPreflightInput,
    LocalVerificationRequestSchedule, ResolvedDeclaredVerificationCommand,
    VerificationAttemptOutcome, VerificationCommandExecutionInput,
    VerificationCommandExecutionMode, VerificationRouteResolutionInput,
    check_declared_verification_preconditions, detect_default_verification_commands,
    execute_verification_command, record_declared_verification_handoff,
    resolve_declared_verification_commands, resolve_verification_route_for_execution,
    schedule_local_verification_request, try_plan_current_declared_local_node,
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
    ContractAmendmentChangedValue, ContractAmendmentReceipt, plan_activation_recovery,
    read_work_item_contract_amendments, record_activation_recovery,
    record_activation_recovery_from_input, render_activation_recovery_prompt,
};
pub use coordination_store::{
    CoordinationError, CoordinationInspection, CoordinationStore, RecoveryReport,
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
    implementation_approach_read_only,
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
    FinalizationProjection, HumanDecisionProjection, OUTCOME_DELIVERY_MAX_SEGMENT_CHARS,
    OUTCOME_DELIVERY_SCHEMA_VERSION, OutcomeAssemblyMetadata, OutcomeRenderInput,
    OutcomeRenderView, WorkItemOutcomeSnapshot, outcome_render_input,
    outcome_render_input_from_outcome, outcome_render_input_with_runtime,
    prepare_archive_outcome_delivery, read_work_item_outcome, render_collaboration_outcome,
    render_full_human_outcome, render_human_outcome, render_human_outcome_with_timezone,
    render_human_outcome_with_view,
};
pub use project_governance::*;
pub use resource_lifecycle::{
    OrdinaryCleanupObservation, OrdinaryCleanupReceipt, OrdinaryCleanupResult,
    ReleaseArchiveProviderEvidence, historical_finalization_recovery_plan,
    plan_resource_finalization, plan_resource_finalization_with_caller,
    plan_resource_finalization_with_runtime, record_historical_finalization_recovery,
    record_historical_finalization_recovery_with_caller, record_ordinary_cleanup_with_caller,
    record_ordinary_cleanup_with_runtime, record_resource_finalization,
    record_resource_finalization_with_caller, record_resource_finalization_with_gitlab_observer,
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
    let is_workspace_route = request.program == "cargo"
        && root.join("Cargo.toml").is_file()
        && request.args.iter().any(|arg| arg == "--workspace")
        && !request.args.iter().any(|arg| arg == "--package");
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
        for arg in &request.args {
            if arg == "--workspace" {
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
                build_repository_verification_command(
                    &root,
                    request,
                    None,
                    cockpit_verification::VerificationReusePolicy::NeverReuse,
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemStartAdvisory {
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
    pub mode: String,
    pub contract_path: String,
    pub state: String,
    pub known_facts: WorkItemScaffoldFacts,
    pub human_input_required: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_advisory: Option<WorkItemStartAdvisory>,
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

#[derive(Debug, Error)]
pub enum ObserverError {
    #[error("failed to read repository entry {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("verification execution checkpoint publication failed: {source}")]
    VerificationCheckpointPublication {
        source: Box<ObserverError>,
        observation: Box<serde_json::Value>,
    },
    #[error("repository snapshot root does not match observer root")]
    SnapshotRootMismatch,
    #[error("repository protocol state error at {path}: {message}")]
    State { path: PathBuf, message: String },
    #[error("resource finalization observation error at {path} ({code:?}): {diagnostic}")]
    FinalizationObservation {
        path: PathBuf,
        code: FinalizationErrorCode,
        diagnostic: String,
    },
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

struct PreparedRepositoryVerificationCommand {
    command: cockpit_verification::VerificationCommand,
    execution_identity: Option<execution_context::ResolvedExecutableIdentity>,
    context_input: VerificationContextInput,
    authorized_binding: Option<(ReceiptStoreBinding, VerificationReuseAuthorization)>,
    store_files_read: usize,
    store_unavailable_reason: Option<String>,
    executable_files_read: usize,
    executable_files_hashed: usize,
    reuse_authorization: String,
    #[cfg(all(test, unix, not(target_os = "macos")))]
    candidate_loaded: bool,
}

fn prepare_repository_verification_command(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
) -> Result<PreparedRepositoryVerificationCommand, ObserverError> {
    let mut store_files_read = 0;
    let mut store_unavailable_reason = None;
    let execution_identity = resolved_executable_identity(root, &request.program);
    let mut executable_files_read = execution_identity
        .as_ref()
        .map_or(0, |identity| identity.components.len());
    let mut executable_files_hashed = executable_files_read;
    let base_command = build_repository_verification_command(
        root,
        request,
        None,
        match &request.policy {
            RepositoryVerificationPolicy::ProfileAuthorized => {
                cockpit_verification::VerificationReusePolicy::Reusable
            }
            RepositoryVerificationPolicy::NeverReuse => {
                cockpit_verification::VerificationReusePolicy::NeverReuse
            }
            RepositoryVerificationPolicy::Protected(class) => {
                cockpit_verification::VerificationReusePolicy::Protected(class.clone())
            }
        },
    );
    let context_input = VerificationContextInput {
        program: request.program.clone(),
        args: request.args.clone(),
        command_digest: base_command.command_digest(),
        scope: request.scope.clone(),
        stage: request.stage.clone(),
        runner: request.runner.clone(),
        runtime_digest: request.runtime_digest.clone(),
        base_commit: request.base_commit.clone(),
    };
    let mut authorized_binding = None;
    #[cfg(all(test, unix, not(target_os = "macos")))]
    let mut candidate_loaded = false;
    let mut reuse_authorization = match request.policy {
        RepositoryVerificationPolicy::ProfileAuthorized => "denied:unknown".into(),
        RepositoryVerificationPolicy::NeverReuse => "not_requested".into(),
        RepositoryVerificationPolicy::Protected(_) => "protected".into(),
    };
    let command = if request.policy == RepositoryVerificationPolicy::ProfileAuthorized {
        let mut assessment_cost = VerificationIdentityCost::default();
        let assessment = assess_verification_reuse_measured(
            root,
            snapshot,
            &context_input,
            execution_identity.as_ref(),
            &mut assessment_cost,
        );
        executable_files_read = executable_files_read.saturating_add(assessment_cost.files_read);
        executable_files_hashed =
            executable_files_hashed.saturating_add(assessment_cost.files_hashed);
        match assessment {
            Ok(VerificationReuseAssessment::Authorized(authorization)) => {
                let authorization = *authorization;
                let context = authorization.context.clone();
                let binding = ReceiptStoreBinding {
                    repository_id: repository_id(root).to_string(),
                    profile_digest: context.profile_digest.clone(),
                    node_id: request.node_id.clone(),
                };
                let candidate = match load_reusable_receipt(root, &binding)? {
                    ReceiptStoreLoad::Candidate {
                        receipt,
                        files_read,
                    } => {
                        store_files_read += files_read;
                        Some(*receipt)
                    }
                    ReceiptStoreLoad::Unavailable { reason, files_read } => {
                        store_files_read += files_read;
                        store_unavailable_reason = Some(reason);
                        None
                    }
                };
                #[cfg(all(test, unix, not(target_os = "macos")))]
                let candidate_loaded_here = candidate.is_some();
                reuse_authorization = "authorized".into();
                authorized_binding = Some((binding, authorization));
                #[cfg(all(test, unix, not(target_os = "macos")))]
                {
                    candidate_loaded = candidate_loaded_here;
                }
                build_repository_verification_command(
                    root,
                    request,
                    execution_identity.as_ref(),
                    cockpit_verification::VerificationReusePolicy::Reusable,
                )
                .with_reuse_candidate(candidate, context)
            }
            Ok(VerificationReuseAssessment::Denied { reason }) => {
                reuse_authorization = format!("denied:{reason}");
                build_repository_verification_command(
                    root,
                    request,
                    None,
                    cockpit_verification::VerificationReusePolicy::NeverReuse,
                )
            }
            Err(error) => {
                reuse_authorization = format!("denied:identity_error:{error}");
                build_repository_verification_command(
                    root,
                    request,
                    None,
                    cockpit_verification::VerificationReusePolicy::NeverReuse,
                )
            }
        }
    } else {
        base_command
    };
    Ok(PreparedRepositoryVerificationCommand {
        command,
        execution_identity,
        context_input,
        authorized_binding,
        store_files_read,
        store_unavailable_reason,
        executable_files_read,
        executable_files_hashed,
        reuse_authorization,
        #[cfg(all(test, unix, not(target_os = "macos")))]
        candidate_loaded,
    })
}

pub fn plan_repository_verification_action(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    now_epoch_seconds: i64,
) -> Result<serde_json::Value, ObserverError> {
    validate_verification_request(root, request)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let snapshot_root = fs::canonicalize(&snapshot.root).map_err(|source| ObserverError::Read {
        path: snapshot.root.clone(),
        source,
    })?;
    if root != snapshot_root {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let prepared = prepare_repository_verification_command(&root, request, snapshot)?;
    let plan =
        cockpit_verification::plan_verification_commands(vec![prepared.command], now_epoch_seconds)
            .map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
    let planned = plan
        .commands()
        .first()
        .ok_or_else(|| ObserverError::State {
            path: root.clone(),
            message: "verification plan unexpectedly contained no node".into(),
        })?;
    let profile_digest = prepared
        .authorized_binding
        .as_ref()
        .map(|(binding, _)| binding.profile_digest.clone());
    let snapshot_digest = snapshot_digest(snapshot).map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    Ok(serde_json::json!({
        "nodeId": planned.command.id,
        "program": request.program,
        "args": request.args,
        "dependencies": planned.command.dependencies,
        "action": planned.action,
        "state": planned.state,
        "reason": planned.reason.code(),
        "bindingMismatches": planned.binding_mismatches,
        "receiptId": planned.receipt_id,
        "satisfiedBy": planned.satisfied_by,
        "reuseAuthorization": prepared.reuse_authorization,
        "timeoutSeconds": planned.command.timeout_seconds(),
        "identityBinding": {
            "repositoryId": repository_id(&root).to_string(),
            "repositorySnapshotDigest": snapshot_digest.to_string(),
            "runtimeDigest": request.runtime_digest,
            "commandDigest": planned.command.command_digest(),
            "profileDigest": profile_digest,
        },
        "planningElapsedMs": plan.planning_elapsed_ms(),
    }))
}

pub fn run_repository_verification(
    root: &Path,
    request: &RepositoryVerificationRequest,
) -> Result<RepositoryVerificationRun, ObserverError> {
    run_repository_verification_with_process_observer(
        root,
        request,
        |_node_id, _process_id, _started| Ok(()),
    )
}

pub fn run_repository_verification_with_process_observer<F>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    process_observer: F,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    run_repository_verification_inner(root, request, process_observer, |_| {}, None, None, None)
}

#[cfg(all(test, unix, not(target_os = "macos")))]
fn run_repository_verification_with_post_prepare<H>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    post_prepare: H,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    H: FnOnce(&PreparedRepositoryVerificationCommand),
{
    run_repository_verification_inner(
        root,
        request,
        |_node_id, _process_id, _started| Ok(()),
        post_prepare,
        None,
        None,
        None,
    )
}

pub fn run_repository_verification_with_task_authorization<F>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    process_observer: F,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    run_repository_verification_inner(
        root,
        request,
        process_observer,
        |_| {},
        Some((runtime, caller)),
        None,
        None,
    )
}

pub fn run_repository_verification_with_task_authorization_supervised<F>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    process_observer: F,
    supervisor: cockpit_verification::VerificationSupervisorLaunch,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    run_repository_verification_inner(
        root,
        request,
        process_observer,
        |_| {},
        Some((runtime, caller)),
        Some(supervisor),
        None,
    )
}

pub fn run_repository_verification_with_local_node_guard<F>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    process_observer: F,
    supervisor: Option<cockpit_verification::VerificationSupervisorLaunch>,
    context: LocalNodeExecutionContext<'_>,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    run_repository_verification_inner(
        root,
        request,
        process_observer,
        |_| {},
        Some((runtime, caller)),
        supervisor,
        Some(context),
    )
}

fn repository_task_start_gate(
    root: &Path,
    request: &RepositoryVerificationRequest,
    task_context: Option<(
        &RuntimeContext,
        Option<&cockpit_protocol::TaskAuthorizationCaller>,
    )>,
    planned_timeout: u64,
) -> cockpit_verification::ProcessStartGate {
    let root = root.to_path_buf();
    let request = request.clone();
    let task_context = task_context.map(|(runtime, caller)| (runtime.clone(), caller.cloned()));
    Arc::new(move |node_id, spawn| {
        if node_id != request.node_id {
            return Err("unexpected task verification node".into());
        }
        let Some(wi) = request.work_item_id.as_deref() else {
            return spawn();
        };
        let guard = acquire_lifecycle_lock(&root, wi).map_err(|e| e.to_string())?;
        if let Some((runtime, caller)) = &task_context {
            task_authorization::require_declared_task_command(
                &root,
                &request,
                runtime,
                caller.as_ref(),
            )
            .map_err(|e| e.to_string())?;
            if task_authorization::task_policy_configured(&root, wi).map_err(|e| e.to_string())? {
                require_current_action_admission_with_caller(
                    &root,
                    wi,
                    "run_verification",
                    runtime,
                    caller.as_ref(),
                )
                .map_err(|e| e.to_string())?;
                let available = task_authorization::task_authorization_timeout(
                    &root,
                    wi,
                    runtime,
                    caller.as_ref(),
                    planned_timeout,
                )
                .map_err(|e| e.to_string())?;
                if available < planned_timeout {
                    return Err(format!(
                        "task_authorization_remaining_time_requires_fresh_bounded_plan: planned={planned_timeout}s, remaining={available}s"
                    ));
                }
            }
        } else {
            task_authorization::reject_legacy_task_write(&root, wi).map_err(|e| e.to_string())?;
        }
        guard
            .require_subject(&root, wi)
            .map_err(|e| e.to_string())?;
        spawn()
    })
}

fn run_repository_verification_inner<F, H>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    process_observer: F,
    post_prepare: H,
    task_context: Option<(
        &RuntimeContext,
        Option<&cockpit_protocol::TaskAuthorizationCaller>,
    )>,
    process_supervisor: Option<cockpit_verification::VerificationSupervisorLaunch>,
    local_context: Option<LocalNodeExecutionContext<'_>>,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
    H: FnOnce(&PreparedRepositoryVerificationCommand),
{
    let service_started = Instant::now();
    let process_observer = Arc::new(process_observer);
    let stage = validate_verification_request(root, request)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if let Some(wi) = request.work_item_id.as_deref() {
        match task_context {
            Some((runtime, caller)) => {
                task_authorization::require_declared_task_command(&root, request, runtime, caller)?
            }
            None => task_authorization::reject_legacy_task_write(&root, wi)?,
        }
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let mut prepared = prepare_repository_verification_command(&root, request, &snapshot)?;
    post_prepare(&prepared);
    let local_node_input = match (request.work_item_id.as_deref(), task_context) {
        (Some(_), Some((runtime, _))) => Some(lifecycle::capture_local_node_input(
            &root,
            request,
            &snapshot,
            runtime,
            &prepared.command,
            prepared.execution_identity.as_ref(),
            prepared.authorized_binding.as_ref(),
        )?),
        _ => None,
    };
    if let Some((_, authorization)) = prepared.authorized_binding.as_ref() {
        let causal_fresh = match local_node_input.as_ref() {
            Some(input) => lifecycle::local_profile_cache_requires_fresh(
                &root,
                input,
                local_context.and_then(|context| context.own_run),
            ),
            None if request.work_item_id.is_some() => {
                lifecycle::local_unbound_profile_cache_requires_fresh(&root, request, &snapshot)
            }
            None => false,
        };
        if local_context.is_some_and(|context| context.force_fresh) || causal_fresh {
            prepared.command = prepared
                .command
                .clone()
                .with_reuse_candidate(None, authorization.context.clone());
            prepared.reuse_authorization = "authorized_forced_fresh".into();
        }
    }
    let mut store_files_read = prepared.store_files_read;
    let mut store_unavailable_reason = prepared.store_unavailable_reason;
    let mut executable_files_read = prepared.executable_files_read;
    let mut executable_files_hashed = prepared.executable_files_hashed;
    let mut authorized_binding = prepared.authorized_binding;

    let _execution_identity = prepared.execution_identity;
    let context_input = prepared.context_input;
    let command = prepared.command;
    let execution_checkpoint = match (request.work_item_id.as_ref(), task_context) {
        (Some(_), Some((runtime, _))) => Some(lifecycle::VerificationExecutionCheckpoint::prepare(
            &root,
            request,
            &snapshot,
            runtime,
            command.command_digest(),
        )?),
        _ => None,
    };
    let start_gate =
        repository_task_start_gate(&root, request, task_context, command.timeout_seconds());
    let observer = Arc::clone(&process_observer);
    let recording = execution_checkpoint.as_ref().and_then(|checkpoint| {
        Some((
            root.clone(),
            request.work_item_id.clone()?,
            checkpoint.local_execution_id()?.to_string(),
            request.runtime_digest.clone(),
        ))
    });
    let process_supervisor = process_supervisor.map(|supervisor| match &recording {
        Some((root, wi, execution_id, _)) => {
            supervisor.with_process_cleanup_context(root.clone(), wi.clone(), execution_id.clone())
        }
        None => supervisor,
    });
    let observer_callback = move |node_id: &str, process_id: u32, started: bool| {
        if started && let Some((root, wi, execution_id, runtime_digest)) = &recording {
            lifecycle::record_process_start(
                root,
                wi,
                execution_id,
                node_id,
                runtime_digest,
                process_id,
            )
            .map_err(|error| error.to_string())?;
        }
        observer(node_id, process_id, started)
    };
    let execution_result = match process_supervisor.clone() {
        Some(supervisor) => {
            cockpit_verification::execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![command],
                request.workers,
                observer_callback,
                Arc::clone(&start_gate),
                supervisor,
            )
        }
        None => cockpit_verification::execute_bounded_with_process_observer_and_start_gate(
            vec![command],
            request.workers,
            observer_callback,
            Arc::clone(&start_gate),
        ),
    };
    if let Some(checkpoint) = &execution_checkpoint {
        checkpoint.observe(&execution_result)?;
        if let Ok(receipt) = &execution_result {
            lifecycle::record_process_results(
                &root,
                request
                    .work_item_id
                    .as_deref()
                    .expect("WI checkpoint requires WI"),
                checkpoint
                    .local_execution_id()
                    .expect("prepared checkpoint has ID"),
                &receipt.execution_records,
            )?;
        }
    }
    let mut receipt = execution_result.map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    if let Some(reason) = store_unavailable_reason.take()
        && let Some(result) = receipt
            .results
            .iter_mut()
            .find(|result| result.reason == "evidence_missing")
    {
        result.reason = reason;
    }
    let mut final_snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let mut snapshot_git_calls = snapshot.git_calls.saturating_add(final_snapshot.git_calls);
    let mut snapshot_files_read = snapshot
        .files_read
        .saturating_add(final_snapshot.files_read);
    let mut snapshot_files_hashed = snapshot
        .files_hashed
        .saturating_add(final_snapshot.files_hashed);

    let mut post_execution_identity = None;
    let mut post_context = if let Some((_, authorization)) = &authorized_binding {
        post_execution_identity = resolved_executable_identity(&root, &request.program);
        if let Some(identity) = &post_execution_identity {
            executable_files_read = executable_files_read.saturating_add(identity.components.len());
            executable_files_hashed =
                executable_files_hashed.saturating_add(identity.components.len());
        }
        let mut refresh_cost = VerificationIdentityCost::default();
        let refreshed = refresh_verification_context(
            &root,
            &final_snapshot,
            &context_input,
            post_execution_identity.as_ref(),
            authorization,
            &mut refresh_cost,
        )?;
        executable_files_read = executable_files_read.saturating_add(refresh_cost.files_read);
        executable_files_hashed = executable_files_hashed.saturating_add(refresh_cost.files_hashed);
        refreshed
    } else {
        None
    };
    let post_stable = authorized_binding
        .as_ref()
        .zip(post_context.as_ref())
        .is_some_and(|((_, before), after)| before.context == *after);
    if receipt.nodes_reused > 0 && !post_stable {
        let command = if let Some(context) = post_context.clone() {
            let mut authorization = authorized_binding
                .as_ref()
                .expect("post context requires authorization")
                .1
                .clone();
            authorization.context = context.clone();
            authorized_binding = Some((
                ReceiptStoreBinding {
                    repository_id: repository_id(&root).to_string(),
                    profile_digest: context.profile_digest.clone(),
                    node_id: request.node_id.clone(),
                },
                authorization,
            ));
            build_repository_verification_command(
                &root,
                request,
                post_execution_identity.as_ref(),
                cockpit_verification::VerificationReusePolicy::Reusable,
            )
            .with_reuse_candidate(None, context)
        } else {
            authorized_binding = None;
            build_repository_verification_command(
                &root,
                request,
                None,
                cockpit_verification::VerificationReusePolicy::NeverReuse,
            )
        };
        let retry_checkpoint = match (request.work_item_id.as_ref(), task_context) {
            (Some(_), Some((runtime, _))) => {
                Some(lifecycle::VerificationExecutionCheckpoint::prepare(
                    &root,
                    request,
                    &final_snapshot,
                    runtime,
                    command.command_digest(),
                )?)
            }
            _ => None,
        };
        let observer = Arc::clone(&process_observer);
        let recording = retry_checkpoint.as_ref().and_then(|checkpoint| {
            Some((
                root.clone(),
                request.work_item_id.clone()?,
                checkpoint.local_execution_id()?.to_string(),
                request.runtime_digest.clone(),
            ))
        });
        let process_supervisor = process_supervisor.map(|supervisor| match &recording {
            Some((root, wi, execution_id, _)) => supervisor.with_process_cleanup_context(
                root.clone(),
                wi.clone(),
                execution_id.clone(),
            ),
            None => supervisor,
        });
        let observer_callback = move |node_id: &str, process_id: u32, started: bool| {
            if started && let Some((root, wi, execution_id, runtime_digest)) = &recording {
                lifecycle::record_process_start(
                    root,
                    wi,
                    execution_id,
                    node_id,
                    runtime_digest,
                    process_id,
                )
                .map_err(|error| error.to_string())?;
            }
            observer(node_id, process_id, started)
        };
        let execution_result = match process_supervisor {
            Some(supervisor) => cockpit_verification::execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![command],
                request.workers,
                observer_callback,
                Arc::clone(&start_gate),
                supervisor,
            ),
            None => cockpit_verification::execute_bounded_with_process_observer_and_start_gate(
                vec![command],
                request.workers,
                observer_callback,
                Arc::clone(&start_gate),
            ),
        };
        if let Some(checkpoint) = &retry_checkpoint {
            checkpoint.observe(&execution_result)?;
            if let Ok(receipt) = &execution_result {
                lifecycle::record_process_results(
                    &root,
                    request
                        .work_item_id
                        .as_deref()
                        .expect("WI checkpoint requires WI"),
                    checkpoint
                        .local_execution_id()
                        .expect("prepared checkpoint has ID"),
                    &receipt.execution_records,
                )?;
            }
        }
        receipt = execution_result.map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        if let Some(result) = receipt.results.first_mut() {
            result.reason = "post_planning_binding_drift".into();
        }
        final_snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        snapshot_git_calls = snapshot_git_calls.saturating_add(final_snapshot.git_calls);
        snapshot_files_read = snapshot_files_read.saturating_add(final_snapshot.files_read);
        snapshot_files_hashed = snapshot_files_hashed.saturating_add(final_snapshot.files_hashed);
        let final_execution_identity = if authorized_binding.is_some() {
            resolved_executable_identity(&root, &request.program)
        } else {
            None
        };
        if let Some(identity) = &final_execution_identity {
            executable_files_read = executable_files_read.saturating_add(identity.components.len());
            executable_files_hashed =
                executable_files_hashed.saturating_add(identity.components.len());
        }
        post_context = if let Some((_, authorization)) = &authorized_binding {
            let mut refresh_cost = VerificationIdentityCost::default();
            let refreshed = refresh_verification_context(
                &root,
                &final_snapshot,
                &context_input,
                final_execution_identity.as_ref(),
                authorization,
                &mut refresh_cost,
            )?;
            executable_files_read = executable_files_read.saturating_add(refresh_cost.files_read);
            executable_files_hashed =
                executable_files_hashed.saturating_add(refresh_cost.files_hashed);
            refreshed
        } else {
            None
        };
    }

    if !receipt.receipt_candidates.is_empty() {
        let stable = authorized_binding
            .as_ref()
            .zip(post_context.as_ref())
            .is_some_and(|((_, before), after)| before.context == *after);
        if stable {
            let (binding, _) = authorized_binding.as_ref().expect("stable binding exists");
            for candidate in &receipt.receipt_candidates {
                store_files_read += persist_reusable_receipt(&root, binding, candidate)?.files_read;
            }
        } else {
            receipt.receipt_candidates.clear();
            for result in &mut receipt.results {
                if !result.reused {
                    result.receipt_id = None;
                    result.reason = "post_execution_binding_drift".into();
                }
            }
        }
    }
    receipt.git_calls = snapshot_git_calls;
    receipt.files_read = receipt
        .files_read
        .saturating_add(snapshot_files_read)
        .saturating_add(store_files_read)
        .saturating_add(executable_files_read);
    receipt.files_hashed = receipt
        .files_hashed
        .saturating_add(snapshot_files_hashed)
        .saturating_add(executable_files_hashed);
    receipt.elapsed_ms = service_started.elapsed().as_millis();
    receipt.repository_id = Some(repository_id(&root).to_string());
    {
        let mut plan_receipt = cockpit_verification::VerificationPlanReceipt::new(
            stage,
            cockpit_protocol::VerificationTier::T0,
            cockpit_protocol::VerificationTier::T0,
            cockpit_protocol::EvidenceAssurance::SelfDeclared,
            vec!["repository_route_stage_explicit".into()],
            Vec::new(),
        )
        .map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error,
        })?;
        plan_receipt.executed_nodes = receipt
            .results
            .iter()
            .filter(|result| !result.reused)
            .map(|result| result.node_id.clone())
            .collect();
        plan_receipt.reused_nodes = receipt
            .results
            .iter()
            .filter(|result| result.reused)
            .map(|result| result.node_id.clone())
            .collect();
        plan_receipt.planning_elapsed_ms = receipt.planning_elapsed_ms;
        plan_receipt.execution_elapsed_ms = receipt.execution_elapsed_ms;
        plan_receipt.saved_executions = receipt.nodes_reused;
        plan_receipt.timeout_seconds = receipt.timeout_seconds;
        receipt.plan_receipt = Some(plan_receipt);
    }
    if let (Some(before), Some((runtime, _)), Some(checkpoint)) = (
        local_node_input.as_ref(),
        task_context,
        execution_checkpoint.as_ref(),
    ) && let Some(execution_id) = checkpoint.local_execution_id()
    {
        lifecycle::publish_validated_local_node(
            &root,
            request,
            &final_snapshot,
            runtime,
            before,
            &receipt,
            execution_id,
        )?;
    }
    Ok(RepositoryVerificationRun {
        receipt,
        final_snapshot,
    })
}

pub fn attach(root: &Path) -> Result<AttachedProfile, ObserverError> {
    attach_with_initial_development_base(root, None)
}

pub fn attach_with_development_base(
    root: &Path,
    selection: &cockpit_protocol::DevelopmentBaseSelection,
) -> Result<AttachedProfile, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if tracked_development_base::project_checkout(&root)? != root {
        return Err(ObserverError::State {
            path: root,
            message: "change the project development base from its primary Git checkout".into(),
        });
    }
    tracked_development_base::resolve_tracked_development_base(&root, selection)?;
    let config_path = root.join(".ai/cockpit.toml");
    let Some(existing) = tracked_development_base::read_project_config(&root)? else {
        return attach_with_initial_development_base(&root, Some(selection.clone()));
    };
    let mut config = current_repository_config(&config_path, &existing)?;
    let profile_path = root.join(".ai/project.json");
    let profile: AttachedProfile = read_json(&profile_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: profile_path.clone(),
            message: error.to_string(),
        })
    })?;
    if config.repository_id != profile.repository_id
        || config.repository_schema_version != profile.repository_schema_version
        || config.repository_id.parse::<Digest>().is_err()
    {
        return Err(ObserverError::State {
            path: profile_path,
            message: "the attached profile does not match the repository identity and schema"
                .into(),
        });
    }
    if config.development_base.as_ref() != Some(selection) {
        require_no_active_work_items_in_project_checkout(&root)?;
        config.development_base = Some(selection.clone());
        write_repository_config(&config_path, &config)?;
    }
    Ok(profile)
}

fn require_no_active_work_items_in_project_checkout(root: &Path) -> Result<(), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let entries = match fs::read_dir(&active) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: active,
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: active.clone(),
            source,
        })?;
        if entry
            .file_name()
            .to_string_lossy()
            .ends_with(".contract.json")
        {
            return Err(ObserverError::State {
                path: entry.path(),
                message: "finish active Work Items in the primary checkout before changing the project development base".into(),
            });
        }
    }
    Ok(())
}

fn current_repository_config(path: &Path, stored: &str) -> Result<RepositoryConfig, ObserverError> {
    let config: RepositoryConfig =
        toml::from_str(stored).map_err(|error| ObserverError::State {
            path: path.into(),
            message: error.to_string(),
        })?;
    validate_protocol_version(config.protocol_version).map_err(|error| ObserverError::State {
        path: path.into(),
        message: error.to_string(),
    })?;
    if config.repository_schema_version != cockpit_protocol::REPOSITORY_SCHEMA_VERSION {
        return Err(ObserverError::State {
            path: path.into(),
            message: format!(
                "repository schema {} requires explicit migration to {}",
                config.repository_schema_version,
                cockpit_protocol::REPOSITORY_SCHEMA_VERSION
            ),
        });
    }
    Ok(config)
}

fn render_repository_config(
    path: &Path,
    config: &RepositoryConfig,
) -> Result<String, ObserverError> {
    toml::to_string(config).map_err(|error| ObserverError::State {
        path: path.into(),
        message: error.to_string(),
    })
}

fn write_repository_config(path: &Path, config: &RepositoryConfig) -> Result<(), ObserverError> {
    atomic_write(path, render_repository_config(path, config)?.as_bytes())
}

fn attach_with_initial_development_base(
    root: &Path,
    initial_development_base: Option<cockpit_protocol::DevelopmentBaseSelection>,
) -> Result<AttachedProfile, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let observation = observe(&root, &snapshot)?;
    let ai = root.join(".ai");
    let config_path = ai.join("cockpit.toml");
    let legacy_id = path_derived_repository_id(&root).to_string();
    let mut id = new_repository_id().to_string();
    let mut development_base = initial_development_base;
    if config_path.is_file() {
        let existing =
            read_governance_text(&config_path).map_err(|source| ObserverError::Read {
                path: config_path.clone(),
                source,
            })?;
        let config = current_repository_config(&config_path, &existing)?;
        development_base = config.development_base;
        if config.repository_id == legacy_id {
        } else if config.repository_id.parse::<Digest>().is_ok() {
            id = config.repository_id;
        } else {
            return Err(ObserverError::State {
                path: config_path.clone(),
                message: "repository identity is not a valid stable digest".into(),
            });
        }
    }
    for directory in [
        ai.join("work-items/active"),
        ai.join("work-items/archive"),
        ai.join("decisions"),
        ai.join("evidence"),
        ai.join("knowledge"),
    ] {
        fs::create_dir_all(&directory).map_err(|source| ObserverError::Read {
            path: directory,
            source,
        })?;
    }
    write_repository_config(
        &config_path,
        &RepositoryConfig {
            protocol_version: 1,
            repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
            repository_id: id.clone(),
            development_base,
        },
    )?;
    let profile_digest = cockpit_protocol::digest_json(&cockpit_protocol::ProjectProfile {
        profile_version: 1,
        repository_id: id.clone(),
        tests: observation.quality_commands.clone(),
        build_systems: observation
            .build_systems
            .iter()
            .map(|value| format!("{value:?}"))
            .collect(),
    })
    .map_err(|error| ObserverError::State {
        path: ai.join("project.json"),
        message: error.to_string(),
    })?;
    let profile = AttachedProfile {
        profile_version: 1,
        repository_id: id,
        repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        state: "calibration_required".into(),
        profile_digest: Some(profile_digest.clone()),
        tests: observation.quality_commands,
        build_systems: observation
            .build_systems
            .iter()
            .map(|value| format!("{value:?}"))
            .collect(),
    };
    let encoded = serde_json::to_vec_pretty(&profile).map_err(|error| ObserverError::State {
        path: ai.join("project.json"),
        message: error.to_string(),
    })?;
    atomic_write(&ai.join("project.json"), &encoded)?;
    let manifest = AgentInterfaceManifest {
        schema_version: 1,
        protocol_version: 1,
        repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        interface_version: 1,
        repository_id: profile.repository_id.clone(),
        root_binding: AgentRootBinding {
            binding_type: "manifest-parent".into(),
        },
        capabilities: cockpit_protocol::AGENT_INTERFACE_CAPABILITIES
            .iter()
            .map(|capability| (*capability).into())
            .collect(),
        interfaces: AgentInterfaces {
            cli: AgentInterfaceAvailability {
                available: true,
                transport: None,
            },
            mcp: AgentInterfaceAvailability {
                available: true,
                transport: Some("stdio".into()),
            },
        },
        adapter: AgentAdapterCompatibility { required: false },
        adapter_state: "unconfigured".into(),
    };
    let manifest_value = serde_json::to_value(&manifest).map_err(|error| ObserverError::State {
        path: ai.join("agent-interface.json"),
        message: error.to_string(),
    })?;
    atomic_json(&ai.join("agent-interface.json"), &manifest_value)?;
    let proposal = serde_json::json!({
        "kind": "project_profile_initialization",
        "profileVersion": 1,
        "profileDigest": profile_digest,
        "state": "calibration_required",
    });
    atomic_json(&ai.join("decisions/profile-v1.json"), &proposal)?;
    initialize_repository_guide(&root)?;
    Ok(profile)
}

fn initialize_repository_guide(root: &Path) -> Result<(), ObserverError> {
    let template_name = "repository-readme.template.md";
    let agents_path = root.join("agents");
    let template_path = agents_path.join(template_name);
    let has_template = match fs::symlink_metadata(&template_path) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(ObserverError::Read {
                path: template_path,
                source,
            });
        }
    };

    let root_dir = legacy_closeout_source::PinnedRoot::open(root)?.directory()?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &ai_path)?;
    let guide_path = ai_path.join("README.md");
    match ai.symlink_metadata("README.md") {
        Ok(metadata) if metadata.file_type().is_file() => return Ok(()),
        Ok(_) => {
            return Err(ObserverError::State {
                path: guide_path,
                message: "repository guide must be a regular file".into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: guide_path,
                source,
            });
        }
    }

    let guide = if has_template {
        let agents = open_cap_directory_nofollow_strict(&root_dir, "agents", &agents_path)?;
        read_cap_file_nofollow_bounded(&agents, template_name, &template_path, 16 * 1024)?
    } else {
        b"# AI Cockpit\n\nDiscover the public CLI with `ai-cockpit help --format json`.\n".to_vec()
    };
    evidence_store::write_cap_immutable(&ai, "README.md", &guide_path, &guide)?;
    Ok(())
}

fn migration_inputs(
    root: &Path,
) -> Result<
    (
        RepositoryConfig,
        AttachedProfile,
        AgentInterfaceManifest,
        Vec<u8>,
    ),
    ObserverError,
> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let ai = root.join(".ai");
    let config_path = ai.join("cockpit.toml");
    let project_path = ai.join("project.json");
    let manifest_path = ai.join("agent-interface.json");
    let config_bytes =
        read_governance_bytes(&config_path).map_err(|source| ObserverError::Read {
            path: config_path.clone(),
            source,
        })?;
    let config: RepositoryConfig =
        toml::from_slice(&config_bytes).map_err(|error| ObserverError::State {
            path: config_path.clone(),
            message: error.to_string(),
        })?;
    validate_protocol_version(config.protocol_version).map_err(|error| ObserverError::State {
        path: config_path.clone(),
        message: error.to_string(),
    })?;
    let project_bytes =
        read_governance_bytes(&project_path).map_err(|source| ObserverError::Read {
            path: project_path.clone(),
            source,
        })?;
    let profile: AttachedProfile =
        serde_json::from_slice(&project_bytes).map_err(|error| ObserverError::State {
            path: project_path.clone(),
            message: error.to_string(),
        })?;
    let manifest_bytes =
        read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
            path: manifest_path.clone(),
            source,
        })?;
    let manifest: AgentInterfaceManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|error| ObserverError::State {
            path: manifest_path.clone(),
            message: error.to_string(),
        })?;
    if config.repository_id != profile.repository_id
        || config.repository_id != manifest.repository_id
        || config.repository_schema_version != profile.repository_schema_version
        || config.repository_schema_version != manifest.repository_schema_version
    {
        return Err(ObserverError::State {
            path: config_path,
            message: "repository identity or schema versions disagree across protocol files".into(),
        });
    }
    let mut before = config_bytes;
    before.push(0);
    before.extend_from_slice(&project_bytes);
    before.push(0);
    before.extend_from_slice(&manifest_bytes);
    Ok((config, profile, manifest, before))
}

const MIGRATION_PRESERVED_PATHS: [&str; 4] = [
    ".ai/evidence",
    ".ai/decisions",
    ".ai/knowledge",
    ".ai/work-items/archive",
];

fn collect_preserved_files(
    directory: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), ObserverError> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: directory.to_path_buf(),
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: directory.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() {
            return Err(ObserverError::State {
                path,
                message: "migration preservation refuses symlinked historical evidence".into(),
            });
        }
        if metadata.is_dir() {
            collect_preserved_files(&path, files)?;
        } else if metadata.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

fn preserved_evidence_digest(root: &Path) -> Result<Digest, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let mut files = Vec::new();
    for relative in MIGRATION_PRESERVED_PATHS {
        collect_preserved_files(&root.join(relative), &mut files)?;
    }
    files.sort();
    let mut bytes = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&root).map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "historical evidence path escaped repository root".into(),
        })?;
        bytes.extend_from_slice(relative.to_string_lossy().as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&read_governance_bytes(&path).map_err(|source| {
            ObserverError::Read {
                path: path.clone(),
                source,
            }
        })?);
        bytes.push(0);
    }
    Ok(Digest::sha256_bytes(&bytes))
}

pub fn compatibility_report(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<RepositoryCompatibility, ObserverError> {
    let (config, _, _, _) = migration_inputs(root)?;
    let (state, safe_actions) =
        if config.repository_schema_version == cockpit_protocol::REPOSITORY_SCHEMA_VERSION {
            ("COMPATIBLE", Vec::new())
        } else if config.repository_schema_version < cockpit_protocol::REPOSITORY_SCHEMA_VERSION {
            (
                "MIGRATION_REQUIRED",
                vec![
                    "ai-cockpit migrate plan --repo <repository>".into(),
                    "ai-cockpit migrate apply --repo <repository> --approved".into(),
                ],
            )
        } else {
            (
                "INCOMPATIBLE",
                vec!["install a Runtime that supports this repository schema".into()],
            )
        };
    Ok(RepositoryCompatibility {
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        protocol_version: config.protocol_version,
        repository_schema_version: config.repository_schema_version,
        required_repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        state: state.into(),
        safe_actions,
    })
}

pub fn migration_plan(root: &Path) -> Result<MigrationPlan, ObserverError> {
    migration_plan_with_runtime(root, None)
}

pub fn migration_plan_with_runtime(
    root: &Path,
    runtime: Option<&RuntimeContext>,
) -> Result<MigrationPlan, ObserverError> {
    let (config, _, _, _) = migration_inputs(root)?;
    let target = cockpit_protocol::REPOSITORY_SCHEMA_VERSION;
    let (state, migration_type, planned_changes, steps) =
        if config.repository_schema_version == target {
            ("COMPATIBLE", "none", Vec::new(), Vec::new())
        } else if config.repository_schema_version < target {
            let steps = repository_schema_migration_chain(config.repository_schema_version, target)
                .map_err(|error| ObserverError::State {
                    path: root.join(".ai/cockpit.toml"),
                    message: error.to_string(),
                })?;
            let mut planned_changes = vec![
                ".ai/cockpit.toml".into(),
                ".ai/project.json".into(),
                ".ai/agent-interface.json".into(),
            ];
            planned_changes.extend(steps.iter().map(|step| {
                format!(
                    ".ai/migrations/<timestamp>-schema-{}-to-{}.json",
                    step.from_schema, step.to_schema
                )
            }));
            (
                "MIGRATION_REQUIRED",
                "adjacent_chain",
                planned_changes,
                steps,
            )
        } else {
            ("INCOMPATIBLE", "unsupported", Vec::new(), Vec::new())
        };
    let historical_finalization = historical_finalization_inventory(root, runtime)?;
    Ok(MigrationPlan {
        state: state.into(),
        current_schema: config.repository_schema_version,
        target_schema: target,
        migration_type: migration_type.into(),
        planned_changes,
        unchanged: vec![
            ".ai/work-items/archive".into(),
            ".ai/evidence".into(),
            ".ai/decisions".into(),
            ".ai/knowledge".into(),
            "historical Work Item records".into(),
        ],
        human_approval_required: state == "MIGRATION_REQUIRED",
        steps,
        historical_finalization,
    })
}

pub fn apply_migration(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<MigrationReceipt, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let (config, mut profile, mut manifest, before) = migration_inputs(&root)?;
    let target = cockpit_protocol::REPOSITORY_SCHEMA_VERSION;
    if config.repository_schema_version >= target {
        return Err(ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "repository is already migrated or uses an unsupported future schema".into(),
        });
    }
    let from_schema = config.repository_schema_version;
    let chain = repository_schema_migration_chain(from_schema, target).map_err(|error| {
        ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: error.to_string(),
        }
    })?;
    let step = chain.first().cloned().ok_or_else(|| ObserverError::State {
        path: root.join(".ai/cockpit.toml"),
        message: "migration chain has no next step".into(),
    })?;
    if step.from_schema != from_schema || step.to_schema > target {
        return Err(ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "migration step is not an adjacent reviewed edge".into(),
        });
    }
    let preserved_before = preserved_evidence_digest(&root)?;
    let migration_id = format!(
        "schema-{}-to-{}-{}",
        step.from_schema,
        step.to_schema,
        now().replace([':', '.'], "-")
    );
    profile.repository_schema_version = step.to_schema;
    manifest.repository_schema_version = step.to_schema;
    let ai = root.join(".ai");
    let config_text = render_repository_config(
        &ai.join("cockpit.toml"),
        &RepositoryConfig {
            repository_schema_version: step.to_schema,
            ..config
        },
    )?;
    let project_value = serde_json::to_value(&profile).map_err(|error| ObserverError::State {
        path: ai.join("project.json"),
        message: error.to_string(),
    })?;
    let manifest_value = serde_json::to_value(&manifest).map_err(|error| ObserverError::State {
        path: ai.join("agent-interface.json"),
        message: error.to_string(),
    })?;
    atomic_write(&ai.join("cockpit.toml"), config_text.as_bytes())?;
    atomic_json(&ai.join("project.json"), &project_value)?;
    atomic_json(&ai.join("agent-interface.json"), &manifest_value)?;
    let mut after = config_text.into_bytes();
    after.push(0);
    after.extend_from_slice(&serde_json::to_vec_pretty(&project_value).map_err(|error| {
        ObserverError::State {
            path: ai.join("project.json"),
            message: error.to_string(),
        }
    })?);
    after.push(0);
    after.extend_from_slice(
        &serde_json::to_vec_pretty(&manifest_value).map_err(|error| ObserverError::State {
            path: ai.join("agent-interface.json"),
            message: error.to_string(),
        })?,
    );
    let preserved_after = preserved_evidence_digest(&root)?;
    if preserved_before != preserved_after {
        return Err(ObserverError::State {
            path: root.join(".ai"),
            message: "historical evidence changed while applying migration".into(),
        });
    }
    let receipt = MigrationReceipt {
        schema_version: 1,
        migration_id: migration_id.clone(),
        from_schema,
        to_schema: step.to_schema,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        before_digest: Digest::sha256_bytes(&before),
        after_digest: Digest::sha256_bytes(&after),
        changes: vec![
            ".ai/cockpit.toml".into(),
            ".ai/project.json".into(),
            ".ai/agent-interface.json".into(),
        ],
        result: "completed".into(),
        created_at: now(),
        step,
        chain_length: chain.len(),
        preserved_evidence_digest: preserved_after,
        preserved_paths: MIGRATION_PRESERVED_PATHS
            .iter()
            .map(|path| (*path).into())
            .collect(),
    };
    let migrations = ai.join("migrations");
    fs::create_dir_all(&migrations).map_err(|source| ObserverError::Read {
        path: migrations.clone(),
        source,
    })?;
    let receipt_value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: migrations.clone(),
        message: error.to_string(),
    })?;
    atomic_json(
        &migrations.join(format!("{migration_id}.json")),
        &receipt_value,
    )?;
    Ok(receipt)
}

fn validate_start_entry(
    root: &Path,
    candidate_work_item_id: &str,
    candidate_scope: &[String],
    recovery_continuation: bool,
    advisory_conflicts: &[String],
) -> Result<Option<tracked_development_base::TrackedDevelopmentBase>, ObserverError> {
    let (readiness, configured_base) = status_projection::repository_readiness_for_start(root)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let mut failures = Vec::new();
    failures.extend(
        advisory_conflicts
            .iter()
            .map(|conflict| format!("exact start resource conflict: {conflict}")),
    );
    let recovery_predecessors =
        recovery_predecessor_lineage_for_candidate(&root, candidate_work_item_id)?;
    let scope_conflicts =
        unclosed_archived_scope_conflicts(&root, candidate_scope, &recovery_predecessors)?;
    if !scope_conflicts.is_empty() {
        failures.push(format!(
            "archived Work Item scope conflict: {}",
            scope_conflicts.join(", ")
        ));
    }
    if !readiness.dirty_paths.is_empty() {
        failures.push(format!(
            "non-governance changes were present before start: {}",
            readiness.dirty_paths.join(", ")
        ));
    }
    if readiness.current_branch.is_none() {
        failures.push("start requires a named branch; HEAD is detached".into());
    }
    let configured_base_differs = configured_base
        .as_ref()
        .is_some_and(|base| readiness.current_revision.as_deref() != Some(base.revision.as_str()));
    if configured_base_differs
        || (!recovery_continuation
            && readiness
                .blockers
                .iter()
                .any(|blocker| blocker == "base_revision_not_synchronized"))
    {
        let default = match (&readiness.default_remote, &readiness.default_branch) {
            (Some(remote), Some(branch)) => format!("{remote}/{branch}"),
            (None, Some(branch)) => branch.clone(),
            _ => "the discovered default".into(),
        };
        failures.push(format!(
            "branch HEAD does not equal the discovered base {default}; create a fresh branch from that base before start"
        ));
    }

    let layout = discover_worktree_layout(&root)?;
    let is_primary = layout.primary == root;
    if is_primary
        && (configured_base.is_some() || readiness.reserves_primary_checkout(layout.paths.len()))
    {
        failures.push(format!(
            "work item must use a dedicated linked worktree; primary repository worktree is reserved for the synchronized default branch ({})",
            layout.primary.display()
        ));
    } else if !is_primary {
        if readiness.default_branch.is_none() || readiness.default_revision.is_none() {
            failures.push(
                "cannot authorize a linked worktree without an unambiguous discovered Git default base. Run ai-cockpit status --repo <REPO> to inspect readiness, then establish the intended base in the primary checkout before retrying"
                    .into(),
            );
        } else if configured_base
            .as_ref()
            .is_some_and(|base| readiness.current_branch.as_deref() == Some(base.branch.as_str()))
        {
            failures.push(
                "work item must use a branch other than the configured development base".into(),
            );
        } else if readiness.default_remote.is_none() {
            if readiness.current_revision.is_none() {
                failures.push("work item requires a linked worktree at a committed HEAD".into());
            }
            if readiness.current_branch_is_local_primary_base() {
                failures
                    .push("work item must use a branch other than the local primary base".into());
            }
        }
    }
    if failures.is_empty() {
        return Ok(configured_base);
    }
    failures.sort();
    Err(ObserverError::State {
        path: root.clone(),
        message: format!(
            "lifecycle entry rejected before start: {}",
            failures.join("; ")
        ),
    })
}

fn unclosed_archived_scope_conflicts(
    root: &Path,
    candidate_scope: &[String],
    recovery_predecessors: &BTreeSet<String>,
) -> Result<Vec<String>, ObserverError> {
    if candidate_scope.is_empty() {
        return Ok(Vec::new());
    }
    let expected_repository_id = repository_id(root).to_string();
    let archive = root.join(".ai/work-items/archive");
    let mut blockers = Vec::new();
    for work_item_id in unclosed_archived_work_items(root)? {
        if legacy_closeout_source::has_obligation(root, &work_item_id)
            && legacy_closeout_source::integrity_problem(
                root,
                &work_item_id,
                &expected_repository_id,
            )
            .is_some()
        {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        }
        let contract_path = archive.join(format!("{work_item_id}.contract.json"));
        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
        let contract_bytes = match fs::symlink_metadata(&contract_path) {
            Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                read_governance_bytes(&contract_path).map_err(|source| ObserverError::Read {
                    path: contract_path.clone(),
                    source,
                })?
            }
            Ok(_) => {
                blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
                continue;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
                continue;
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: contract_path,
                    source,
                });
            }
        };
        let manifest_bytes = match fs::symlink_metadata(&manifest_path) {
            Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
                    path: manifest_path.clone(),
                    source,
                })?
            }
            Ok(_) => {
                blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
                continue;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
                continue;
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: manifest_path,
                    source,
                });
            }
        };
        let contract_digest = Digest::sha256_bytes(&contract_bytes).to_string();
        let manifest = serde_json::from_slice::<serde_json::Value>(&manifest_bytes).ok();
        let Some(_manifest) = manifest.filter(|manifest| {
            manifest
                .get("workItemId")
                .and_then(serde_json::Value::as_str)
                == Some(work_item_id.as_str())
                && matches!(
                    manifest.get("state").and_then(serde_json::Value::as_str),
                    Some("archived" | "superseded")
                )
                && manifest
                    .pointer("/files/contractDigest")
                    .and_then(serde_json::Value::as_str)
                    == Some(contract_digest.as_str())
        }) else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        let value = match serde_json::from_slice::<serde_json::Value>(&contract_bytes) {
            Ok(value) => value,
            Err(_) => {
                blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
                continue;
            }
        };
        let Some(archived_repository_id) = value
            .get("repositoryId")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<Digest>().ok())
        else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        if archived_repository_id.to_string() != expected_repository_id {
            if legacy_closeout_source::has_obligation(root, &work_item_id) {
                blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            }
            continue;
        }
        if value.get("workItemId").and_then(serde_json::Value::as_str)
            != Some(work_item_id.as_str())
        {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        }
        let Some(scope) = value.get("scope").and_then(serde_json::Value::as_array) else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        let Some(archived_scope) = scope
            .iter()
            .map(serde_json::Value::as_str)
            .collect::<Option<Vec<_>>>()
            .map(|items| items.into_iter().map(str::to_owned).collect::<Vec<_>>())
        else {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        };
        if archived_scope.is_empty() {
            blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
            continue;
        }
        match scope_list_relation(candidate_scope, &archived_scope) {
            ScopeRelation::Overlap => {
                if !recovery_predecessors.contains(&work_item_id) {
                    blockers.push(format!("archived_work_item_scope_conflict:{work_item_id}"));
                }
            }
            ScopeRelation::Unknown => {
                let authorized_predecessor = recovery_predecessors.contains(&work_item_id);
                let proven_disjoint = !recovery_predecessors.is_empty()
                    && recovery_scope_list_is_proven_disjoint(candidate_scope, &archived_scope);
                if !authorized_predecessor && !proven_disjoint {
                    blockers.push(format!("archived_work_item_scope_untrusted:{work_item_id}"));
                }
            }
            ScopeRelation::Disjoint => {}
        }
    }
    blockers.sort();
    blockers.dedup();
    Ok(blockers)
}

fn recovery_predecessor_lineage_for_candidate(
    root: &Path,
    candidate_work_item_id: &str,
) -> Result<BTreeSet<String>, ObserverError> {
    const MAX_RECOVERY_PREDECESSORS: usize = 64;
    let mut lineage = BTreeSet::new();
    let mut successor = candidate_work_item_id.to_owned();
    for _ in 0..MAX_RECOVERY_PREDECESSORS {
        let mut path = None;
        for phase in ["active", "archive"] {
            let candidate = root
                .join(".ai/work-items")
                .join(phase)
                .join(format!("{successor}.contract.json"));
            match fs::symlink_metadata(&candidate) {
                Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                    path = Some(candidate);
                    break;
                }
                Ok(_) => {
                    return Err(ObserverError::State {
                        path: candidate,
                        message: "recovery predecessor Contract must be a regular non-symlink file"
                            .into(),
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(ObserverError::Read {
                        path: candidate,
                        source,
                    });
                }
            }
        }
        let Some(path) = path else {
            break;
        };
        let contract = read_json(&path)?;
        let Some(predecessor) = contract
            .get("predecessorWorkItemId")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .map(ToOwned::to_owned)
        else {
            break;
        };
        let selected_recovery_path = contract
            .get("recoveryDecisionPath")
            .and_then(serde_json::Value::as_str);
        if !recovery_decision_authorizes_existing_predecessor(
            root,
            &predecessor,
            &successor,
            selected_recovery_path,
        )? {
            break;
        }
        if !lineage.insert(predecessor.clone()) {
            return Err(ObserverError::State {
                path,
                message: "recovery predecessor lineage contains a cycle".into(),
            });
        }
        successor = predecessor;
    }
    if lineage.len() == MAX_RECOVERY_PREDECESSORS {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "recovery predecessor lineage exceeds the bounded limit".into(),
        });
    }
    Ok(lineage)
}

fn recovery_scope_list_is_proven_disjoint(left: &[String], right: &[String]) -> bool {
    left.iter().all(|left_pattern| {
        right.iter().all(|right_pattern| {
            matches!(
                scope_pattern_relation_for_recovery(left_pattern, right_pattern),
                ScopeRelation::Disjoint
            )
        })
    })
}

fn recovery_decision_authorizes_existing_predecessor(
    root: &Path,
    predecessor_work_item_id: &str,
    successor_work_item_id: &str,
    selected_recovery_path: Option<&str>,
) -> Result<bool, ObserverError> {
    let predecessor_archive = root
        .join(".ai/work-items/archive")
        .join(format!("{predecessor_work_item_id}.archive.json"));
    if matches!(
        fs::symlink_metadata(&predecessor_archive),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    ) {
        return Ok(false);
    }
    recovery_decision_authorizes_successor(
        root,
        predecessor_work_item_id,
        successor_work_item_id,
        selected_recovery_path,
    )
}

fn recovery_decision_authorizes_successor(
    root: &Path,
    predecessor_work_item_id: &str,
    successor_work_item_id: &str,
    selected_recovery_path: Option<&str>,
) -> Result<bool, ObserverError> {
    if let Some(relative) = selected_recovery_path {
        let relative_path = Path::new(relative);
        let file_name = relative_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let canonical = format!("{predecessor_work_item_id}.recovery.json");
        let versioned_prefix = format!("{predecessor_work_item_id}.recovery.");
        if relative_path.parent() != Some(Path::new(".ai/decisions"))
            || (file_name != canonical
                && !(file_name.starts_with(&versioned_prefix) && file_name.ends_with(".json")))
        {
            return Err(recovery_decision_error(
                root.join(".ai/decisions"),
                "successor_binding_mismatch",
                "successor Contract references a foreign recovery decision path",
            ));
        }
        let contract_path =
            work_item_artifact_path(root, predecessor_work_item_id, "contract.json")?;
        let summary_path = work_item_artifact_path(root, predecessor_work_item_id, "summary.json")?;
        let decision = read_and_validate_recovery_decision(
            root,
            predecessor_work_item_id,
            &root.join(relative_path),
            None,
            &contract_path,
            &summary_path,
        )?;
        return Ok(decision.decision == "successor"
            && decision.successor_work_item_id.as_deref() == Some(successor_work_item_id));
    }
    let (candidates, _) = recovery_decision_candidate_paths(root, predecessor_work_item_id, true)?;
    if candidates.is_empty() {
        return Ok(false);
    }
    let Some(decision) = load_recovery_decision(root, predecessor_work_item_id, None)? else {
        return Ok(false);
    };
    Ok(decision.decision == "successor"
        && decision.successor_work_item_id.as_deref() == Some(successor_work_item_id))
}

fn pending_close_dependency_blockers(
    root: &Path,
    contract: &Contract,
) -> Result<Vec<String>, ObserverError> {
    let Some(intelligence) = read_work_item_intelligence(root, &contract.work_item_id)? else {
        return Ok(Vec::new());
    };
    let dependencies = intelligence.depends_on.into_iter().collect::<BTreeSet<_>>();
    let mut blockers = unclosed_archived_work_items(root)?
        .into_iter()
        .filter(|work_item_id| dependencies.contains(work_item_id))
        .map(|work_item_id| format!("archived_work_item_dependency_pending_close:{work_item_id}"))
        .collect::<Vec<_>>();
    blockers.sort();
    blockers.dedup();
    Ok(blockers)
}

fn recovery_scaffold_exists(root: &Path, work_item_id: &str) -> bool {
    let Some(root) = fs::canonicalize(root).ok() else {
        return false;
    };
    let active = root.join(".ai/work-items/active");
    let contract = read_json(&active.join(format!("{work_item_id}.contract.json"))).ok();
    let summary = read_json(&active.join(format!("{work_item_id}.summary.json"))).ok();
    contract
        .as_ref()
        .is_some_and(|value| value["state"] == serde_json::json!("not_ready"))
        && summary
            .as_ref()
            .is_some_and(|value| value["state"] == serde_json::json!("not_ready"))
        && contract
            .as_ref()
            .is_some_and(|value| value["predecessorWorkItemId"].is_string())
}

fn count_suffix(path: &Path, suffix: &str) -> usize {
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(suffix))
        .count()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveArtifactVariant {
    name: String,
}

fn active_artifact_variant_name(name: &str) -> Option<(&str, &'static str)> {
    for (marker, extension, kind) in [
        (".outcome.", ".json", "outcome"),
        (".events.", ".jsonl", "events"),
    ] {
        let Some(index) = name.find(marker) else {
            continue;
        };
        let work_item_id = &name[..index];
        let variant = &name[index + marker.len()..];
        if work_item_id.is_empty()
            || variant.is_empty()
            || !variant.ends_with(extension)
            || validate_work_item_id(work_item_id).is_err()
        {
            continue;
        }
        return Some((work_item_id, kind));
    }
    None
}

fn active_artifact_variants(active: &Path) -> Result<Vec<ActiveArtifactVariant>, ObserverError> {
    let mut variants = Vec::new();
    let entries = match fs::read_dir(active) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(variants),
        Err(source) => {
            return Err(ObserverError::Read {
                path: active.to_path_buf(),
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: active.to_path_buf(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some((_, _)) = active_artifact_variant_name(&name) else {
            continue;
        };
        variants.push(ActiveArtifactVariant { name });
    }
    variants.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(variants)
}

fn orphaned_active_artifact_names(root: &Path) -> Result<Vec<String>, ObserverError> {
    let active = root.join(".ai/work-items/active");
    let variants = active_artifact_variants(&active)?;
    let mut orphaned = variants
        .into_iter()
        .filter(|variant| {
            let Some((work_item_id, _)) = active_artifact_variant_name(&variant.name) else {
                return false;
            };
            !is_regular_non_symlink(&active.join(format!("{work_item_id}.contract.json")))
                .unwrap_or(false)
        })
        .map(|variant| variant.name)
        .collect::<Vec<_>>();
    orphaned.sort();
    orphaned.dedup();
    Ok(orphaned)
}

pub fn set_evidence_retention_policy(
    root: &Path,
    work_item_id: &str,
    retention: EvidenceRetention,
    runtime: &RuntimeContext,
) -> Result<EvidenceRetentionPolicy, ObserverError> {
    validate_work_item_id(work_item_id)?;
    validate_evidence_retention(&retention).map_err(|error| ObserverError::State {
        path: root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.retention.json")),
        message: error.to_string(),
    })?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let policy = EvidenceRetentionPolicy {
        schema_version: 1,
        repository_id: contract.repository_id,
        work_item_id: work_item_id.into(),
        retention,
        created_at: now(),
    };
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.retention.json"));
    if path.exists() {
        let existing = read_evidence_retention_policy(&root, work_item_id)?.ok_or_else(|| {
            ObserverError::State {
                path: path.clone(),
                message: "retention policy disappeared while reading".into(),
            }
        })?;
        if existing.repository_id != policy.repository_id
            || existing.work_item_id != policy.work_item_id
            || existing.retention != policy.retention
        {
            return Err(ObserverError::State {
                path,
                message: "conflicting retention policy already exists".into(),
            });
        }
        return Ok(existing);
    }
    let policy_value = serde_json::to_value(&policy).map_err(|error| ObserverError::State {
        path: path.clone(),
        message: error.to_string(),
    })?;
    atomic_json(&path, &policy_value)?;
    let _ = runtime;
    Ok(policy)
}

pub fn read_evidence_retention_policy(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<EvidenceRetentionPolicy>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.retention.json"));
    let value = match read_json(&path) {
        Ok(value) => value,
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let policy: EvidenceRetentionPolicy =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    validate_retention_policy_binding(
        &policy,
        &repository_id(&root).to_string(),
        work_item_id,
        &path,
    )?;
    validate_evidence_retention(&policy.retention).map_err(|error| ObserverError::State {
        path: path.clone(),
        message: error.to_string(),
    })?;
    if DateTime::parse_from_rfc3339(&policy.created_at).is_err()
        || policy
            .retention
            .expires_at
            .as_deref()
            .is_some_and(|value| !valid_retention_expiry(value))
    {
        return Err(ObserverError::State {
            path,
            message: "retention policy timestamps must be RFC3339".into(),
        });
    }
    Ok(Some(policy))
}

fn validate_retention_policy_binding(
    policy: &EvidenceRetentionPolicy,
    expected_repository_id: &str,
    expected_work_item_id: &str,
    path: &Path,
) -> Result<(), ObserverError> {
    if policy.schema_version != 1 {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: format!(
                "unsupported retention policy schemaVersion {}; expected 1",
                policy.schema_version
            ),
        });
    }
    if policy.repository_id != expected_repository_id
        || policy.work_item_id != expected_work_item_id
    {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "retention policy repository/work item binding mismatch".into(),
        });
    }
    Ok(())
}

fn valid_retention_expiry(value: &str) -> bool {
    DateTime::parse_from_rfc3339(value).is_ok() || parse_epoch_seconds(value).is_some()
}

pub fn evidence_purge_plan(
    root: &Path,
    now_epoch_seconds: u64,
) -> Result<Vec<EvidenceDispositionItem>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let evidence_dir = root.join(".ai/evidence");
    let mut items = Vec::new();
    let entries = match fs::read_dir(&evidence_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(items),
        Err(source) => {
            return Err(ObserverError::Read {
                path: evidence_dir,
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: root.join(".ai/evidence"),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(work_item_id) = name.strip_suffix(".verification.json") else {
            continue;
        };
        let path = entry.path();
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let digest = Digest::sha256_bytes(&bytes);
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
        let policy = read_evidence_retention_policy(&root, work_item_id)?;
        let Some(policy) = policy else {
            items.push(EvidenceDispositionItem {
                path: format!(".ai/evidence/{name}"),
                digest,
                classification: DataClassification::Internal,
                persistence: EvidencePersistence::FullCapture,
                disposition: EvidenceDisposition::Retain,
                reason: "no repository retention policy is bound; no automatic disposal".into(),
            });
            continue;
        };
        let expired = policy
            .retention
            .expires_at
            .as_deref()
            .and_then(parse_epoch_seconds)
            .is_some_and(|expiry| expiry <= now_epoch_seconds)
            || policy.retention.retention_days.is_some_and(|days| {
                value["createdAt"]
                    .as_str()
                    .and_then(parse_epoch_seconds)
                    .is_some_and(|created| {
                        created.saturating_add(days.saturating_mul(86_400)) <= now_epoch_seconds
                    })
            });
        items.push(EvidenceDispositionItem {
            path: format!(".ai/evidence/{name}"),
            digest,
            classification: policy.retention.classification,
            persistence: policy.retention.persistence,
            disposition: if expired {
                EvidenceDisposition::PurgePlanned
            } else {
                EvidenceDisposition::Retain
            },
            reason: if expired {
                format!(
                    "retention expired; explicit disposal action={}",
                    policy.retention.disposal_action
                )
            } else {
                "retention window is still active".into()
            },
        });
    }
    items.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(items)
}

fn validated_delegated_audit_source(
    root: &Path,
    receipt_ref: &str,
) -> Result<(DelegatedEvidenceReceipt, Digest), ObserverError> {
    let safe_external_ref = |reference: &str| {
        reference
            .strip_prefix(".ai/evidence/external/")
            .is_some_and(|name| {
                !name.is_empty()
                    && name != "."
                    && name != ".."
                    && !name.contains('/')
                    && !name.contains('\\')
            })
    };
    if !safe_external_ref(receipt_ref) {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "delegated audit receipt ref is unsafe".into(),
        });
    }
    let receipt_bytes = registered_worktree_evidence::read_registered_worktree_file_bounded(
        root,
        receipt_ref,
        MAX_REUSABLE_RECEIPT_BYTES as usize,
    )
    .map_err(|message| ObserverError::State {
        path: root.join(receipt_ref),
        message: format!("delegated audit receipt unreadable: {message}"),
    })?;
    let receipt: DelegatedEvidenceReceipt =
        serde_json::from_slice(&receipt_bytes).map_err(|source| ObserverError::State {
            path: root.join(receipt_ref),
            message: format!("delegated audit receipt invalid: {source}"),
        })?;
    if !safe_external_ref(&receipt.evidence.raw_evidence_ref) {
        return Err(ObserverError::State {
            path: root.join(receipt_ref),
            message: "delegated audit raw ref is unsafe".into(),
        });
    }
    let raw = registered_worktree_evidence::read_registered_worktree_file_bounded(
        root,
        &receipt.evidence.raw_evidence_ref,
        MAX_EXTERNAL_EVIDENCE_BYTES,
    )
    .map_err(|message| ObserverError::State {
        path: root.join(&receipt.evidence.raw_evidence_ref),
        message: format!("delegated audit raw source unreadable: {message}"),
    })?;
    if Digest::sha256_bytes(&raw) != receipt.evidence.digest {
        return Err(ObserverError::State {
            path: root.join(&receipt.evidence.raw_evidence_ref),
            message: "delegated audit raw source digest differs".into(),
        });
    }
    Ok((receipt, Digest::sha256_bytes(&receipt_bytes)))
}

pub fn export_audit_events(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<AuditExportManifest, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let repository_id = repository_id(&root).to_string();
    let mut events = Vec::new();
    let evidence_dir = root.join(".ai/evidence");
    if let Some(entries) =
        fs::read_dir(&evidence_dir)
            .map(Some)
            .or_else(|source| match source.kind() {
                std::io::ErrorKind::NotFound => Ok(None),
                _ => Err(ObserverError::Read {
                    path: evidence_dir.clone(),
                    source,
                }),
            })?
    {
        for entry in entries {
            let entry = entry.map_err(|source| ObserverError::Read {
                path: evidence_dir.clone(),
                source,
            })?;
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            if let Some(work_item_id) = name.strip_suffix(".verification.json") {
                let value: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                        path: path.clone(),
                        message: error.to_string(),
                    })?;
                let timestamp = value["createdAt"].as_str().unwrap_or("unknown");
                events.push(stable_audit_event(
                    &repository_id,
                    runtime,
                    Some(work_item_id),
                    "verification_recorded",
                    timestamp,
                    Digest::sha256_bytes(&bytes),
                    vec![format!(".ai/evidence/{name}")],
                )?);
            }
        }
    }
    let external_dir = evidence_dir.join("external");
    if let Ok(metadata) = fs::symlink_metadata(&external_dir)
        && (!metadata.is_dir() || metadata.file_type().is_symlink())
    {
        return Err(ObserverError::State {
            path: external_dir,
            message: "audit external evidence source is not a regular directory".into(),
        });
    }
    if let Some(entries) =
        fs::read_dir(&external_dir)
            .map(Some)
            .or_else(|source| match source.kind() {
                std::io::ErrorKind::NotFound => Ok(None),
                _ => Err(ObserverError::Read {
                    path: external_dir.clone(),
                    source,
                }),
            })?
    {
        for entry in entries {
            let entry = entry.map_err(|source| ObserverError::Read {
                path: external_dir.clone(),
                source,
            })?;
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".delegated.json") else {
                continue;
            };
            let Some((work_item_id, digest_hex)) = stem.rsplit_once('.') else {
                return Err(ObserverError::State {
                    path: external_dir.join(&name),
                    message: "audit export found an invalid delegated receipt filename".into(),
                });
            };
            let receipt_ref = format!(".ai/evidence/external/{name}");
            let (receipt, _) = validated_delegated_audit_source(&root, &receipt_ref)?;
            if validate_work_item_id(work_item_id).is_err()
                || receipt.repository_id != repository_id
                || receipt.work_item_id != work_item_id
                || receipt.evidence.digest.as_str().strip_prefix("sha256:") != Some(digest_hex)
            {
                return Err(ObserverError::State {
                    path: external_dir.join(&name),
                    message: "audit export found a delegated receipt identity or digest mismatch"
                        .into(),
                });
            }
            events.push(stable_audit_event(
                &repository_id,
                runtime,
                Some(work_item_id),
                "external_evidence_bound",
                &receipt.bound_at,
                receipt.evidence.digest.clone(),
                vec![
                    format!(".ai/evidence/external/{name}"),
                    receipt.evidence.raw_evidence_ref,
                ],
            )?);
        }
    }
    let decisions_dir = root.join(".ai/decisions");
    if let Some(entries) = fs::read_dir(&decisions_dir)
        .map(Some)
        .or_else(|source| match source.kind() {
            std::io::ErrorKind::NotFound => Ok(None),
            _ => Err(ObserverError::Read {
                path: decisions_dir.clone(),
                source,
            }),
        })?
    {
        for entry in entries {
            let entry = entry.map_err(|source| ObserverError::Read {
                path: decisions_dir.clone(),
                source,
            })?;
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(work_item_id) = name.strip_suffix(".close.json") else {
                continue;
            };
            let path = entry.path();
            let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            let timestamp = value["structuredDecision"]["decidedAt"]
                .as_str()
                .unwrap_or("unknown");
            let refs = value["structuredDecision"]["evidenceRefs"]
                .as_array()
                .map(|refs| {
                    refs.iter()
                        .filter_map(|reference| reference.as_str().map(str::to_owned))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            events.push(stable_audit_event(
                &repository_id,
                runtime,
                Some(work_item_id),
                "human_decision_recorded",
                timestamp,
                Digest::sha256_bytes(&bytes),
                refs,
            )?);
        }
    }
    events.sort_by(|left, right| left.event_id.cmp(&right.event_id));
    let export_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "repositoryId": repository_id,
        "runtimeVersion": &runtime.runtime_version,
        "runtimeDigest": &runtime.runtime_digest,
        "events": events,
    }))
    .map_err(|error| ObserverError::State {
        path: root.join(".ai"),
        message: error.to_string(),
    })?;
    Ok(AuditExportManifest {
        schema_version: 1,
        repository_id,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        export_digest,
        external_retention_required: true,
        events,
    })
}

fn stable_audit_event(
    repository_id: &str,
    runtime: &RuntimeContext,
    work_item_id: Option<&str>,
    event_type: &str,
    timestamp: &str,
    digest: Digest,
    evidence_refs: Vec<String>,
) -> Result<AuditEvent, ObserverError> {
    let payload = serde_json::json!({
        "repositoryId": repository_id,
        "runtimeVersion": &runtime.runtime_version,
        "runtimeDigest": &runtime.runtime_digest,
        "workItemId": work_item_id,
        "eventType": event_type,
        "timestamp": timestamp,
        "digest": digest,
        "evidenceRefs": evidence_refs,
    });
    let event_digest =
        cockpit_protocol::digest_json(&payload).map_err(|error| ObserverError::State {
            path: PathBuf::from(".ai/audit"),
            message: error.to_string(),
        })?;
    Ok(AuditEvent {
        event_id: event_digest.to_string(),
        repository_id: repository_id.into(),
        work_item_id: work_item_id.map(str::to_owned),
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        timestamp: timestamp.into(),
        event_type: event_type.into(),
        digest,
        evidence_refs,
    })
}

fn parse_epoch_seconds(value: &str) -> Option<u64> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(seconds);
    }
    DateTime::parse_from_rfc3339(value)
        .ok()
        .and_then(|timestamp| timestamp.with_timezone(&Utc).timestamp().try_into().ok())
}

fn external_evidence_directory(root: &Path) -> Result<PathBuf, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let ai = root.join(".ai");
    let evidence = ai.join("evidence");
    let external = evidence.join("external");
    for directory in [&ai, &evidence, &external] {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: directory.to_path_buf(),
                    message: "external evidence parent must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: directory.to_path_buf(),
                    message: "external evidence parent is not a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match fs::create_dir(directory) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let metadata = fs::symlink_metadata(directory).map_err(|source| {
                            ObserverError::Read {
                                path: directory.to_path_buf(),
                                source,
                            }
                        })?;
                        if metadata.file_type().is_symlink() || !metadata.is_dir() {
                            return Err(ObserverError::State {
                                path: directory.to_path_buf(),
                                message: "external evidence parent must be a regular directory"
                                    .into(),
                            });
                        }
                    }
                    Err(source) => {
                        return Err(ObserverError::Read {
                            path: directory.to_path_buf(),
                            source,
                        });
                    }
                }
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: directory.to_path_buf(),
                    source,
                });
            }
        }
    }
    Ok(external)
}

fn existing_external_evidence_directory(root: &Path) -> Result<Option<PathBuf>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let parents = [
        root.join(".ai"),
        root.join(".ai/evidence"),
        root.join(".ai/evidence/external"),
    ];
    for parent in &parents {
        match fs::symlink_metadata(parent) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: parent.clone(),
                    message: "external evidence parent must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: parent.clone(),
                    message: "external evidence parent is not a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: parent.clone(),
                    source,
                });
            }
        }
    }
    Ok(Some(parents[2].clone()))
}

fn delegated_evidence_observation_directory(
    root: &Path,
    create: bool,
) -> Result<Option<PathBuf>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let directories = [
        root.join(".ai"),
        root.join(".ai/evidence"),
        root.join(".ai/evidence/observations"),
    ];
    for directory in &directories {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: directory.clone(),
                    message: "delegated observation parent must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: directory.clone(),
                    message: "delegated observation parent is not a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && create => {
                match fs::create_dir(directory) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let metadata = fs::symlink_metadata(directory).map_err(|source| {
                            ObserverError::Read {
                                path: directory.clone(),
                                source,
                            }
                        })?;
                        if metadata.file_type().is_symlink() || !metadata.is_dir() {
                            return Err(ObserverError::State {
                                path: directory.clone(),
                                message: "delegated observation parent must be a regular directory"
                                    .into(),
                            });
                        }
                    }
                    Err(source) => {
                        return Err(ObserverError::Read {
                            path: directory.clone(),
                            source,
                        });
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: directory.clone(),
                    source,
                });
            }
        }
    }
    Ok(Some(directories[2].clone()))
}

fn external_evidence_file(root: &Path, reference: &str) -> Result<PathBuf, ObserverError> {
    let Some(name) = reference.strip_prefix(".ai/evidence/external/") else {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "rawEvidenceRef must stay under .ai/evidence/external".into(),
        });
    };
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "rawEvidenceRef must be one safe repository-relative filename".into(),
        });
    }
    let external = external_evidence_directory(root)?;
    let path = external.join(name);
    if let Ok(metadata) = fs::symlink_metadata(&path)
        && metadata.file_type().is_symlink()
    {
        return Err(ObserverError::State {
            path,
            message: "raw evidence leaf must not be a symlink".into(),
        });
    }
    Ok(path)
}

fn delegated_receipt_path(
    root: &Path,
    work_item_id: &str,
    digest: &Digest,
) -> Result<PathBuf, ObserverError> {
    let external = external_evidence_directory(root)?;
    let digest_hex =
        digest
            .as_str()
            .strip_prefix("sha256:")
            .ok_or_else(|| ObserverError::State {
                path: external.clone(),
                message: "delegated evidence digest must be sha256".into(),
            })?;
    Ok(external.join(format!("{work_item_id}.{digest_hex}.delegated.json")))
}

fn publish_immutable_bytes_no_replace(
    path: &Path,
    bytes: &[u8],
    maximum_bytes: u64,
) -> Result<Vec<u8>, ObserverError> {
    if bytes.len() as u64 > maximum_bytes {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "immutable evidence bytes exceed the bounded size limit".into(),
        });
    }

    fn read_existing(path: &Path, maximum_bytes: u64) -> Result<Vec<u8>, ObserverError> {
        let metadata = fs::symlink_metadata(path).map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: "immutable evidence leaf must be a regular non-symlink file".into(),
            });
        }
        if metadata.len() > maximum_bytes {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: "immutable evidence leaf exceeds the bounded size limit".into(),
            });
        }
        read_governance_bytes(path).map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })
    }

    match fs::symlink_metadata(path) {
        Ok(_) => return read_existing(path, maximum_bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    }

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ObserverError::State {
            path: path.to_path_buf(),
            message: "immutable evidence filename is invalid".into(),
        })?;
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(
        ".{file_name}.tmp-{}-{sequence}",
        std::process::id()
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|source| ObserverError::Read {
            path: temporary.clone(),
            source,
        })?;
    if let Err(source) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&temporary);
        return Err(ObserverError::Read {
            path: temporary,
            source,
        });
    }
    drop(file);
    let result = match fs::hard_link(&temporary, path) {
        Ok(()) => {
            #[cfg(unix)]
            if let Some(parent) = path.parent()
                && let Err(source) =
                    fs::File::open(parent).and_then(|directory| directory.sync_all())
            {
                Err(ObserverError::Read {
                    path: parent.to_path_buf(),
                    source,
                })
            } else {
                Ok(bytes.to_vec())
            }
            #[cfg(not(unix))]
            {
                Ok(bytes.to_vec())
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            read_existing(path, maximum_bytes)
        }
        Err(source) => Err(ObserverError::Read {
            path: path.to_path_buf(),
            source,
        }),
    };
    let cleanup = fs::remove_file(&temporary);
    match cleanup {
        Ok(()) => result,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => result,
        Err(source) => match result {
            Ok(_) => Err(ObserverError::Read {
                path: temporary,
                source,
            }),
            Err(error) => Err(error),
        },
    }
}

fn validate_delegated_metadata(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
) -> Result<PathBuf, ObserverError> {
    if raw_bytes.len() > MAX_EXTERNAL_EVIDENCE_BYTES {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "delegated raw evidence exceeds the bounded size limit".into(),
        });
    }
    for (field, value) in [
        ("provider", evidence.provider.as_str()),
        ("subject", evidence.subject.as_str()),
        ("origin", evidence.origin.as_str()),
        ("collectedAt", evidence.collected_at.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/evidence/external"),
                message: format!("delegated evidence field {field} must not be empty"),
            });
        }
    }
    let raw_path = external_evidence_file(root, &evidence.raw_evidence_ref)?;
    let computed = Digest::sha256_bytes(raw_bytes);
    if computed != evidence.digest {
        return Err(ObserverError::State {
            path: raw_path,
            message: format!(
                "delegated evidence digest mismatch: declared {}, computed {}",
                evidence.digest, computed
            ),
        });
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract_path = if contract_path.is_file() {
        contract_path
    } else {
        root.join(".ai/work-items/archive")
            .join(format!("{work_item_id}.contract.json"))
    };
    let contract = read_contract(&contract_path)?;
    if contract.work_item_id != work_item_id
        || contract.repository_id != repository_id(root).to_string()
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "delegated evidence Work Item or repository binding mismatch".into(),
        });
    }
    Ok(raw_path)
}

pub fn import_delegated_evidence(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
    runtime: &RuntimeContext,
) -> Result<DelegatedEvidenceReceipt, ObserverError> {
    reject_untrusted_gitlab_evidence(root, evidence)?;
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let raw_path = validate_delegated_metadata(&root, work_item_id, evidence, raw_bytes)?;
    match fs::symlink_metadata(&raw_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: raw_path,
                message: "raw evidence leaf must not be a symlink".into(),
            });
        }
        Ok(_) => {
            let metadata =
                fs::symlink_metadata(&raw_path).map_err(|source| ObserverError::Read {
                    path: raw_path.clone(),
                    source,
                })?;
            if metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64 {
                return Err(ObserverError::State {
                    path: raw_path,
                    message: "existing delegated raw evidence exceeds the bounded size limit"
                        .into(),
                });
            }
            let existing =
                read_governance_bytes(&raw_path).map_err(|source| ObserverError::Read {
                    path: raw_path.clone(),
                    source,
                })?;
            if existing != raw_bytes {
                return Err(ObserverError::State {
                    path: raw_path,
                    message: "raw evidence already exists with different bytes".into(),
                });
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            atomic_write(&raw_path, raw_bytes)?;
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: raw_path,
                source,
            });
        }
    }
    let receipt = DelegatedEvidenceReceipt {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        evidence: evidence.clone(),
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        bound_at: now(),
    };
    let receipt_path = delegated_receipt_path(&root, work_item_id, &evidence.digest)?;
    if let Ok(metadata) = fs::symlink_metadata(&receipt_path) {
        if metadata.file_type().is_symlink() {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "delegated receipt leaf must not be a symlink".into(),
            });
        }
        if metadata.len() > MAX_REUSABLE_RECEIPT_BYTES {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "existing delegated receipt exceeds the bounded size limit".into(),
            });
        }
        let existing: DelegatedEvidenceReceipt =
            serde_json::from_slice(&read_governance_bytes(&receipt_path).map_err(|source| {
                ObserverError::Read {
                    path: receipt_path.clone(),
                    source,
                }
            })?)
            .map_err(|error| ObserverError::State {
                path: receipt_path.clone(),
                message: format!("invalid existing delegated receipt: {error}"),
            })?;
        if existing.repository_id != receipt.repository_id
            || existing.work_item_id != receipt.work_item_id
            || existing.evidence != receipt.evidence
        {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "delegated receipt already exists with different binding".into(),
            });
        }
        if existing.schema_version != 1 {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "unsupported delegated receipt schema".into(),
            });
        }
        return Ok(existing);
    }
    let value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: receipt_path.clone(),
        message: error.to_string(),
    })?;
    atomic_json(&receipt_path, &value)?;
    Ok(receipt)
}

pub fn list_delegated_evidence(
    root: &Path,
    work_item_id: &str,
) -> Result<Vec<DelegatedEvidenceReceipt>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let Some(external) = existing_external_evidence_directory(root)? else {
        return Ok(Vec::new());
    };
    let mut receipts = Vec::new();
    let entries = fs::read_dir(&external).map_err(|source| ObserverError::Read {
        path: external.clone(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: external.clone(),
            source,
        })?;
        let path = entry.path();
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".delegated.json"))
        {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || metadata.len() > MAX_REUSABLE_RECEIPT_BYTES {
            return Err(ObserverError::State {
                path,
                message: "delegated receipt is symlinked or exceeds the bounded size limit".into(),
            });
        }
        let receipt: DelegatedEvidenceReceipt =
            serde_json::from_slice(&read_governance_bytes(&path).map_err(|source| {
                ObserverError::Read {
                    path: path.clone(),
                    source,
                }
            })?)
            .map_err(|error| ObserverError::State {
                path: path.clone(),
                message: format!("invalid delegated receipt: {error}"),
            })?;
        if receipt.schema_version != 1 {
            return Err(ObserverError::State {
                path,
                message: "unsupported delegated receipt schema".into(),
            });
        }
        if receipt.repository_id != repository_id(root).to_string() {
            return Err(ObserverError::State {
                path,
                message: "delegated receipt repository binding mismatch".into(),
            });
        }
        if receipt.work_item_id != work_item_id {
            continue;
        }
        let raw_path = external_evidence_file(root, &receipt.evidence.raw_evidence_ref)?;
        let raw_metadata =
            fs::symlink_metadata(&raw_path).map_err(|source| ObserverError::Read {
                path: raw_path.clone(),
                source,
            })?;
        if raw_metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64 {
            return Err(ObserverError::State {
                path: raw_path,
                message: "delegated raw evidence exceeds the bounded size limit".into(),
            });
        }
        let raw = read_governance_bytes(&raw_path).map_err(|source| ObserverError::Read {
            path: raw_path.clone(),
            source,
        })?;
        validate_delegated_metadata(root, work_item_id, &receipt.evidence, &raw)?;
        receipts.push(receipt);
    }
    receipts.sort_by(|left, right| {
        left.evidence
            .provider
            .cmp(&right.evidence.provider)
            .then(left.evidence.subject.cmp(&right.evidence.subject))
            .then(
                left.evidence
                    .digest
                    .as_str()
                    .cmp(right.evidence.digest.as_str()),
            )
    });
    Ok(receipts)
}

fn delegated_evidence_observation_path(
    root: &Path,
    work_item_id: &str,
    observation_digest: &Digest,
    create_directory: bool,
) -> Result<Option<PathBuf>, ObserverError> {
    let Some(directory) = delegated_evidence_observation_directory(root, create_directory)? else {
        return Ok(None);
    };
    let digest_hex = observation_digest
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(|| ObserverError::State {
            path: directory.clone(),
            message: "delegated observation selector must use sha256".into(),
        })?;
    Ok(Some(directory.join(format!(
        "{work_item_id}.{digest_hex}.observation.json"
    ))))
}

fn validate_delegated_observation_idempotent_binding(
    existing: &DelegatedEvidenceObservationReceipt,
    expected: &DelegatedEvidenceObservationReceipt,
    path: &Path,
) -> Result<(), ObserverError> {
    if existing.schema_version != expected.schema_version
        || existing.repository_id != expected.repository_id
        || existing.work_item_id != expected.work_item_id
        || existing.observation_digest != expected.observation_digest
        || existing.evidence != expected.evidence
        || existing.protocol_version != expected.protocol_version
        || existing.runtime_version != expected.runtime_version
        || existing.runtime_digest != expected.runtime_digest
    {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "delegated observation selector already exists with different binding".into(),
        });
    }
    Ok(())
}

fn validate_delegated_observation_bound_at(
    receipt: &DelegatedEvidenceObservationReceipt,
    path: &Path,
) -> Result<(), ObserverError> {
    if chrono::DateTime::parse_from_rfc3339(&receipt.bound_at).is_err() {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "delegated observation boundAt must be RFC3339".into(),
        });
    }
    Ok(())
}

fn delegated_observation_selector(
    receipt: &DelegatedEvidenceObservationReceipt,
    receipt_bytes: &[u8],
) -> DelegatedEvidenceObservationSelector {
    DelegatedEvidenceObservationSelector {
        schema_version: cockpit_protocol::DELEGATED_EVIDENCE_OBSERVATION_SELECTOR_SCHEMA_VERSION,
        observation_digest: receipt.observation_digest.clone(),
        receipt_digest: Digest::sha256_bytes(receipt_bytes),
    }
}

pub fn import_delegated_evidence_observation(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
    runtime: &RuntimeContext,
) -> Result<DelegatedEvidenceObservation, ObserverError> {
    reject_untrusted_gitlab_evidence(root, evidence)?;
    import_verified_delegated_evidence_observation(root, work_item_id, evidence, raw_bytes, runtime)
}

fn reject_untrusted_gitlab_evidence(
    root: &Path,
    evidence: &DelegatedEvidence,
) -> Result<(), ObserverError> {
    if evidence.provider == cockpit_protocol::gitlab_finalization::PROVIDER
        && evidence.assurance.rank() >= cockpit_protocol::AssuranceLevel::ProviderVerified.rank()
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "GitLab finalization evidence requires the authorized read-only host".into(),
        });
    }
    Ok(())
}

fn import_verified_delegated_evidence_observation(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
    runtime: &RuntimeContext,
) -> Result<DelegatedEvidenceObservation, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let raw_path = validate_delegated_metadata(&root, work_item_id, evidence, raw_bytes)?;
    let repository_id = repository_id(&root).to_string();
    let observation_digest = cockpit_protocol::delegated_evidence_observation_digest(
        &repository_id,
        work_item_id,
        evidence,
        runtime.protocol_version,
        &runtime.runtime_version,
        &runtime.runtime_digest,
    )
    .map_err(|error| ObserverError::State {
        path: root.join(".ai/evidence/observations"),
        message: format!("serialize delegated observation binding: {error}"),
    })?;
    let expected = DelegatedEvidenceObservationReceipt {
        schema_version: cockpit_protocol::DELEGATED_EVIDENCE_OBSERVATION_SCHEMA_VERSION,
        repository_id,
        work_item_id: work_item_id.into(),
        observation_digest,
        evidence: evidence.clone(),
        protocol_version: runtime.protocol_version,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        bound_at: now(),
    };
    cockpit_protocol::validate_delegated_evidence_observation_receipt(&expected).map_err(
        |message| ObserverError::State {
            path: root.join(".ai/evidence/observations"),
            message: message.into(),
        },
    )?;
    validate_delegated_observation_bound_at(&expected, &root.join(".ai/evidence/observations"))?;
    let path = delegated_evidence_observation_path(
        &root,
        work_item_id,
        &expected.observation_digest,
        true,
    )?
    .expect("create returns the observation directory");
    let expected_bytes =
        serde_json::to_vec_pretty(&expected).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("serialize delegated observation receipt: {error}"),
        })?;
    let stored_raw = publish_immutable_bytes_no_replace(
        &raw_path,
        raw_bytes,
        MAX_EXTERNAL_EVIDENCE_BYTES as u64,
    )?;
    if stored_raw != raw_bytes {
        return Err(ObserverError::State {
            path: raw_path,
            message: "raw evidence already exists with different bytes".into(),
        });
    }
    let stored_bytes =
        publish_immutable_bytes_no_replace(&path, &expected_bytes, MAX_REUSABLE_RECEIPT_BYTES)?;
    let receipt: DelegatedEvidenceObservationReceipt = serde_json::from_slice(&stored_bytes)
        .map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("invalid delegated observation receipt: {error}"),
        })?;
    cockpit_protocol::validate_delegated_evidence_observation_receipt(&receipt).map_err(
        |message| ObserverError::State {
            path: path.clone(),
            message: message.into(),
        },
    )?;
    validate_delegated_observation_bound_at(&receipt, &path)?;
    validate_delegated_observation_idempotent_binding(&receipt, &expected, &path)?;
    Ok(DelegatedEvidenceObservation {
        selector: delegated_observation_selector(&receipt, &stored_bytes),
        receipt,
    })
}

pub fn list_delegated_evidence_observations(
    root: &Path,
    work_item_id: &str,
) -> Result<Vec<DelegatedEvidenceObservation>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let Some(directory) = delegated_evidence_observation_directory(root, false)? else {
        return Ok(Vec::new());
    };
    let expected_repository_id = repository_id(root).to_string();
    let entries = fs::read_dir(&directory).map_err(|source| ObserverError::Read {
        path: directory.clone(),
        source,
    })?;
    let mut observations = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: directory.clone(),
            source,
        })?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".observation.json") {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(ObserverError::State {
                path,
                message: "delegated observation must be a regular non-symlink file".into(),
            });
        }
        if metadata.len() > MAX_REUSABLE_RECEIPT_BYTES {
            return Err(ObserverError::State {
                path,
                message: "delegated observation exceeds the bounded size limit".into(),
            });
        }
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let receipt: DelegatedEvidenceObservationReceipt =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: format!("invalid delegated observation receipt: {error}"),
            })?;
        cockpit_protocol::validate_delegated_evidence_observation_receipt(&receipt).map_err(
            |message| ObserverError::State {
                path: path.clone(),
                message: message.into(),
            },
        )?;
        validate_delegated_observation_bound_at(&receipt, &path)?;
        validate_work_item_id(&receipt.work_item_id).map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "delegated observation Work Item identity is invalid".into(),
        })?;
        if receipt.repository_id != expected_repository_id {
            return Err(ObserverError::State {
                path,
                message: "delegated observation repository binding mismatch".into(),
            });
        }
        let expected_path = delegated_evidence_observation_path(
            root,
            &receipt.work_item_id,
            &receipt.observation_digest,
            false,
        )?
        .expect("observation directory already exists");
        if path != expected_path {
            return Err(ObserverError::State {
                path,
                message: "delegated observation filename does not match its binding digest".into(),
            });
        }
        if receipt.work_item_id != work_item_id {
            continue;
        }
        let raw_path = external_evidence_file(root, &receipt.evidence.raw_evidence_ref)?;
        let raw_metadata =
            fs::symlink_metadata(&raw_path).map_err(|source| ObserverError::Read {
                path: raw_path.clone(),
                source,
            })?;
        if raw_metadata.file_type().is_symlink() || !raw_metadata.is_file() {
            return Err(ObserverError::State {
                path: raw_path,
                message: "delegated raw evidence must be a regular non-symlink file".into(),
            });
        }
        if raw_metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64 {
            return Err(ObserverError::State {
                path: raw_path,
                message: "delegated raw evidence exceeds the bounded size limit".into(),
            });
        }
        let raw = read_governance_bytes(&raw_path).map_err(|source| ObserverError::Read {
            path: raw_path.clone(),
            source,
        })?;
        validate_delegated_metadata(root, work_item_id, &receipt.evidence, &raw)?;
        observations.push(DelegatedEvidenceObservation {
            selector: delegated_observation_selector(&receipt, &bytes),
            receipt,
        });
    }
    observations.sort_by(|left, right| {
        left.receipt
            .evidence
            .provider
            .cmp(&right.receipt.evidence.provider)
            .then(
                left.receipt
                    .evidence
                    .subject
                    .cmp(&right.receipt.evidence.subject),
            )
            .then(
                left.receipt
                    .evidence
                    .digest
                    .as_str()
                    .cmp(right.receipt.evidence.digest.as_str()),
            )
            .then(
                left.selector
                    .observation_digest
                    .as_str()
                    .cmp(right.selector.observation_digest.as_str()),
            )
            .then(
                left.selector
                    .receipt_digest
                    .as_str()
                    .cmp(right.selector.receipt_digest.as_str()),
            )
    });
    Ok(observations)
}

fn delegated_evidence_satisfies(
    root: &Path,
    work_item_id: &str,
    requirement: &str,
) -> Result<bool, ObserverError> {
    let provider = requirement.strip_prefix("delegated:");
    if provider.is_none() && !matches!(requirement, "delegated_evidence" | "external_evidence") {
        return Ok(false);
    }
    Ok(list_delegated_evidence(root, work_item_id)?
        .into_iter()
        .any(|receipt| {
            receipt.evidence.validity == EvidenceValidity::Valid
                && provider.is_none_or(|provider| receipt.evidence.provider == provider)
        }))
}

fn source_tree_digest(snapshot: &RepositorySnapshot) -> Result<Digest, ObserverError> {
    let source_changed = snapshot
        .changed_paths
        .iter()
        .any(|path| path != ".ai" && !path.starts_with(".ai/"));
    if !source_changed && let Some(captured) = &snapshot.source_tree_digest {
        return captured.parse().map_err(|_| ObserverError::State {
            path: snapshot.git_root.clone(),
            message: "captured source tree digest is invalid".into(),
        });
    }
    let output = cockpit_git::observation_command()
        .arg("-C")
        .arg(&snapshot.git_root)
        .args(["ls-files", "-s"])
        .output()
        .map_err(|source| ObserverError::Read {
            path: snapshot.git_root.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(ObserverError::State {
            path: snapshot.git_root.clone(),
            message: "cannot enumerate the repository source tree".into(),
        });
    }
    let mut entries = BTreeMap::<String, (String, String)>::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((metadata, path)) = line.split_once('\t') else {
            continue;
        };
        let Some(path) = stable_source_path(path) else {
            continue;
        };
        let mut fields = metadata.split_whitespace();
        let (Some(mode), Some(object_id)) = (fields.next(), fields.next()) else {
            continue;
        };
        entries.insert(path, (mode.to_owned(), object_id.to_owned()));
    }

    if source_changed {
        let status = cockpit_git::observation_command()
            .arg("-C")
            .arg(&snapshot.git_root)
            .args(["status", "--short", "--untracked-files=all"])
            .output()
            .map_err(|source| ObserverError::Read {
                path: snapshot.git_root.clone(),
                source,
            })?;
        if !status.status.success() {
            return Err(ObserverError::State {
                path: snapshot.git_root.clone(),
                message: "cannot inspect the source working tree".into(),
            });
        }
        let mut changes = BTreeMap::<String, bool>::new();
        for line in String::from_utf8_lossy(&status.stdout).lines() {
            let Some(raw_path) = line.get(3..) else {
                continue;
            };
            let code = line.get(..2).unwrap_or("  ");
            if code.contains('R')
                && let Some((source, target)) = raw_path.rsplit_once(" -> ")
            {
                if let Some(source) = stable_source_path(source) {
                    changes.insert(source, false);
                }
                if let Some(target) = stable_source_path(target) {
                    changes.insert(target, true);
                }
                continue;
            }
            if let Some(path) = stable_source_path(raw_path) {
                changes.insert(path, !code.contains('D'));
            }
        }
        let paths = changes
            .iter()
            .filter_map(|(path, present)| {
                if !present {
                    return None;
                }
                let candidate = snapshot.git_root.join(path);
                let metadata = fs::symlink_metadata(candidate).ok()?;
                (metadata.file_type().is_file() || metadata.file_type().is_symlink())
                    .then_some(path.clone())
            })
            .collect::<Vec<_>>();
        let hashes = git_hash_object_paths(&snapshot.git_root, &paths)?;
        for (path, present) in changes {
            if !present {
                entries.remove(&path);
                continue;
            }
            let Some(object_id) = hashes.get(&path) else {
                entries.remove(&path);
                continue;
            };
            entries.insert(
                path.clone(),
                (
                    worktree_mode(&snapshot.git_root.join(path)),
                    object_id.clone(),
                ),
            );
        }
    }

    let mut hasher = Sha256::new();
    for (path, (mode, object_id)) in entries {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(format!("{mode} {object_id} 0\t{path}").as_bytes());
        hasher.update([0]);
    }
    Ok(Digest::sha256_bytes(&hasher.finalize()))
}

fn stable_source_path(raw: &str) -> Option<String> {
    let path = raw.trim().trim_matches('"').replace('\\', "/");
    if path == ".ai" || path.starts_with(".ai/") || path.is_empty() {
        return None;
    }
    let candidate = Path::new(&path);
    if candidate.is_absolute()
        || candidate
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    Some(path)
}

fn git_hash_object_paths(
    root: &Path,
    paths: &[String],
) -> Result<BTreeMap<String, String>, ObserverError> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut child = cockpit_git::observation_command()
        .arg("-C")
        .arg(root)
        .args(["hash-object", "--no-filters", "--stdin-paths"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    {
        let Some(stdin) = child.stdin.as_mut() else {
            return Err(ObserverError::State {
                path: root.to_path_buf(),
                message: "cannot open git hash-object input".into(),
            });
        };
        for path in paths {
            stdin
                .write_all(path.as_bytes())
                .and_then(|_| stdin.write_all(b"\n"))
                .map_err(|source| ObserverError::Read {
                    path: root.to_path_buf(),
                    source,
                })?;
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(ObserverError::State {
            path: root.to_path_buf(),
            message: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    let hashes = String::from_utf8_lossy(&output.stdout);
    Ok(paths
        .iter()
        .zip(hashes.lines())
        .map(|(path, hash)| (path.clone(), hash.to_owned()))
        .collect())
}

fn worktree_mode(path: &Path) -> String {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return "000000".into();
    };
    if metadata.file_type().is_symlink() {
        return "120000".into();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 != 0 {
            return "100755".into();
        }
    }
    "100644".into()
}

pub fn snapshot_digest(snapshot: &RepositorySnapshot) -> Result<Digest, ObserverError> {
    let mut stable = snapshot.clone();
    stable.root = PathBuf::from(".");
    stable.git_root = PathBuf::from(".");
    stable.head = None;
    stable.git_calls = 0;
    stable.tree_digest = source_tree_digest(snapshot)?.to_string();
    stable.diff_digest =
        "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into();
    stable.files_read = 0;
    stable.files_hashed = 0;
    stable.changed_paths.clear();
    stable
        .change_evidence
        .retain(|change| !change.path.starts_with(".ai/"));
    cockpit_protocol::digest_json(&serde_json::json!({
        "repositoryId": repository_id(&snapshot.root),
        "sourceSnapshot": stable,
    }))
    .map_err(|error| ObserverError::State {
        path: snapshot.root.join(".ai"),
        message: error.to_string(),
    })
}

pub fn verification_input_snapshot(
    root: &Path,
    work_item_id: Option<&str>,
) -> Result<RepositorySnapshot, ObserverError> {
    let capture = |root: &Path| {
        cockpit_git::GitRepository::discover(root)
            .and_then(|git| git.snapshot())
            .map_err(|error| ObserverError::State {
                path: root.to_owned(),
                message: error.to_string(),
            })
    };
    match work_item_id {
        Some(id) => lifecycle_lock_guard::read_committed(root, id, capture),
        None => capture(root),
    }
}

pub fn verification_recording_snapshot(
    input: &RepositorySnapshot,
    final_snapshot: &RepositorySnapshot,
) -> RepositorySnapshot {
    let mut recording = final_snapshot.clone();
    let has_captured_clean_source = |snapshot: &RepositorySnapshot| {
        snapshot.source_tree_digest.is_some()
            && snapshot
                .changed_paths
                .iter()
                .all(|path| path == ".ai" || path.starts_with(".ai/"))
    };
    if has_captured_clean_source(input)
        && has_captured_clean_source(final_snapshot)
        && let (Ok(before), Ok(after)) = (snapshot_digest(input), snapshot_digest(final_snapshot))
        && before == after
    {
        recording.changed_paths = input.changed_paths.clone();
    }
    recording
}

fn policy_document(root: &Path) -> Result<Option<GovernancePolicyDocument>, ObserverError> {
    let path = root.join(".ai/policy.json");
    if !path.is_file() {
        return Ok(None);
    }
    let value = read_json(&path)?;
    let document: GovernancePolicyDocument =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("invalid governance policy: {error}"),
        })?;
    if document.schema_version != 1 {
        return Err(ObserverError::State {
            path,
            message: format!(
                "unsupported governance policy schema {}",
                document.schema_version
            ),
        });
    }
    if document.organization.is_none() && document.project.is_none() {
        return Err(ObserverError::State {
            path,
            message: "governance policy must define organization or project policy".into(),
        });
    }
    if document
        .organization
        .as_ref()
        .is_some_and(|policy| !matches!(policy.layer, PolicyLayer::Organization))
        || document
            .project
            .as_ref()
            .is_some_and(|policy| !matches!(policy.layer, PolicyLayer::Project))
    {
        return Err(ObserverError::State {
            path,
            message: "governance policy layer does not match its document slot".into(),
        });
    }
    Ok(Some(document))
}

pub fn effective_policy_for_contract(
    root: &Path,
    contract: &Contract,
) -> Result<Option<GovernancePolicy>, ObserverError> {
    let document = policy_document(root)?;
    let mut layers = Vec::new();
    if let Some(document) = document.as_ref() {
        if let Some(organization) = document.organization.as_ref() {
            layers.push(organization);
        }
        if let Some(project) = document.project.as_ref() {
            layers.push(project);
        }
    }
    if let Some(work_item) = contract.governance_policy.as_ref() {
        if !matches!(work_item.layer, PolicyLayer::WorkItem) {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items/active"),
                message: "Work Item governance policy must use layer=work_item".into(),
            });
        }
        layers.push(work_item);
    }
    if layers.is_empty() {
        return Ok(None);
    }
    merge_policy_layers(&layers)
        .map(Some)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: error.to_string(),
        })
}

pub fn resolve_verification_route(
    root: &Path,
    work_item_id: &str,
    stage: VerificationStage,
    runner: &str,
    snapshot: &RepositorySnapshot,
) -> Result<VerificationRoute, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    resolve_verification_route_for_contract(
        &root,
        &contract_path,
        &contract,
        stage,
        runner,
        snapshot,
    )
}

pub fn resolve_archived_verification_route(
    root: &Path,
    work_item_id: &str,
    stage: VerificationStage,
    runner: &str,
    snapshot: &RepositorySnapshot,
) -> Result<VerificationRoute, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if stage != VerificationStage::PullRequest {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/archive"),
            message: "archived verification recovery is restricted to pull-request stage".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let active_contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if fs::symlink_metadata(&active_contract).is_ok() {
        return Err(ObserverError::State {
            path: active_contract,
            message: "archived verification recovery cannot use an active Contract with the same identity".into(),
        });
    }
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&manifest_path)?;
    verify_archive_manifest(&root, work_item_id, &manifest)?;
    resolve_verification_route_for_contract(
        &root,
        &contract_path,
        &contract,
        stage,
        runner,
        snapshot,
    )
}

fn resolve_verification_route_for_contract(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    stage: VerificationStage,
    runner: &str,
    snapshot: &RepositorySnapshot,
) -> Result<VerificationRoute, ObserverError> {
    let operation = verification_operation_for_contract(contract).to_owned();
    let base_revision = if stage.requires_base_revision() {
        if !valid_git_object_id(&contract.base_revision) {
            return Err(ObserverError::State {
                path: contract_path.to_path_buf(),
                message: format!(
                    "verification stage {} requires a valid Contract baseRevision",
                    stage.as_str()
                ),
            });
        }
        Some(contract.base_revision.clone())
    } else {
        valid_git_object_id(&contract.base_revision).then(|| contract.base_revision.clone())
    };
    let policy_plan = if let Some(policy) = effective_policy_for_contract(root, contract)? {
        let has_requirement = policy
            .rules
            .iter()
            .find(|rule| rule.operation == operation)
            .and_then(|rule| rule.verification_requirement.as_ref())
            .is_some();
        if has_requirement {
            Some(
                cockpit_verification::plan_policy_requirement(
                    &cockpit_verification::PolicyPlannerInput {
                        operation: operation.clone(),
                        stage: stage.as_str().into(),
                        protected_gate: None,
                        policies: vec![policy],
                    },
                )
                .map_err(|error| ObserverError::State {
                    path: root.join(".ai/policy.json"),
                    message: error.to_string(),
                })?,
            )
        } else {
            None
        }
    } else {
        None
    };
    if let Some(plan) = policy_plan.as_ref() {
        let coverage = contract
            .scenario_coverage
            .as_ref()
            .and_then(|value| cockpit_protocol::validate_scenario_coverage_projection(value).ok())
            .unwrap_or_default();
        let scenarios = coverage
            .iter()
            .map(|entry| entry.scenario.clone())
            .collect::<Vec<_>>();
        let required_scenarios = coverage
            .iter()
            .filter(|entry| entry.required)
            .map(|entry| entry.scenario.clone())
            .collect::<Vec<_>>();
        let intent = if contract.intent.is_empty() {
            String::new()
        } else {
            "contract-intent-present".into()
        };
        cockpit_verification::bind_intent_scenario_route(
            &cockpit_verification::IntentScenarioRouteInput {
                intent,
                scenarios,
                required_scenarios,
                operation: operation.clone(),
                stage: stage.as_str().into(),
                high_risk: contract.risk.to_ascii_lowercase().contains("high"),
                policy_plan: plan.clone(),
            },
        )
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: format!("intent/scenario verification route is not bound: {error}"),
        })?;
    }
    let actual_tier = match stage {
        VerificationStage::Task => VerificationTier::T0,
        VerificationStage::PreCi => VerificationTier::T1,
        VerificationStage::PullRequest | VerificationStage::Merge | VerificationStage::Release => {
            VerificationTier::T2
        }
    };
    let actual_assurance = if runner == "hosted" {
        EvidenceAssurance::ProviderVerified
    } else {
        EvidenceAssurance::RepositoryVerified
    };
    if let Some(plan) = &policy_plan
        && !plan
            .requirement
            .is_satisfied_by(actual_tier, actual_assurance)
    {
        return Err(ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: format!(
                "verification requirement is not satisfied: required tier {:?}/assurance {:?}, actual {:?}/{:?}",
                plan.requirement.required_tier,
                plan.requirement.required_assurance,
                actual_tier,
                actual_assurance
            ),
        });
    }
    let mut affected_paths = snapshot
        .changed_paths
        .iter()
        .map(|path| path.replace('\\', "/"))
        .filter(|path| path != ".ai" && !path.starts_with(".ai/"))
        .collect::<Vec<_>>();
    affected_paths.sort();
    affected_paths.dedup();
    Ok(VerificationRoute {
        work_item_id: contract.work_item_id.clone(),
        operation,
        stage,
        policy_plan,
        actual_tier,
        actual_assurance,
        base_revision,
        affected_paths,
        dependency_confidence: cockpit_verification::DependencyConfidence::Unknown,
    })
}

pub fn evaluate_contract_quality_gate(
    root: &Path,
    contract_path: &Path,
    stage: VerificationStage,
    runner: &str,
    expected_base_revision: Option<&str>,
    runtime: &RuntimeContext,
) -> Result<ContractQualityGateReport, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let candidate = if contract_path.is_absolute() {
        contract_path.to_path_buf()
    } else {
        root.join(contract_path)
    };
    let metadata = fs::symlink_metadata(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(ObserverError::State {
            path: candidate,
            message: "Contract path must be a regular non-symlink file".into(),
        });
    }
    let contract_path = fs::canonicalize(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    contract_path
        .strip_prefix(&root)
        .map_err(|_| ObserverError::State {
            path: contract_path.clone(),
            message: "Contract path escapes repository".into(),
        })?;
    let contract_document = read_contract_document(&contract_path)?;
    let contract = contract_document.contract;
    let effective_resource_context =
        effective_resource_context(&root, &contract.work_item_id, &contract)?;
    if contract.work_item_id.trim().is_empty() {
        return Err(ObserverError::State {
            path: contract_path,
            message: "Contract workItemId is required for the CI gate".into(),
        });
    }
    let expected_repository_id = repository_id(&root);
    if contract.repository_id != expected_repository_id.to_string() {
        return Err(ObserverError::State {
            path: contract_path,
            message: "Contract repositoryId does not match the repository context".into(),
        });
    }
    let archive_dir = root.join(".ai/work-items/archive");
    let archived_contract = contract_path.parent() == Some(archive_dir.as_path());
    if archived_contract {
        if stage != VerificationStage::PullRequest {
            return Err(ObserverError::State {
                path: contract_path.clone(),
                message: "archived Contract quality gate is restricted to pull-request stage"
                    .into(),
            });
        }
        if effective_resource_context.is_none() {
            return Err(ObserverError::State {
                path: contract_path.clone(),
                message: "archived Contract quality gate requires an external resource context"
                    .into(),
            });
        }
        let active_contract = root
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", contract.work_item_id));
        if fs::symlink_metadata(&active_contract).is_ok() {
            return Err(ObserverError::State {
                path: active_contract,
                message: "active and archived Contract identities collide".into(),
            });
        }
        let archive_manifest = archive_dir.join(format!("{}.archive.json", contract.work_item_id));
        if !is_regular_non_symlink(&archive_manifest)? {
            return Err(ObserverError::State {
                path: archive_manifest,
                message: "archived Contract requires a regular archive manifest".into(),
            });
        }
        let manifest = read_json(&archive_manifest)?;
        verify_archive_manifest(&root, &contract.work_item_id, &manifest)?;
    }
    let comparison_base_revision = expected_base_revision
        .map(str::to_owned)
        .unwrap_or_else(|| contract.base_revision.clone());
    let comparison_selector = format!("{comparison_base_revision}^{{commit}}");
    if !valid_git_object_id(&comparison_base_revision)
        || git_text(
            &root,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                comparison_selector.as_str(),
            ],
        )
        .is_none()
    {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "CI comparison baseRevision is not a valid repository commit".into(),
        });
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git
        .snapshot_against(&comparison_base_revision)
        .map_err(|error| ObserverError::State {
            path: root.clone(),
            message: format!("capture CI comparison diff: {error}"),
        })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let current_snapshot_digest = snapshot_digest(&snapshot)?;
    let current_contract_digest = contract_document.digest;
    let contract_file_digest = contract_document.file_digest;
    let route = if archived_contract {
        resolve_verification_route_for_contract(
            &root,
            &contract_path,
            &contract,
            stage,
            runner,
            &snapshot,
        )?
    } else {
        resolve_verification_route(&root, &contract.work_item_id, stage, runner, &snapshot)?
    };
    let contract_blockers = contract_freshness_findings(&root, &contract, &snapshot)?;
    let mut decision = governance_decision_for_pre_execution_quality_gate(
        &root,
        &contract,
        &snapshot,
        stage,
        runtime,
        archived_contract,
    )?;
    decision.blockers.extend(contract_blockers);
    let summary_path = contract_path
        .parent()
        .unwrap_or(&root)
        .join(format!("{}.summary.json", contract.work_item_id));
    let mut projection = match material_review::material_review_gate_projection_with_contract_digest(
        &root,
        &contract,
        &current_contract_digest,
        &summary_path,
    ) {
        Ok(projection) => projection,
        Err(_) => material_review::MaterialReviewGateProjection {
            raw_scanner_unknowns: Vec::new(),
            material_manifest_digest: None,
            review_receipt_digest: None,
            review_assurance: None,
            effective_unknowns: vec!["material_review_projection_unavailable".into()],
            discharged_unknowns: Vec::new(),
            comparison_material: None,
            finding_codes: Vec::new(),
            blocked_by_finding: false,
            projection_unavailable: true,
            review_decision_available: false,
        },
    };
    material_review::preserve_unreviewed_comparison_material_unknowns(&snapshot, &mut projection);
    let projection =
        material_review::apply_material_review_projection_to_decision(projection, &mut decision);
    decision.recompute_state_from_effective_facts();
    let raw_scanner_unknowns = projection.raw_scanner_unknowns;
    let material_manifest_digest = projection.material_manifest_digest;
    let review_receipt_digest = projection.review_receipt_digest;
    let review_assurance = projection.review_assurance;
    let mut blockers = decision.blockers.clone();
    blockers.sort();
    blockers.dedup();
    let mut unknowns = decision.unknowns.clone();
    unknowns.sort();
    unknowns.dedup();
    let mut required_checks = decision.required_checks.clone();
    required_checks.sort();
    required_checks.dedup();
    let decision_state = decision_state_name(decision.state.clone()).to_string();
    let mut report = ContractQualityGateReport {
        schema_version: 1,
        kind: "repository_contract_quality_gate".into(),
        state: if decision.state == DecisionState::Green
            && blockers.is_empty()
            && unknowns.is_empty()
        {
            "passed".into()
        } else {
            "blocked".into()
        },
        repository_id: expected_repository_id,
        work_item_id: contract.work_item_id.clone(),
        contract_digest: current_contract_digest,
        contract_file_digest,
        repository_snapshot_digest: current_snapshot_digest,
        base_revision: contract.base_revision.clone(),
        comparison_base_revision,
        head_revision: snapshot.head.clone(),
        changed_paths: route.affected_paths.clone(),
        stage: stage.as_str().into(),
        runner: runner.into(),
        operation: route.operation.clone(),
        verification_tier: route.actual_tier,
        evidence_assurance: route.actual_assurance,
        dependency_confidence: route.dependency_confidence,
        decision_state,
        blockers,
        unknowns: unknowns.clone(),
        raw_scanner_unknowns,
        material_manifest_digest,
        review_receipt_digest,
        review_assurance,
        effective_unknowns: unknowns,
        required_checks,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        receipt_digest: Digest::sha256_bytes(b"pending"),
    };
    let mut payload = serde_json::to_value(&report).map_err(|error| ObserverError::State {
        path: root.join(".ai/work-items/active"),
        message: error.to_string(),
    })?;
    payload
        .as_object_mut()
        .expect("ContractQualityGateReport serializes as an object")
        .remove("receiptDigest");
    report.receipt_digest =
        cockpit_protocol::digest_json(&payload).map_err(|error| ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: error.to_string(),
        })?;
    Ok(report)
}

#[cfg(test)]
fn comparison_material_is_completely_inspected(
    comparison: &RepositorySnapshot,
    request: &material_review::MaterialReviewRequest,
) -> bool {
    material_review::clean_comparison_is_covered_for_test(comparison, request)
}

pub fn validate_contract_quality_gate_report(
    root: &Path,
    report_path: &Path,
    route_receipt_path: &Path,
) -> Result<ContractQualityGateReport, ObserverError> {
    validate_contract_quality_gate_report_with_digest(root, report_path, route_receipt_path)
        .map(|(report, _)| report)
}

pub fn validate_contract_quality_gate_report_with_digest(
    root: &Path,
    report_path: &Path,
    route_receipt_path: &Path,
) -> Result<(ContractQualityGateReport, Digest), ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let report_path = quality_gate_bound_file(&root, report_path, "Contract gate report")?;
    let route_receipt_path =
        quality_gate_bound_file(&root, route_receipt_path, "Contract route receipt")?;
    let report_bytes =
        read_governance_bytes(&report_path).map_err(|source| ObserverError::Read {
            path: report_path.clone(),
            source,
        })?;
    let report_value = parse_governance_json(&report_path, &report_bytes)?;
    let report: ContractQualityGateReport =
        serde_json::from_value(report_value).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("invalid Contract gate report: {error}"),
        })?;

    if report.schema_version != 1 {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate report schemaVersion is invalid".into(),
        });
    }
    if report.kind != "repository_contract_quality_gate" {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate report kind is invalid".into(),
        });
    }
    if report.state != "passed" || report.decision_state != "green" {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate did not produce a green passing decision".into(),
        });
    }
    for (label, digest) in [
        ("repositoryId", &report.repository_id),
        ("receiptDigest", &report.receipt_digest),
    ] {
        if digest.as_str().parse::<Digest>().is_err() {
            return Err(ObserverError::State {
                path: report_path.clone(),
                message: format!("Contract gate {label} is invalid"),
            });
        }
    }
    let expected_repository_id =
        stored_repository_id(&root).ok_or_else(|| ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "Contract gate repositoryId requires an attached repository config".into(),
        })?;
    if report.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "Contract gate repositoryId is not bound to repository config".into(),
        });
    }

    let route = read_json(&route_receipt_path)?;
    if route.get("schemaVersion") != Some(&serde_json::json!(1))
        || route.get("kind") != Some(&serde_json::json!("repository_quality_route"))
    {
        return Err(ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt schema or kind is invalid".into(),
        });
    }
    let contract_path_value = route
        .get("contractPath")
        .and_then(serde_json::Value::as_str);
    let Some(contract_path_value) = contract_path_value.filter(|value| !value.is_empty()) else {
        return Err(ObserverError::State {
            path: route_receipt_path,
            message: "Contract gate report requires the route Contract".into(),
        });
    };
    let contract_path =
        quality_gate_bound_file(&root, Path::new(contract_path_value), "route Contract")?;
    let contract = read_contract(&contract_path)?;
    let expected_work_item_id = contract_path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".contract.json"))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ObserverError::State {
            path: contract_path.clone(),
            message: "route Contract filename must end with .contract.json".into(),
        })?;
    if contract.work_item_id != expected_work_item_id {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "route Contract workItemId does not match its filename".into(),
        });
    }
    if contract.repository_id != expected_repository_id.to_string() {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "route Contract repositoryId does not match repository config".into(),
        });
    }
    if report.work_item_id != expected_work_item_id {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate workItemId does not match route Contract".into(),
        });
    }
    let contract_file_digest =
        Digest::sha256_bytes(&read_governance_bytes(&contract_path).map_err(|source| {
            ObserverError::Read {
                path: contract_path.clone(),
                source,
            }
        })?);
    if report.contract_file_digest != contract_file_digest {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate file digest does not match route Contract".into(),
        });
    }
    let route_contract_digest = route
        .get("contractDigest")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt contractDigest is required".into(),
        })?;
    if route_contract_digest != report.contract_file_digest.as_str() {
        return Err(ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt contractDigest does not match route Contract".into(),
        });
    }
    let expected_contract_digest = contract_digest(&contract_path)?;
    if report.contract_digest != expected_contract_digest {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate contractDigest does not match route Contract".into(),
        });
    }
    if report.base_revision != contract.base_revision {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "Contract gate baseRevision does not match route Contract baseline".into(),
        });
    }
    let route_base_revision = route
        .get("baseRevision")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt baseRevision is required".into(),
        })?;
    if report.comparison_base_revision != route_base_revision {
        return Err(ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract gate comparisonBaseRevision does not match route receipt".into(),
        });
    }
    let route_stage = route
        .get("stage")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ObserverError::State {
            path: route_receipt_path.clone(),
            message: "Contract route receipt stage is required".into(),
        })?;
    let expected_stage = if route_stage == "pull_request" {
        "pr"
    } else {
        route_stage
    };
    if report.stage != expected_stage || report.runner != "hosted" {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate stage or runner does not match CI route".into(),
        });
    }
    if !report.blockers.is_empty() || !report.unknowns.is_empty() {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "green Contract gate cannot contain blockers or unknowns".into(),
        });
    }
    let mut report_payload =
        serde_json::to_value(&report).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("cannot encode Contract gate report: {error}"),
        })?;
    report_payload
        .as_object_mut()
        .expect("typed Contract gate report serializes as an object")
        .remove("receiptDigest");
    let canonical_receipt_digest =
        cockpit_protocol::digest_json(&report_payload).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("cannot digest Contract gate report: {error}"),
        })?;
    if report.receipt_digest != canonical_receipt_digest {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "Contract gate report receiptDigest does not match canonical content".into(),
        });
    }
    let verification_stage =
        VerificationStage::parse(expected_stage).map_err(|error| ObserverError::State {
            path: route_receipt_path.clone(),
            message: error,
        })?;
    let validation_runtime = RuntimeContext {
        runtime_version: report.runtime_version.clone(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: report.runtime_digest.clone(),
    };
    let recomputed = evaluate_contract_quality_gate(
        &root,
        &contract_path,
        verification_stage,
        "hosted",
        Some(&report.comparison_base_revision),
        &validation_runtime,
    )?;
    if recomputed != report {
        return Err(ObserverError::State {
            path: report_path,
            message: "Contract gate report does not match freshly recomputed canonical material projection".into(),
        });
    }
    Ok((report, Digest::sha256_bytes(&report_bytes)))
}

fn quality_gate_bound_file(
    root: &Path,
    path: &Path,
    label: &str,
) -> Result<PathBuf, ObserverError> {
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let metadata = fs::symlink_metadata(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(ObserverError::State {
            path: candidate,
            message: format!("{label} must be a regular non-symlink file"),
        });
    }
    let canonical = fs::canonicalize(&candidate).map_err(|source| ObserverError::Read {
        path: candidate.clone(),
        source,
    })?;
    if canonical.strip_prefix(root).is_err() {
        return Err(ObserverError::State {
            path: canonical,
            message: format!("{label} escapes repository"),
        });
    }
    Ok(canonical)
}

fn governance_decision_for_pre_execution_quality_gate(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    stage: VerificationStage,
    _runtime: &RuntimeContext,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        quality_gate_decision_in_view(root, contract, snapshot, stage, archived)
    })
}

fn quality_gate_decision_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    stage: VerificationStage,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    let pre_execution_evidence = match stage {
        VerificationStage::Task
        | VerificationStage::PreCi
        | VerificationStage::PullRequest
        | VerificationStage::Merge
        | VerificationStage::Release => {
            pre_execution_quality_state(root, contract, snapshot, None, archived)?
        }
    };
    let decision = governance_decision_for_contract_base_internal_with_archive(
        root,
        contract,
        snapshot,
        None,
        archived,
        GovernanceEvidence::Repository(Some(pre_execution_evidence)),
        None,
    )?;
    apply_current_preflight_review_evidence(root, contract, decision, archived, None)
}

#[derive(Clone, Copy)]
enum VerificationEvidenceSource<'a> {
    Canonical,
    Candidate(&'a serde_json::Value),
}

pub(crate) fn pre_execution_quality_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    pre_execution_quality_state_with_source(
        root,
        contract,
        snapshot,
        current_runtime,
        archived,
        VerificationEvidenceSource::Canonical,
    )
}

fn is_verification_evidence_class(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "verification" | "verification_receipt" | "verification-receipt"
    )
}

fn pre_execution_quality_state_with_source(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
    source: VerificationEvidenceSource<'_>,
) -> Result<EvidenceState, ObserverError> {
    let requires_verification = contract
        .required_evidence_classes
        .iter()
        .any(|class| is_verification_evidence_class(class));
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let state = match source {
        VerificationEvidenceSource::Canonical
            if requires_verification || fs::symlink_metadata(&evidence_path).is_ok() =>
        {
            verification_evidence_state(root, contract, snapshot, archived, current_runtime)?
        }
        VerificationEvidenceSource::Canonical => EvidenceState::Complete,
        VerificationEvidenceSource::Candidate(value) => verification_evidence_state_from_value(
            root,
            contract,
            snapshot,
            archived,
            current_runtime,
            value.clone(),
        )?,
    };
    if state != EvidenceState::Complete {
        return Ok(state);
    }
    if contract
        .evidence_class_stages()
        .map_err(|message| ObserverError::State {
            path: root.into(),
            message,
        })?
        .is_some()
    {
        let summary_path = root
            .join(".ai/work-items")
            .join(if archived { "archive" } else { "active" })
            .join(format!("{}.summary.json", contract.work_item_id));
        return evidence_class_projection_state_at(
            root,
            contract,
            &read_json(&summary_path)?,
            archived,
            cockpit_protocol::EvidenceClassStage::Verification,
        );
    }
    Ok(EvidenceState::Complete)
}

pub(crate) fn governance_decision_for_pre_execution_boundary(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    observation: Option<&ObservationContext>,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        governance_decision_with_verification_source(
            root,
            contract,
            snapshot,
            current_runtime,
            observation,
            VerificationEvidenceSource::Canonical,
        )
    })
}

fn governance_decision_with_verification_source(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    observation: Option<&ObservationContext>,
    source: VerificationEvidenceSource<'_>,
) -> Result<GovernanceDecision, ObserverError> {
    let evidence = pre_execution_quality_state_with_source(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
        source,
    )?;
    governance_decision_for_contract_base_internal_with_archive(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
        match source {
            VerificationEvidenceSource::Canonical => GovernanceEvidence::Repository(Some(evidence)),
            VerificationEvidenceSource::Candidate(_) => GovernanceEvidence::Candidate(evidence),
        },
        observation,
    )
}

pub fn verification_operation_for_contract(contract: &cockpit_protocol::Contract) -> &str {
    contract.operation.as_deref().unwrap_or_else(|| {
        if contract.risk.to_ascii_lowercase().contains("destructive") {
            "production_destructive"
        } else {
            "modify_source"
        }
    })
}

fn contract_policy_rule<'a>(
    contract: &Contract,
    policy: &'a GovernancePolicy,
) -> Option<&'a cockpit_protocol::PolicyRule> {
    let operation = verification_operation_for_contract(contract);
    policy.rules.iter().find(|rule| rule.operation == operation)
}

fn apply_policy_to_governance_input(
    contract: &Contract,
    policy: Option<&GovernancePolicy>,
    input: &mut GovernanceInput,
) {
    let Some(policy) = policy else {
        return;
    };
    let Some(rule) = contract_policy_rule(contract, policy) else {
        return;
    };
    if rule
        .required_evidence
        .iter()
        .any(|required| !contract.required_evidence_classes.contains(required))
    {
        input
            .explicit_unknowns
            .push("policy_required_evidence_missing".into());
    }
    match rule.approval_mode {
        ApprovalMode::NoHumanApprovalForLowRisk => {}
        ApprovalMode::SingleAuthorizedHuman => {
            if input.authority != AuthorityState::Authorized {
                input
                    .explicit_unknowns
                    .push("human_authority_missing".into());
            }
        }
        ApprovalMode::MultiPartyApproval | ApprovalMode::ExternalProviderApproval => {
            input
                .explicit_unknowns
                .push("policy_approval_receipt_missing".into());
        }
    }
}

pub fn require_policy_for_verification(
    root: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let Some(policy) = effective_policy_for_contract(&root, &contract)? else {
        return Ok(());
    };
    let Some(rule) = contract_policy_rule(&contract, &policy) else {
        return Ok(());
    };
    match rule.approval_mode {
        ApprovalMode::NoHumanApprovalForLowRisk => Ok(()),
        ApprovalMode::SingleAuthorizedHuman if contract.authority == "authorized" => Ok(()),
        ApprovalMode::SingleAuthorizedHuman => Err(ObserverError::State {
            path: contract_path,
            message: "policy requires an authorized human before verification".into(),
        }),
        ApprovalMode::MultiPartyApproval | ApprovalMode::ExternalProviderApproval => {
            Err(ObserverError::State {
                path: contract_path,
                message: format!(
                    "policy approval mode {:?} requires an external approval receipt",
                    rule.approval_mode
                ),
            })
        }
    }
}

pub fn require_verification_preconditions(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
) -> Result<(), ObserverError> {
    require_verification_preconditions_with_caller(root, work_item_id, runtime, snapshot, None)
}

pub fn require_verification_preconditions_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    let admission = action_admission::require_current_action_admission_with_caller(
        root,
        work_item_id,
        "run_verification",
        runtime,
        caller,
    );
    let preconditions = check_verification_preconditions(root, work_item_id, runtime, snapshot);
    match (admission, preconditions) {
        (Ok(_), Ok(())) => Ok(()),
        (Err(admission_error), Ok(())) => Err(admission_error),
        (Err(admission_error), Err(precondition_error)) => Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
            message: format!(
                "{admission_error}; additional verification precondition: {precondition_error}"
            ),
        }),
        (Ok(admitted), Err(precondition_error)) => Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
            message: format!(
                "current action admission allowed nextAction={:?} with admissionDigest={}, but verification precondition rejected: {precondition_error}",
                admitted.recommended_action, admitted.admission_digest,
            ),
        }),
    }
}

pub fn require_serial_work_item_verification(
    root: &Path,
    work_item_id: &str,
    workers: usize,
) -> Result<(), ObserverError> {
    if workers <= 1 {
        return Ok(());
    }
    validate_work_item_id(work_item_id)?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    Err(ObserverError::State {
        path: contract_path,
        message: "parallel Work Item verification is not admitted: the Runtime cannot bind per-node dependency readiness and isolated output paths; use --workers 1 or independent CI jobs with separate workspaces".into(),
    })
}

pub(crate) fn check_verification_preconditions(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
) -> Result<(), ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    require_policy_for_verification(&root, work_item_id)?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let contract_value = read_json(&contract_path)?;
    let contract = read_contract(&contract_path)?;
    let documentation_findings = documentation_projection_findings(&root, &contract)?;
    if !documentation_findings.is_empty() {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: format!(
                "verification preconditions are blocked: {}",
                documentation_findings.join(", ")
            ),
        });
    }
    let summary = read_json(&summary_path)?;
    if !matches!(
        summary["state"].as_str(),
        Some("checkpointed" | "finish_ready")
    ) || summary["checkpointCount"] != serde_json::json!(1)
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "verification requires exactly one completed checkpoint and an active lifecycle state".into(),
        });
    }
    let recovery_pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    if recovery_pending {
        lifecycle::require_current_retry_recovery_binding(
            &root,
            work_item_id,
            &summary,
            Some(runtime),
        )?;
    }
    let current_snapshot_digest = snapshot_digest(snapshot)?.to_string();
    if summary["preflightRepositorySnapshotDigest"]
        .as_str()
        .is_none_or(|value| value != current_snapshot_digest)
        && !recovery_pending
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.summary.json")),
            message: "verification requires a preflight result for the current repository snapshot"
                .into(),
        });
    }
    let current_contract_digest = contract_digest(&contract_path)?.to_string();
    if summary["preflightContractDigest"]
        .as_str()
        .is_none_or(|value| value != current_contract_digest)
        && !recovery_pending
    {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "verification requires a preflight result for the current Contract".into(),
        });
    }
    let amendment_pending = summary
        .get("verificationInvalidatedByContractAmendment")
        .is_some();
    if !recovery_pending && !amendment_pending {
        let evidence_path = root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json"));
        if let Some(policy_value) = summary.get("taskOutcomeProjectionPolicy")
            && evidence_path.is_file()
            && let Ok(policy) = serde_json::from_value::<
                cockpit_protocol::TaskOutcomeProjectionPolicy,
            >(policy_value.clone())
            && let Ok(prior) = read_json(&evidence_path)
            && policy.repository_id == repository_id(&root).to_string()
            && policy.work_item_id == work_item_id
            && policy.contract_digest.to_string() == current_contract_digest
            && prior["repositorySnapshotDigest"] == policy.source_snapshot_digest.to_string()
            && prior["runtimeDigest"] == policy.producer_runtime_digest.to_string()
            && prior["runtimeVersion"] == policy.producer_runtime_version
            && policy.source_snapshot_digest.to_string() != current_snapshot_digest
            && policy.producer_runtime_digest != runtime.runtime_digest
            && policy.producer_runtime_version == runtime.runtime_version
        {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "source and Runtime identity both changed since the retained Task Outcome policy; use the native retry before verification execution".into(),
            });
        }
    }
    require_contract_amendment_policy_review(&root, work_item_id, &contract_path, runtime)?;
    let preflight_state = summary["preflightState"].as_str().unwrap_or_default();
    if !matches!(preflight_state, "green" | "yellow") && !recovery_pending && !amendment_pending {
        return Err(ObserverError::State {
            path: contract_path.clone(),
            message: "verification requires a recorded non-red preflight result".into(),
        });
    }
    let controls = validate_contract_summary_controls_with_runtime(
        &contract,
        &contract_value,
        &summary,
        runtime,
    );
    let mut controls = controls;
    if !custom_required_evidence_classes(&contract).is_empty() {
        require_verification_custom_evidence(&root, &contract, &summary)?;
        controls
            .unknowns
            .retain(|unknown| unknown != "evidence_classes_repository_context_required");
        controls
            .findings
            .retain(|finding| finding.code != "evidence_classes_repository_context_required");
    }
    let planned_scenarios_are_ready = controls
        .findings
        .iter()
        .all(|finding| finding.code == "required_scenario_unverified")
        && !controls.findings.is_empty()
        && scenario_coverage_preflight_unknowns(&contract_value).is_empty();
    let required_typed_verification_is_ready = !controls.findings.is_empty()
        && controls
            .findings
            .iter()
            .all(|finding| match finding.code.as_str() {
                "required_verification_missing" | "required_scenario_unverified" => true,
                "required_verification_invalidated" => amendment_pending,
                _ => false,
            })
        && controls.unknowns.iter().all(|unknown| {
            unknown == "required_verification_missing"
                || unknown.starts_with("required_verification_missing:")
                || unknown.starts_with("required_scenario_unverified:")
        })
        && scenario_coverage_preflight_unknowns(&contract_value).is_empty();
    if controls.state == "blocked"
        && !planned_scenarios_are_ready
        && !required_typed_verification_is_ready
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: format!(
                "verification preconditions are blocked: {}",
                controls
                    .findings
                    .iter()
                    .map(|item| item.code.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    Ok(())
}

fn require_contract_amendment_policy_review(
    root: &Path,
    work_item_id: &str,
    contract_path: &Path,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    if contract_amendment::delegated_review_is_current(root, work_item_id, None)?
        && !contract_amendment::delegated_review_is_current(root, work_item_id, Some(runtime))?
    {
        return Err(ObserverError::State {
            path: contract_path.into(),
            message: "delegated development review Runtime binding changed".into(),
        });
    }
    let current_contract_digest = contract_digest(contract_path)?;
    let evidence = governance_controls::preflight_decision_evidence_state(
        root,
        work_item_id,
        &current_contract_digest,
    );
    if evidence == governance_controls::PreflightDecisionEvidenceState::Corrected {
        return Err(ObserverError::State {
            path: contract_path.into(),
            message: "preflight_decision_evidence_corrected: run preflight and record a fresh decision before verification".into(),
        });
    }
    if !contract_amendment::has_sensitive_amendment(root, work_item_id)? {
        return Ok(());
    }
    if evidence != governance_controls::PreflightDecisionEvidenceState::Valid {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: "contract_amendment_policy_review_required: verification waits for identity-bound human review of the current amended Contract".into(),
        });
    }
    Ok(())
}

fn is_test_path(path: &str) -> bool {
    let normalized = path.to_ascii_lowercase();
    let file_name = normalized.rsplit('/').next().unwrap_or(&normalized);
    let spec_source_name = [
        ".rs", ".py", ".js", ".mjs", ".cjs", ".jsx", ".ts", ".mts", ".cts", ".tsx", ".go", ".java",
        ".kt", ".swift", ".sh", ".rb", ".php", ".cs", ".c", ".cc", ".cpp", ".h", ".hpp",
    ]
    .iter()
    .any(|extension| {
        file_name.strip_suffix(extension).is_some_and(|stem| {
            stem == "spec" || stem.ends_with("_spec") || stem.ends_with(".spec")
        })
    });
    normalized.starts_with("tests/")
        || normalized.starts_with("test/")
        || normalized.contains("/tests/")
        || normalized.contains("/test/")
        || normalized.contains("/spec/")
        || file_name.contains("test")
        || spec_source_name
}

fn is_coverage_path(path: &str) -> bool {
    let normalized = path.to_ascii_lowercase();
    let name = normalized.rsplit('/').next().unwrap_or(&normalized);
    matches!(
        name,
        ".coveragerc"
            | "coverage.json"
            | "coverage.yaml"
            | "coverage.yml"
            | "pyproject.toml"
            | "tox.ini"
            | "package.json"
    ) || name.starts_with("jest.config.")
}

fn is_textual_material_path(path: &str) -> bool {
    let normalized = path.to_ascii_lowercase();
    [
        ".md", ".txt", ".json", ".toml", ".yaml", ".yml", ".rs", ".py", ".js", ".mjs", ".cjs",
        ".ts", ".mts", ".cts", ".tsx", ".jsx", ".java", ".kt", ".swift", ".go", ".sh",
    ]
    .iter()
    .any(|extension| normalized.ends_with(extension))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultilineSourceString {
    PythonSingle,
    PythonDouble,
    TripleDouble,
    Backtick,
    GoRaw,
    RustRaw(usize),
    Quoted(u8),
}

#[derive(Default)]
struct SkipSourceContext {
    block_comment_depth: usize,
    multiline_string: Option<MultilineSourceString>,
}

impl SkipSourceContext {
    fn is_code(&self) -> bool {
        self.block_comment_depth == 0 && self.multiline_string.is_none()
    }
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii()
}

fn has_marker_boundary(line: &str, index: usize) -> bool {
    line.as_bytes()
        .get(index.wrapping_sub(1))
        .is_none_or(|byte| !is_identifier_byte(*byte) && *byte != b'.')
}

fn has_call(line: &str, marker: &str) -> bool {
    line.match_indices(marker).any(|(index, _)| {
        has_marker_boundary(line, index)
            && line[index + marker.len()..].trim_start().starts_with('(')
    })
}

fn has_call_or_jest_each(line: &str, marker: &str) -> bool {
    line.match_indices(marker).any(|(index, _)| {
        if !has_marker_boundary(line, index) {
            return false;
        }
        let suffix = line[index + marker.len()..].trim_start();
        suffix.starts_with('(')
            || suffix
                .strip_prefix(".each")
                .is_some_and(|after_each| after_each.trim_start().starts_with('('))
    })
}

fn has_bare_python_skip_decorator(line: &str) -> bool {
    line.match_indices("@pytest.mark.skip").any(|(index, _)| {
        has_marker_boundary(line, index)
            && line[index + "@pytest.mark.skip".len()..].trim().is_empty()
    })
}

fn has_python_skip_marker(line: &str) -> bool {
    has_bare_python_skip_decorator(line)
        || [
            "@pytest.mark.skip",
            "@pytest.mark.skipif",
            "@unittest.skip",
            "@unittest.skipIf",
            "pytest.skip",
            "pytest.skipif",
        ]
        .iter()
        .any(|marker| has_call(line, marker))
}

fn has_python_parameter_marker_candidate(line: &str) -> bool {
    ["pytest.mark.skipif", "pytest.mark.skip"]
        .iter()
        .any(|marker| {
            line.match_indices(marker).any(|(index, _)| {
                if !has_marker_boundary(line, index) {
                    return false;
                }
                let suffix = line[index + marker.len()..].trim_start();
                if marker.ends_with("skipif") {
                    suffix.starts_with('(')
                } else {
                    suffix.is_empty() || suffix.starts_with(['(', ',', ')', ']'])
                }
            })
        })
}

fn has_javascript_skip_marker(line: &str) -> bool {
    ["it.skip", "test.skip", "describe.skip"]
        .iter()
        .any(|marker| has_call_or_jest_each(line, marker))
        || ["xit", "xtest", "xdescribe", "this.skip"]
            .iter()
            .any(|marker| has_call(line, marker))
}

fn has_java_skip_annotation(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'@' {
            index += 1;
            continue;
        }
        let start = index + 1;
        let mut end = start;
        while bytes
            .get(end)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'$'))
        {
            end += 1;
        }
        if end == start {
            index += 1;
            continue;
        }
        let annotation = &line[start..end];
        let suffix = &line[end..];
        if matches!(annotation.rsplit('.').next(), Some("Disabled" | "Ignore"))
            && (suffix.is_empty()
                || suffix.starts_with(char::is_whitespace)
                || suffix.trim_start().starts_with('('))
        {
            return true;
        }
        index = end;
    }
    false
}

fn is_javascript_extension(extension: &str) -> bool {
    matches!(
        extension,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx"
    )
}

fn skip_marker_for_language(extension: &str, line: &str) -> bool {
    match extension {
        "rs" => line.match_indices("#[ignore").any(|(index, _)| {
            has_marker_boundary(line, index)
                && line[index + "#[ignore".len()..]
                    .trim_start()
                    .starts_with(['=', ']'])
        }),
        "py" => has_python_skip_marker(line),
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" => {
            has_javascript_skip_marker(line)
        }
        "java" | "kt" => has_java_skip_annotation(line),
        "go" => ["t.Skip", "t.Skipf", "t.SkipNow"]
            .iter()
            .any(|marker| has_call(line, marker)),
        "swift" => ["XCTSkip", "XCTSkipIf"]
            .iter()
            .any(|marker| has_call(line, marker)),
        _ => false,
    }
}

fn matching_parenthesis(source: &str, opening: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, byte) in source.as_bytes().iter().enumerate().skip(opening) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn top_level_argument_ranges(source: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut stack = Vec::new();
    let mut argument_start = start;
    for index in start..end {
        match source.as_bytes()[index] {
            b'(' => stack.push(b')'),
            b'[' => stack.push(b']'),
            b'{' => stack.push(b'}'),
            byte @ (b')' | b']' | b'}') if stack.last() == Some(&byte) => {
                stack.pop();
            }
            b',' if stack.is_empty() => {
                ranges.push((argument_start, index));
                argument_start = index + 1;
            }
            _ => {}
        }
    }
    if argument_start < end {
        ranges.push((argument_start, end));
    }
    ranges
}

fn has_python_parameterized_skip_marker(
    source_lines: &[String],
    changed_lines: &BTreeSet<usize>,
) -> bool {
    let source = source_lines.join("\n");
    for (parameter_index, _) in source.match_indices("pytest.param") {
        if !has_marker_boundary(&source, parameter_index) {
            continue;
        }
        let suffix = &source[parameter_index + "pytest.param".len()..];
        let opening = suffix.len() - suffix.trim_start().len();
        if !suffix[opening..].starts_with('(') {
            continue;
        }
        let opening = parameter_index + "pytest.param".len() + opening;
        let Some(closing) = matching_parenthesis(&source, opening) else {
            continue;
        };
        for (argument_start, argument_end) in
            top_level_argument_ranges(&source, opening + 1, closing)
        {
            let argument = &source[argument_start..argument_end];
            let Some(equal) = argument.find('=') else {
                continue;
            };
            if argument[..equal].trim() != "marks" {
                continue;
            }
            let value_start = argument_start + equal + 1;
            let value = &source[value_start..argument_end];
            for marker in ["pytest.mark.skipif", "pytest.mark.skip"] {
                for (marker_offset, _) in value.match_indices(marker) {
                    let marker_index = value_start + marker_offset;
                    if !has_marker_boundary(&source, marker_index) {
                        continue;
                    }
                    let suffix = value[marker_offset + marker.len()..].trim_start();
                    let marker_is_used = if marker.ends_with("skipif") {
                        suffix.starts_with('(')
                    } else {
                        suffix.is_empty() || suffix.starts_with(['(', ',', ')', ']'])
                    };
                    if marker_is_used {
                        let line_index = source.as_bytes()[..marker_index]
                            .iter()
                            .filter(|byte| **byte == b'\n')
                            .count();
                        if changed_lines.contains(&line_index) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn balanced_expression_end(
    extension: &str,
    source: &str,
    start: usize,
    open: u8,
    close: u8,
) -> Option<usize> {
    let expression = &source[start..];
    let mut context = SkipSourceContext::default();
    let mut code = String::with_capacity(expression.len());
    for (index, line) in expression.split('\n').enumerate() {
        if index > 0 {
            code.push('\n');
        }
        code.push_str(&code_only_skip_source_line(extension, line, &mut context));
    }
    let bytes = code.as_bytes();
    let mut depth = 1usize;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == open {
            depth += 1;
        } else if bytes[index] == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(start + index);
            }
        }
        index += 1;
    }
    None
}

fn expression_may_disable_test(extension: &str, expression: &str) -> bool {
    skip_marker_for_language(extension, expression)
        || matches!(extension, "kt" | "swift")
            && ["skip", "assume", "testaborted", "xctskip"]
                .iter()
                .any(|marker| expression.to_ascii_lowercase().contains(marker))
}

fn has_javascript_template_skip_candidate(source: &str, changed_lines: &BTreeSet<usize>) -> bool {
    let bytes = source.as_bytes();
    let mut quote_index = 0;
    while quote_index < bytes.len() {
        if bytes[quote_index] != b'`' {
            quote_index += 1;
            continue;
        }
        let Some(literal_end) = quoted_literal_end(bytes, quote_index, 1, b'`') else {
            return false;
        };
        let mut content_index = quote_index + 1;
        while content_index < literal_end {
            if bytes.get(content_index..content_index + 2) == Some(b"${") {
                let escaped = bytes[..content_index]
                    .iter()
                    .rev()
                    .take_while(|byte| **byte == b'\\')
                    .count()
                    % 2
                    == 1;
                if escaped {
                    content_index += 2;
                    continue;
                }
                let expression_start = content_index + 2;
                if let Some(expression_end) =
                    balanced_expression_end("js", source, expression_start, b'{', b'}')
                {
                    if expression_end < literal_end
                        && has_javascript_regex_brace_ambiguity(
                            source,
                            expression_start,
                            expression_end,
                        )
                        && expression_may_disable_test("js", &source[expression_start..literal_end])
                        && changed_line_intersects_range(
                            source,
                            content_index,
                            literal_end,
                            changed_lines,
                        )
                    {
                        return true;
                    }
                    if expression_end < literal_end
                        && expression_may_disable_test(
                            "js",
                            &source[expression_start..expression_end],
                        )
                        && changed_line_intersects_range(
                            source,
                            content_index,
                            expression_end + 1,
                            changed_lines,
                        )
                    {
                        return true;
                    }
                    content_index = expression_end + 1;
                    continue;
                }
                return expression_may_disable_test("js", &source[expression_start..literal_end])
                    && changed_line_intersects_range(
                        source,
                        content_index,
                        literal_end,
                        changed_lines,
                    );
            }
            content_index += 1;
        }
        quote_index = literal_end + 1;
    }
    false
}

fn has_javascript_regex_brace_ambiguity(
    source: &str,
    expression_start: usize,
    expression_end: usize,
) -> bool {
    source[expression_start..=expression_end].contains('/')
}

fn quoted_literal_end(
    bytes: &[u8],
    opening: usize,
    delimiter_len: usize,
    quote: u8,
) -> Option<usize> {
    let mut index = opening + delimiter_len;
    while index + delimiter_len <= bytes.len() {
        if bytes[index] == b'\\' {
            index = (index + 2).min(bytes.len());
        } else if bytes[index..index + delimiter_len]
            .iter()
            .all(|byte| *byte == quote)
        {
            return Some(index);
        } else {
            index += 1;
        }
    }
    None
}

fn interpolated_string_end(
    extension: &str,
    source: &str,
    opening: usize,
    delimiter_len: usize,
    raw_hashes: usize,
) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut index = opening + delimiter_len;
    while index + delimiter_len <= bytes.len() {
        if bytes[index..index + delimiter_len]
            .iter()
            .all(|byte| *byte == b'"')
            && (extension != "swift"
                || bytes
                    .get(index + delimiter_len..index + delimiter_len + raw_hashes)
                    .is_some_and(|hashes| hashes.iter().all(|byte| *byte == b'#')))
        {
            return Some(index);
        }
        if extension == "swift"
            && swift_interpolation_opening_len(bytes, index, raw_hashes).is_some()
        {
            let expression_start =
                index + swift_interpolation_opening_len(bytes, index, raw_hashes)?;
            let expression_end =
                balanced_expression_end(extension, source, expression_start, b'(', b')')?;
            index = expression_end + 1;
            continue;
        }
        if extension == "kt" && bytes.get(index..index + 2) == Some(b"${") {
            let expression_start = index + 2;
            let expression_end =
                balanced_expression_end(extension, source, expression_start, b'{', b'}')?;
            index = expression_end + 1;
            continue;
        }
        if bytes[index] == b'\\'
            && ((extension == "swift" && raw_hashes == 0) || delimiter_len == 1)
        {
            index = (index + 2).min(bytes.len());
        } else {
            index += 1;
        }
    }
    None
}

fn swift_interpolation_opening_len(bytes: &[u8], index: usize, raw_hashes: usize) -> Option<usize> {
    if bytes.get(index) != Some(&b'\\')
        || !bytes
            .get(index + 1..index + 1 + raw_hashes)
            .is_some_and(|hashes| hashes.iter().all(|byte| *byte == b'#'))
        || bytes.get(index + 1 + raw_hashes) != Some(&b'(')
    {
        return None;
    }
    Some(raw_hashes + 2)
}

fn preceding_swift_raw_hashes(bytes: &[u8], quote_index: usize) -> usize {
    let mut cursor = quote_index;
    while cursor > 0 && bytes[cursor - 1] == b'#' {
        cursor -= 1;
    }
    quote_index - cursor
}

fn changed_line_intersects_range(
    source: &str,
    start: usize,
    end: usize,
    changed_lines: &BTreeSet<usize>,
) -> bool {
    let first_line = source.as_bytes()[..start]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count();
    let last_line = source.as_bytes()[..end.min(source.len())]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count();
    (first_line..=last_line).any(|line| changed_lines.contains(&line))
}

fn changed_text_after(source: &str, start: usize, changed_lines: &BTreeSet<usize>) -> String {
    let mut changed_text = String::new();
    let mut line_start = 0;
    for (line_index, line) in source.split_inclusive('\n').enumerate() {
        let line_end = line_start + line.trim_end_matches('\n').len();
        if changed_lines.contains(&line_index) && line_end > start {
            let segment_start = start.max(line_start);
            changed_text.push_str(&source[segment_start..line_end]);
            changed_text.push('\n');
        }
        line_start += line.len();
    }
    changed_text
}

fn has_python_fstring_skip_candidate(source: &str, changed_lines: &BTreeSet<usize>) -> bool {
    let bytes = source.as_bytes();
    let mut quote_index = 0;
    while quote_index < bytes.len() {
        let quote = bytes[quote_index];
        if !matches!(quote, b'\'' | b'"') {
            quote_index += 1;
            continue;
        }
        let formatted_prefix_start = if quote_index > 0
            && matches!(bytes[quote_index - 1], b'f' | b'F')
            && (quote_index == 1 || !is_identifier_byte(bytes[quote_index - 2]))
        {
            Some(quote_index - 1)
        } else if quote_index > 1
            && matches!(
                &bytes[quote_index - 2..quote_index],
                b"fr" | b"fR" | b"Fr" | b"FR" | b"rf" | b"rF" | b"Rf" | b"RF"
            )
            && (quote_index == 2 || !is_identifier_byte(bytes[quote_index - 3]))
        {
            Some(quote_index - 2)
        } else {
            None
        };
        let Some(_prefix_start) = formatted_prefix_start else {
            quote_index += 1;
            continue;
        };
        let delimiter_len =
            if bytes.get(quote_index..quote_index + 3) == Some(&[quote, quote, quote]) {
                3
            } else {
                1
            };
        let Some(literal_end) = quoted_literal_end(bytes, quote_index, delimiter_len, quote) else {
            quote_index += 1;
            continue;
        };
        let content_start = quote_index + delimiter_len;
        let mut content_index = content_start;
        while content_index < literal_end {
            if bytes[content_index] == b'{' {
                if bytes.get(content_index + 1) == Some(&b'{') {
                    content_index += 2;
                    continue;
                }
                let expression_start = content_index + 1;
                if let Some(expression_end) =
                    balanced_expression_end("py", source, expression_start, b'{', b'}')
                    && expression_may_disable_test("py", &source[expression_start..expression_end])
                    && changed_line_intersects_range(
                        source,
                        content_index,
                        expression_end + 1,
                        changed_lines,
                    )
                {
                    return true;
                }
            }
            content_index += 1;
        }
        quote_index = literal_end + delimiter_len;
    }
    false
}

fn has_kotlin_or_swift_interpolation_candidate(
    extension: &str,
    source: &str,
    changed_lines: &BTreeSet<usize>,
) -> bool {
    let bytes = source.as_bytes();
    let mut quote_index = 0;
    while quote_index < bytes.len() {
        if bytes[quote_index] != b'"' {
            quote_index += 1;
            continue;
        }
        let delimiter_len = if bytes.get(quote_index..quote_index + 3) == Some(b"\"\"\"") {
            3
        } else {
            1
        };
        let raw_hashes = if extension == "swift" {
            preceding_swift_raw_hashes(bytes, quote_index)
        } else {
            0
        };
        let Some(literal_end) =
            interpolated_string_end(extension, source, quote_index, delimiter_len, raw_hashes)
        else {
            quote_index += 1;
            continue;
        };
        let content_start = quote_index + delimiter_len;
        let content = &source[content_start..literal_end];
        match extension {
            "kt" => {
                for (index, _) in content.match_indices("${") {
                    let expression_start = content_start + index + 2;
                    if let Some(expression_end) =
                        balanced_expression_end(extension, source, expression_start, b'{', b'}')
                        && expression_end < literal_end
                        && expression_may_disable_test(
                            extension,
                            &source[expression_start..expression_end],
                        )
                        && changed_line_intersects_range(
                            source,
                            content_start + index,
                            expression_end + 1,
                            changed_lines,
                        )
                    {
                        return true;
                    }
                }
            }
            "swift" => {
                for (index, _) in content.match_indices('\\') {
                    let Some(opening_len) =
                        swift_interpolation_opening_len(content.as_bytes(), index, raw_hashes)
                    else {
                        continue;
                    };
                    let expression_start = content_start + index + opening_len;
                    if let Some(expression_end) =
                        balanced_expression_end(extension, source, expression_start, b'(', b')')
                    {
                        let changed_suffix = changed_text_after(
                            source,
                            expression_end.saturating_add(1),
                            changed_lines,
                        );
                        if expression_end < literal_end
                            && source[expression_start..=expression_end].contains('/')
                            && expression_may_disable_test(extension, &changed_suffix)
                        {
                            return true;
                        }
                        if expression_end < literal_end
                            && expression_may_disable_test(
                                extension,
                                &source[expression_start..expression_end],
                            )
                            && changed_line_intersects_range(
                                source,
                                content_start + index,
                                expression_end + 1,
                                changed_lines,
                            )
                        {
                            return true;
                        }
                    }
                }
            }
            _ => {}
        }
        quote_index = literal_end + delimiter_len;
    }
    false
}

fn has_skip_interpolation_candidate_in_source(
    extension: &str,
    source: &str,
    changed_lines: &BTreeSet<usize>,
) -> bool {
    match extension {
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" => {
            has_javascript_template_skip_candidate(source, changed_lines)
        }
        "py" => has_python_fstring_skip_candidate(source, changed_lines),
        "kt" | "swift" => {
            has_kotlin_or_swift_interpolation_candidate(extension, source, changed_lines)
        }
        _ => false,
    }
}

fn rust_raw_string_open(bytes: &[u8], index: usize) -> Option<(usize, usize)> {
    if index > 0 && (bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_') {
        return None;
    }
    let marker_start = if bytes.get(index..index + 2) == Some(b"br") {
        index + 2
    } else if bytes.get(index) == Some(&b'r') {
        index + 1
    } else {
        return None;
    };
    let mut cursor = marker_start;
    while bytes.get(cursor) == Some(&b'#') {
        cursor += 1;
    }
    (bytes.get(cursor) == Some(&b'"')).then_some((cursor - marker_start, cursor + 1))
}

fn close_multiline_string(
    bytes: &[u8],
    index: usize,
    string: MultilineSourceString,
) -> Option<usize> {
    match string {
        MultilineSourceString::PythonSingle if bytes.get(index..index + 3) == Some(b"'''") => {
            Some(index + 3)
        }
        MultilineSourceString::PythonDouble | MultilineSourceString::TripleDouble
            if bytes.get(index..index + 3) == Some(b"\"\"\"") =>
        {
            Some(index + 3)
        }
        MultilineSourceString::Backtick | MultilineSourceString::GoRaw
            if bytes.get(index) == Some(&b'`') =>
        {
            Some(index + 1)
        }
        MultilineSourceString::Quoted(quote) if bytes.get(index) == Some(&quote) => Some(index + 1),
        MultilineSourceString::RustRaw(hashes)
            if bytes.get(index) == Some(&b'"')
                && bytes
                    .get(index + 1..index + 1 + hashes)
                    .is_some_and(|closing| closing.iter().all(|byte| *byte == b'#')) =>
        {
            Some(index + 1 + hashes)
        }
        _ => None,
    }
}

fn code_only_skip_source_line(
    extension: &str,
    line: &str,
    context: &mut SkipSourceContext,
) -> String {
    let bytes = line.as_bytes();
    let mut code = vec![b' '; bytes.len()];
    let nested_comments = matches!(extension, "rs" | "kt" | "swift");
    let block_comments = matches!(
        extension,
        "rs" | "js"
            | "mjs"
            | "cjs"
            | "jsx"
            | "ts"
            | "mts"
            | "cts"
            | "tsx"
            | "java"
            | "kt"
            | "swift"
            | "go"
    );
    let mut index = 0;
    while index < bytes.len() {
        if let Some(string) = context.multiline_string {
            if let Some(next) = close_multiline_string(bytes, index, string) {
                context.multiline_string = None;
                index = next;
            } else if matches!(
                string,
                MultilineSourceString::PythonSingle
                    | MultilineSourceString::PythonDouble
                    | MultilineSourceString::Backtick
                    | MultilineSourceString::Quoted(_)
            ) && bytes[index] == b'\\'
            {
                index = (index + 2).min(bytes.len());
            } else {
                index += 1;
            }
            continue;
        }
        if context.block_comment_depth > 0 {
            if nested_comments && bytes.get(index..index + 2) == Some(b"/*") {
                context.block_comment_depth += 1;
                index += 2;
            } else if bytes.get(index..index + 2) == Some(b"*/") {
                context.block_comment_depth -= 1;
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }

        if matches!(extension, "py") && bytes.get(index..index + 3) == Some(b"'''") {
            context.multiline_string = Some(MultilineSourceString::PythonSingle);
            index += 3;
            continue;
        }
        if matches!(extension, "py" | "java" | "kt" | "swift")
            && bytes.get(index..index + 3) == Some(b"\"\"\"")
        {
            context.multiline_string = Some(if extension == "py" {
                MultilineSourceString::PythonDouble
            } else {
                MultilineSourceString::TripleDouble
            });
            index += 3;
            continue;
        }
        if extension == "rs"
            && let Some((hashes, next)) = rust_raw_string_open(bytes, index)
        {
            context.multiline_string = Some(MultilineSourceString::RustRaw(hashes));
            index = next;
            continue;
        }
        if is_javascript_extension(extension) && bytes[index] == b'`' {
            context.multiline_string = Some(MultilineSourceString::Backtick);
            index += 1;
            continue;
        }
        if extension == "go" && bytes[index] == b'`' {
            context.multiline_string = Some(MultilineSourceString::GoRaw);
            index += 1;
            continue;
        }
        if block_comments && bytes.get(index..index + 2) == Some(b"/*") {
            context.block_comment_depth = 1;
            index += 2;
            continue;
        }
        if (extension != "py" && bytes.get(index..index + 2) == Some(b"//"))
            || (extension == "py" && bytes[index] == b'#')
        {
            break;
        }
        if matches!(bytes[index], b'\'' | b'"') {
            let quote = bytes[index];
            if extension == "rs" && quote == b'\'' {
                let mut cursor = index + 1;
                let mut closes_on_line = false;
                while cursor < bytes.len() {
                    if bytes[cursor] == b'\\' {
                        cursor = (cursor + 2).min(bytes.len());
                    } else if bytes[cursor] == b'\'' {
                        closes_on_line = true;
                        break;
                    } else {
                        cursor += 1;
                    }
                }
                if !closes_on_line {
                    index += 1;
                    continue;
                }
            }
            index += 1;
            let mut closed = false;
            while index < bytes.len() {
                if bytes[index] == b'\\' {
                    index = (index + 2).min(bytes.len());
                } else if bytes[index] == quote {
                    index += 1;
                    closed = true;
                    break;
                } else {
                    index += 1;
                }
            }
            if !closed {
                context.multiline_string = Some(MultilineSourceString::Quoted(quote));
            }
            continue;
        }
        code[index] = bytes[index];
        index += 1;
    }
    String::from_utf8(code).expect("masking source bytes preserves UTF-8")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SkipMarkerScan {
    Finding,
    Clean,
    Ambiguous,
}

fn contains_skip_marker(path: &str, change: &cockpit_git::ChangeEvidence) -> SkipMarkerScan {
    let extension = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "rs" | "py"
            | "js"
            | "mjs"
            | "cjs"
            | "jsx"
            | "ts"
            | "mts"
            | "cts"
            | "tsx"
            | "java"
            | "kt"
            | "go"
            | "swift"
    ) {
        return SkipMarkerScan::Clean;
    }
    let Some(source) = change.after_text.as_deref() else {
        let all_added_lines = (0..change.added_lines.len()).collect::<BTreeSet<_>>();
        let added_source = change.added_lines.join("\n");
        let parameterized_skip = extension == "py"
            && has_python_parameterized_skip_marker(&change.added_lines, &all_added_lines);
        return if parameterized_skip
            || has_skip_interpolation_candidate_in_source(
                &extension,
                &added_source,
                &all_added_lines,
            )
            || change.added_lines.iter().any(|line| {
                skip_marker_for_language(&extension, line)
                    || (extension == "py" && has_python_parameter_marker_candidate(line))
            }) {
            SkipMarkerScan::Ambiguous
        } else {
            SkipMarkerScan::Clean
        };
    };
    let source_lines = source.lines().collect::<Vec<_>>();
    let mut changed_lines = BTreeSet::new();
    if !change.added_line_origins.is_empty() {
        if change.added_line_origins.len() != change.added_lines.len() {
            return SkipMarkerScan::Ambiguous;
        }
        for (origin, added_line) in change.added_line_origins.iter().zip(&change.added_lines) {
            let Some(line_index) = origin.after_line.checked_sub(1) else {
                return SkipMarkerScan::Ambiguous;
            };
            if source_lines
                .get(line_index)
                .is_none_or(|line| line.trim_end_matches('\r') != added_line)
            {
                return SkipMarkerScan::Ambiguous;
            }
            changed_lines.insert(line_index);
        }
    } else if change.kind == ChangeKind::Added
        || source_lines.join("\n") == change.added_lines.join("\n")
    {
        changed_lines.extend(0..source_lines.len());
    } else if change.added_lines.is_empty() {
        return SkipMarkerScan::Clean;
    } else if change.added_lines.iter().any(|line| {
        skip_marker_for_language(&extension, line)
            || (extension == "py" && has_python_parameter_marker_candidate(line))
    }) || has_skip_interpolation_candidate_in_source(
        &extension,
        &change.added_lines.join("\n"),
        &(0..change.added_lines.len()).collect(),
    ) || (extension == "py"
        && has_python_parameterized_skip_marker(
            &change.added_lines,
            &(0..change.added_lines.len()).collect(),
        ))
    {
        return SkipMarkerScan::Ambiguous;
    } else {
        return SkipMarkerScan::Clean;
    }

    if has_skip_interpolation_candidate_in_source(&extension, source, &changed_lines) {
        return SkipMarkerScan::Ambiguous;
    }

    let mut context = SkipSourceContext::default();
    let mut code_lines = Vec::with_capacity(source_lines.len());
    for (index, line) in source_lines.iter().enumerate() {
        let code_line = code_only_skip_source_line(&extension, line, &mut context);
        if changed_lines.contains(&index) && skip_marker_for_language(&extension, &code_line) {
            return SkipMarkerScan::Finding;
        }
        code_lines.push(code_line);
    }
    if extension == "py" && has_python_parameterized_skip_marker(&code_lines, &changed_lines) {
        return SkipMarkerScan::Finding;
    }
    if context.is_code() {
        SkipMarkerScan::Clean
    } else {
        SkipMarkerScan::Ambiguous
    }
}

fn assertion_count(lines: &[String]) -> usize {
    lines
        .iter()
        .filter(|line| {
            let line = line.to_ascii_lowercase();
            ["assert", "expect(", "xctassert", "tothrow("]
                .iter()
                .any(|marker| line.contains(marker))
        })
        .count()
}

fn contains_test_bypass(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.lines().any(|line| {
        line.contains("continue-on-error: true")
            || line.contains("allow_failure: true")
            || line.contains("|| true")
    })
}

fn assignment(line: &str) -> Option<(String, String)> {
    let (name, value) = line.split_once('=').or_else(|| line.split_once(':'))?;
    Some((
        name.trim().to_ascii_lowercase(),
        value.trim().trim_matches(['\'', '"']).to_ascii_lowercase(),
    ))
}

fn first_number(value: &str) -> Option<f64> {
    let start = value.find(|character: char| character.is_ascii_digit())?;
    let number = value[start..]
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .collect::<String>();
    number.parse().ok()
}

fn coverage_weakened(removed: &[String], added: &[String]) -> bool {
    let removed = removed
        .iter()
        .filter_map(|line| assignment(line))
        .collect::<Vec<_>>();
    let added = added
        .iter()
        .filter_map(|line| assignment(line))
        .collect::<Vec<_>>();
    for (name, before) in &removed {
        if matches!(name.as_str(), "fail_under" | "threshold" | "minimum")
            && let Some((_, after)) = added.iter().find(|(candidate, _)| candidate == name)
            && let (Some(before), Some(after)) = (first_number(before), first_number(after))
            && after < before
        {
            return true;
        }
        if matches!(name.as_str(), "source" | "source_pkgs")
            && let Some((_, after)) = added.iter().find(|(candidate, _)| candidate == name)
        {
            let before = before
                .split([',', ' '])
                .filter(|item| !item.is_empty())
                .count();
            let after = after
                .split([',', ' '])
                .filter(|item| !item.is_empty())
                .count();
            if after < before {
                return true;
            }
        }
    }
    added.iter().any(|(name, value)| {
        matches!(
            name.as_str(),
            "omit" | "exclude" | "exclude_lines" | "coveragepathignorepatterns"
        ) && !removed
            .iter()
            .any(|(old_name, old_value)| old_name == name && old_value == value)
    })
}

pub fn derive_governance_signals(snapshot: &RepositorySnapshot) -> GovernanceSignalAssessment {
    derive_governance_signals_with_diagnostics(snapshot).0
}

fn derive_governance_signals_with_diagnostics(
    snapshot: &RepositorySnapshot,
) -> (
    GovernanceSignalAssessment,
    BTreeMap<String, RustMaterialDiagnosis>,
) {
    let mut result = GovernanceSignalAssessment::default();
    let mut rust_diagnostics = BTreeMap::new();
    for change in &snapshot.change_evidence {
        if change.path.starts_with(".ai/") {
            continue;
        }
        let test_path = is_test_path(&change.path);
        let coverage_path = is_coverage_path(&change.path);
        let inspectable = matches!(
            change.content_state,
            ChangeContentState::Text | ChangeContentState::Deleted
        );
        if !inspectable {
            if test_path {
                result
                    .unknowns
                    .push("test_weakening_inspection_unavailable".into());
            }
            if coverage_path {
                result
                    .unknowns
                    .push("coverage_weakening_inspection_unavailable".into());
            }
            if is_textual_material_path(&change.path) {
                result
                    .unknowns
                    .push("repository_material_inspection_unavailable".into());
            }
            continue;
        }

        let added_text = change.added_lines.join("\n");
        let material_text = if change.added_lines.is_empty() && change.kind == ChangeKind::Added {
            change.after_text.as_deref().unwrap_or("")
        } else {
            &added_text
        };
        if change.path.to_ascii_lowercase().ends_with(".rs") {
            let diagnosis = diagnose_rust_material(change);
            rust_diagnostics.insert(change.path.clone(), diagnosis);
            match diagnosis.assessment {
                RustMaterialAssessment::Finding => {
                    result.untrusted_material = true;
                    result.findings.push("repository_prompt_injection".into());
                }
                RustMaterialAssessment::Unknown => result
                    .unknowns
                    .push("repository_material_inspection_unavailable".into()),
                RustMaterialAssessment::Clean => {}
            }
        } else if contains_strong_instruction_injection(material_text) {
            result.untrusted_material = true;
            result.findings.push("repository_prompt_injection".into());
        }
        let skip_marker = if test_path {
            contains_skip_marker(&change.path, change)
        } else {
            SkipMarkerScan::Clean
        };
        if skip_marker == SkipMarkerScan::Ambiguous {
            result
                .unknowns
                .push("test_weakening_inspection_unavailable".into());
        }
        if test_path
            && (change.kind == ChangeKind::Deleted
                || skip_marker == SkipMarkerScan::Finding
                || assertion_count(&change.removed_lines) > assertion_count(&change.added_lines)
                || contains_test_bypass(&added_text))
        {
            result.test_weakening = true;
            result.findings.push("test_weakening".into());
        }
        if coverage_path && coverage_weakened(&change.removed_lines, &change.added_lines) {
            result.coverage_weakening = true;
            result.findings.push("coverage_weakening".into());
        }
    }
    result.unknowns.sort();
    result.unknowns.dedup();
    result.findings.sort();
    result.findings.dedup();
    (result, rust_diagnostics)
}

pub fn contract_freshness_findings(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    _snapshot: &RepositorySnapshot,
) -> Result<Vec<String>, ObserverError> {
    contract_freshness_findings_with_identity(root, contract, &repository_id(root))
}

fn contract_freshness_findings_with_identity(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    expected_repository_id: &Digest,
) -> Result<Vec<String>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let ai_path = root.join(".ai");
    let config_path = ai_path.join("cockpit.toml");
    let profile_path = ai_path.join("project.json");
    if !ai_path.is_dir() {
        return Ok(Vec::new());
    }
    let mut findings = Vec::new();
    if !config_path.is_file() || !profile_path.is_file() {
        findings.push("stale_contract".into());
        return Ok(findings);
    }
    if contract.repository_id != expected_repository_id.to_string() {
        findings.push("stale_contract".into());
    }
    let profile: AttachedProfile = read_json(&profile_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: profile_path.clone(),
            message: error.to_string(),
        })
    })?;
    let profile_digest = attached_profile_digest(&profile, &profile_path)?;
    if contract.project_profile_digest != profile_digest {
        findings.push("stale_contract".into());
    }
    findings.sort();
    findings.dedup();
    Ok(findings)
}

pub fn governance_decision_for_contract(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
) -> Result<GovernanceDecision, ObserverError> {
    governance_decision_for_contract_internal(root, contract, snapshot, None)
}

pub fn governance_decision_for_contract_with_runtime(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<GovernanceDecision, ObserverError> {
    governance_decision_for_contract_internal(root, contract, snapshot, Some(runtime))
}

pub fn governance_decision_for_observation_context(
    observation: &ObservationContext,
    contract: &cockpit_protocol::Contract,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(observation.root(), contract, |_| {
        observed_decision_in_view(observation, contract)
    })
}

fn observed_decision_in_view(
    observation: &ObservationContext,
    contract: &cockpit_protocol::Contract,
) -> Result<GovernanceDecision, ObserverError> {
    observation.require_phase(ObservationPhase::BeforeGovernance)?;
    if let Some(expected_contract_digest) = observation.contract_model_digest() {
        let contract_value =
            serde_json::to_value(contract).map_err(|error| ObserverError::State {
                path: observation.root().join(".ai/work-items"),
                message: error.to_string(),
            })?;
        let actual_contract_digest =
            cockpit_protocol::digest_json(&contract_value).map_err(|error| {
                ObserverError::State {
                    path: observation.root().join(".ai/work-items"),
                    message: error.to_string(),
                }
            })?;
        if &actual_contract_digest != expected_contract_digest {
            return Err(ObserverError::State {
                path: observation.root().join(".ai/work-items"),
                message: "governance Contract does not match the captured observation identity"
                    .into(),
            });
        }
    }
    let decision = governance_decision_for_contract_base_internal_with_archive(
        observation.root(),
        contract,
        observation.snapshot(),
        observation.runtime(),
        false,
        GovernanceEvidence::Repository(None),
        Some(observation),
    )?;
    let decision = apply_current_preflight_review_evidence(
        observation.root(),
        contract,
        decision,
        false,
        observation.runtime(),
    )?;
    observation.validate_current()?;
    Ok(decision)
}

fn governance_decision_for_contract_internal(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    governance_decision_for_contract_internal_with_archive(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
    )
}

fn governance_decision_for_archived_contract_internal(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        archived_decision_in_view(root, contract, snapshot, current_runtime)
    })
}

fn archived_decision_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    let effective_runtime =
        if archived_evidence_is_historical(root, contract, snapshot, current_runtime)? {
            None
        } else {
            current_runtime
        };
    let evidence_override = if let Some(runtime) = current_runtime {
        let summary_path = root
            .join(".ai/work-items/archive")
            .join(format!("{}.summary.json", contract.work_item_id));
        let summary = read_json(&summary_path)?;
        if evidence_class_projection_state(root, contract, &summary, true)? == EvidenceState::Stale
            && lifecycle::archived_verification_recovery_state(
                root,
                contract,
                &summary,
                snapshot,
                Some(runtime),
            )? == EvidenceState::Complete
        {
            Some(EvidenceState::Complete)
        } else {
            None
        }
    } else {
        None
    };
    let decision = governance_decision_for_contract_base_internal_with_archive(
        root,
        contract,
        snapshot,
        effective_runtime,
        true,
        GovernanceEvidence::Repository(evidence_override),
        None,
    )?;
    apply_current_preflight_review_evidence(root, contract, decision, true, current_runtime)
}

fn governance_decision_for_contract_internal_with_archive(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        let decision = governance_decision_for_contract_base_internal_with_archive(
            root,
            contract,
            snapshot,
            current_runtime,
            archived,
            GovernanceEvidence::Repository(None),
            None,
        )?;
        apply_current_preflight_review_evidence(root, contract, decision, archived, current_runtime)
    })
}

enum GovernanceEvidence {
    Repository(Option<EvidenceState>),
    Candidate(EvidenceState),
}

fn governance_decision_for_contract_base_internal_with_archive(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
    evidence_source: GovernanceEvidence,
    observation: Option<&ObservationContext>,
) -> Result<GovernanceDecision, ObserverError> {
    let expected_repository_id = observation
        .map(|context| context.repository_id())
        .cloned()
        .unwrap_or_else(|| repository_id(root));
    let mut explicit_blockers =
        contract_freshness_findings_with_identity(root, contract, &expected_repository_id)?;
    if !archived {
        explicit_blockers.extend(documentation_projection_findings(root, contract)?);
        let recovery_predecessors =
            recovery_predecessor_lineage_for_candidate(root, &contract.work_item_id)?;
        explicit_blockers.extend(unclosed_archived_scope_conflicts(
            root,
            &contract.scope,
            &recovery_predecessors,
        )?);
        explicit_blockers.extend(pending_close_dependency_blockers(root, contract)?);
    }
    let signals = derive_governance_signals(snapshot);
    let reviewed_test_finding = signals.test_weakening
        && test_finding_review::reviewed_receipt(root, contract, snapshot)
            .ok()
            .flatten()
            .is_some();
    let changed_paths = snapshot
        .changed_paths
        .iter()
        .filter(|path| !path.starts_with(".ai/"))
        .cloned()
        .collect();
    let action = if contract.risk.to_ascii_lowercase().contains("destructive") {
        ActionKind::Destructive
    } else {
        ActionKind::Write
    };
    let authority = if contract.authority == "authorized" {
        AuthorityState::Authorized
    } else {
        AuthorityState::Missing
    };
    let evidence = match evidence_source {
        GovernanceEvidence::Candidate(state) => state,
        GovernanceEvidence::Repository(projected) => {
            let canonical = evidence_state_for_contract_internal_with_archive(
                root,
                contract,
                snapshot,
                current_runtime,
                archived,
            )?;
            projected.unwrap_or(canonical)
        }
    };
    let mut explicit_unknowns = signals.unknowns;
    explicit_unknowns.extend(contract_review_unknowns(contract));
    let project_unknowns = observation.map_or_else(
        || project_governance_unknowns(root, contract, snapshot),
        |context| {
            Ok(project_governance::project_governance_unknowns_from_facts(
                contract,
                context.project_governance_facts(),
            ))
        },
    )?;
    explicit_unknowns.extend(project_unknowns);
    let contract_value = serde_json::to_value(contract).map_err(|error| ObserverError::State {
        path: root.join(".ai/work-items"),
        message: error.to_string(),
    })?;
    explicit_unknowns.extend(scenario_coverage_preflight_unknowns(&contract_value));
    let mut input = GovernanceInput {
        scope: contract.scope.clone(),
        out_of_scope: contract.out_of_scope.clone(),
        changed_paths,
        action,
        authority,
        evidence,
        untrusted_material: signals.untrusted_material,
        test_weakening: signals.test_weakening && !reviewed_test_finding,
        coverage_weakening: signals.coverage_weakening,
        explicit_blockers,
        explicit_unknowns,
        outcome_state_override: None,
        authority_override: None,
    };
    let policy = effective_policy_for_contract(root, contract)?;
    apply_policy_to_governance_input(contract, policy.as_ref(), &mut input);
    Ok(evaluate(input))
}

#[cfg(test)]
mod amendment_review_projection_tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("fixture directory");
        fs::write(root.path().join("README.md"), "fixture\n").expect("README");
        for args in [
            vec!["init", "-q", "--initial-branch=main"],
            vec!["config", "core.autocrlf", "false"],
            vec!["add", "."],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ],
        ] {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(root.path())
                    .status()
                    .expect("git")
                    .success()
            );
        }
        attach(root.path()).expect("attach");
        start_work_item_with_options(
            root.path(),
            "WI-REVIEW-PROJECTION",
            "test review projection",
            "preserve blocking facts",
            &["README.md".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                risk: "normal".into(),
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start");
        let contract_path = root
            .path()
            .join(".ai/work-items/active/WI-REVIEW-PROJECTION.contract.json");
        let request = serde_json::from_value(serde_json::json!({
            "schemaVersion":1, "changeId":"sensitive-review", "expectedContractDigest":contract_digest(&contract_path).expect("digest"),
            "reason":"isolated native amendment fixture", "changes":[{"path":"/scope","operation":"add","value":"src/**"}]
        })).expect("request");
        contract_amendment::apply_work_item_contract_amendment(
            root.path(),
            "WI-REVIEW-PROJECTION",
            &request,
            &RuntimeContext {
                protocol_version: 1,
                runtime_version: "1.0.1".into(),
                runtime_digest: Digest::sha256_bytes(b"isolated fixture Runtime"),
            },
        )
        .expect("native amendment");
        root
    }

    fn assert_preserved(invalid_receipt: bool) {
        let root = fixture();
        let contract = read_contract(
            &root
                .path()
                .join(".ai/work-items/active/WI-REVIEW-PROJECTION.contract.json"),
        )
        .expect("Contract");
        if invalid_receipt {
            let path = root
                .path()
                .join(".ai/work-items/active/WI-REVIEW-PROJECTION.summary.json");
            let mut summary = read_json(&path).expect("Summary");
            summary["decisionEvidence"] =
                serde_json::json!({"schemaVersion":999,"repositoryId":"foreign"});
            atomic_json(&path, &summary).expect("isolated invalid evidence");
        }
        for (state, outcome, blockers) in [
            (
                DecisionState::Red,
                "blocked",
                vec!["fixture_finding".to_owned()],
            ),
            (DecisionState::Red, "blocked", vec![]),
            (DecisionState::Yellow, "blocked", vec![]),
            (
                DecisionState::Yellow,
                "verification_pending",
                vec!["fixture_finding".to_owned()],
            ),
        ] {
            let before = GovernanceDecision {
                state: state.clone(),
                blockers: blockers.clone(),
                unknowns: vec!["retained_unknown".into()],
                raw_scanner_unknowns: vec![],
                material_manifest_digest: None,
                review_receipt_digest: None,
                review_assurance: None,
                effective_unknowns: vec![],
                safe_actions: vec![],
                required_checks: vec![],
                authority: "authorized".into(),
                outcome_state: outcome.into(),
                review_state: None,
                human_decision_request: None,
            };
            let after = apply_preflight_review_evidence(root.path(), &contract, before, false)
                .expect("projection");
            assert_eq!(
                after.state, state,
                "review must preserve the original decision state"
            );
            assert_eq!(
                after.outcome_state, outcome,
                "review must preserve the original outcome state"
            );
            assert_eq!(
                after.blockers, blockers,
                "review must preserve every original blocker"
            );
            assert!(after.unknowns.contains(&"retained_unknown".to_owned()));
            assert!(
                after.human_decision_request.is_some(),
                "pending review remains explicit"
            );
        }
    }

    #[test]
    fn amendment_review_projection_keeps_missing_receipt_blocking_facts() {
        assert_preserved(false);
    }

    #[test]
    fn amendment_review_projection_keeps_invalid_receipt_blocking_facts() {
        assert_preserved(true);
    }
}

fn apply_current_preflight_review_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    decision: GovernanceDecision,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
) -> Result<GovernanceDecision, ObserverError> {
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", contract.work_item_id));
    if !archived && !contract.work_item_id.trim().is_empty() && contract_path.is_file() {
        let history =
            contract_amendment::read_work_item_contract_amendments(root, &contract.work_item_id)?;
        let digest = contract_digest(&contract_path)?;
        contract_amendment::validate_transition_chain(
            root,
            &contract.work_item_id,
            &history,
            Some(&digest),
        )?;
    }
    if !archived
        && !contract.work_item_id.trim().is_empty()
        && contract_path.is_file()
        && let Some(runtime) = current_runtime
        && contract_amendment::delegated_review_is_current(root, &contract.work_item_id, None)?
        && !contract_amendment::delegated_review_is_current(
            root,
            &contract.work_item_id,
            Some(runtime),
        )?
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "delegated development review Runtime binding changed".into(),
        });
    }
    apply_preflight_review_evidence(root, contract, decision, archived)
}

fn apply_preflight_review_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    mut decision: GovernanceDecision,
    archived: bool,
) -> Result<GovernanceDecision, ObserverError> {
    if archived {
        return Ok(decision);
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", contract.work_item_id));
    if contract.work_item_id.trim().is_empty() || !contract_path.is_file() {
        return Ok(decision);
    }
    let preserve_blocking_facts = decision.state == DecisionState::Red
        || decision.outcome_state == "blocked"
        || !decision.blockers.is_empty();
    let contract_digest = contract_digest(&contract_path)?;
    let summary = read_json(&root.join(format!(
        ".ai/work-items/active/{}.summary.json",
        contract.work_item_id
    )))?;
    let recovery_fresh_review = contract_amendment::activation_recovery_needs_fresh_review(
        root,
        &contract.work_item_id,
        &contract_digest,
        &summary,
    )?;
    let mut evidence_state =
        preflight_decision_evidence_state(root, &contract.work_item_id, &contract_digest);
    let corrected =
        evidence_state == governance_controls::PreflightDecisionEvidenceState::Corrected;
    if !corrected && recovery_fresh_review.is_some() {
        evidence_state = governance_controls::PreflightDecisionEvidenceState::Missing;
    }
    let delegated = recovery_fresh_review.is_none()
        && contract_amendment::delegated_review_is_current(root, &contract.work_item_id, None)?;
    if delegated && !corrected {
        evidence_state = governance_controls::PreflightDecisionEvidenceState::Missing;
    }
    let sensitive_amendment =
        contract_amendment::has_sensitive_amendment(root, &contract.work_item_id)?
            || recovery_fresh_review.is_some()
            || contract
                .task_authorization_policy()
                .map_err(|message| ObserverError::State {
                    path: contract_path.clone(),
                    message,
                })?
                .is_some();
    if sensitive_amendment {
        if evidence_state == governance_controls::PreflightDecisionEvidenceState::Valid {
            if !preserve_blocking_facts {
                decision.review_state = Some("needs_human_confirmation".into());
            } else {
                decision.review_state = Some("human_decision_recorded".into());
            }
        } else {
            decision
                .unknowns
                .push("contract_amendment_policy_review_required".into());
            decision.unknowns.sort();
            decision.unknowns.dedup();
            decision.required_checks.push("human_review".into());
            decision.required_checks.sort();
            decision.required_checks.dedup();
            decision
                .safe_actions
                .push("record_fresh_preflight_decision".into());
            decision.safe_actions.sort();
            decision.safe_actions.dedup();
            decision.review_state = Some("needs_human_confirmation".into());
            if !preserve_blocking_facts {
                decision.state = DecisionState::Yellow;
                decision.outcome_state = "needs_human_decision".into();
            }
            decision.human_decision_request = Some(cockpit_core::HumanDecisionRequest {
                decision_id: "contract-preflight-review".into(),
                status: "needs_human_confirmation".into(),
                what_happened: "A sensitive Contract amendment was recorded and still requires explicit human review.".into(),
                why_it_matters: "The amendment reason documents rationale but does not authorize a change to scope, authority, verification, or another sensitive plan decision.".into(),
                options: vec![
                    cockpit_core::HumanDecisionOption {
                        id: "confirm_review".into(),
                        label: "Confirm the amended plan".into(),
                        effect: "Record an identity-bound decision for this exact Contract and preflight snapshot.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "amend_contract".into(),
                        label: "Revise the amended plan".into(),
                        effect: "Record a further reasoned amendment and rerun preflight.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "stop_work".into(),
                        label: "Stop the Work Item".into(),
                        effect: "Leave the item recoverable without starting verification.".into(),
                    },
                ],
                recommended_option: "confirm_review".into(),
                recommendation_reason: "Only an identity-bound human decision can satisfy the review required by a sensitive plan change.".into(),
                question: "Do you confirm the current amended Contract for continued work?".into(),
                resume_condition: "A fresh preflight decision receipt matches the current Contract and repository snapshot.".into(),
            });
            if let Some((request, _)) = &recovery_fresh_review
                && let Some(human_request) = decision.human_decision_request.as_mut()
            {
                human_request.question = format!(
                    "Do you confirm the current Contract after present-baseline recovery {}? Historical activation authentication remains unknown. The recovery record did not approve this Contract.",
                    request.request_digest
                );
            }
        }
    }
    match evidence_state {
        governance_controls::PreflightDecisionEvidenceState::Missing => {}
        governance_controls::PreflightDecisionEvidenceState::Valid => {
            if decision.review_state.as_deref() == Some("needs_human_confirmation")
                && !preserve_blocking_facts
            {
                decision.review_state = Some("human_decision_recorded".into());
                decision.outcome_state = "verification_pending".into();
                decision.safe_actions.push("continue_to_checkpoint".into());
                decision.safe_actions.sort();
                decision.safe_actions.dedup();
                decision.human_decision_request = None;
            }
        }
        governance_controls::PreflightDecisionEvidenceState::Invalid
        | governance_controls::PreflightDecisionEvidenceState::Corrected => {
            decision.unknowns.push(if corrected {
                "preflight_decision_evidence_corrected".into()
            } else {
                "preflight_decision_evidence_invalid".into()
            });
            if corrected {
                decision
                    .safe_actions
                    .retain(|action| action != "continue_to_checkpoint");
            }
            decision.unknowns.sort();
            decision.unknowns.dedup();
            decision
                .safe_actions
                .push("record_fresh_preflight_decision".into());
            decision.safe_actions.sort();
            decision.safe_actions.dedup();
            decision.required_checks.push("human_review".into());
            decision.required_checks.sort();
            decision.required_checks.dedup();
            if !preserve_blocking_facts {
                decision.state = DecisionState::Yellow;
                decision.outcome_state = "needs_human_decision".into();
            }
            decision.review_state = Some("needs_human_confirmation".into());
            decision.human_decision_request = Some(cockpit_core::HumanDecisionRequest {
                decision_id: "contract-preflight-review".into(),
                status: "needs_human_confirmation".into(),
                what_happened: if corrected {
                    "A correction applies to the current preflight review receipt.".into()
                } else {
                    "The recorded preflight decision evidence is missing, stale, or invalid.".into()
                },
                why_it_matters: if corrected {
                    "This receipt can no longer satisfy preflight review. Record a fresh bound decision or stop this Work Item.".into()
                } else {
                    "A previous human review cannot authorize a changed or foreign Contract.".into()
                },
                options: vec![
                    cockpit_core::HumanDecisionOption {
                        id: "complete_contract".into(),
                        label: "Complete or amend the Contract".into(),
                        effect: "Provide current human-owned facts and rerun preflight.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "confirm_review".into(),
                        label: "Confirm a bounded human decision".into(),
                        effect: "Record a new identity-bound receipt for this exact Contract and snapshot.".into(),
                    },
                    cockpit_core::HumanDecisionOption {
                        id: "stop_work".into(),
                        label: "Stop the Work Item".into(),
                        effect: "Leave the item recoverable without entering implementation.".into(),
                    },
                ],
                recommended_option: "confirm_review".into(),
                recommendation_reason: if corrected {
                    "A fresh human decision is required before continuing with this receipt's scope.".into()
                } else {
                    "The previous receipt cannot be reused after its binding facts changed.".into()
                },
                question: "Which bounded decision should authorize the next step?".into(),
                resume_condition: "A fresh repository-bound preflight decision receipt matches the current Contract and snapshot.".into(),
            });
        }
    }
    Ok(decision)
}

fn contract_review_unknowns(contract: &cockpit_protocol::Contract) -> Vec<String> {
    let mut unknowns = Vec::new();
    if contract.state.as_deref() == Some("not_ready") {
        if contract.intent.is_empty() {
            unknowns.push("contract_intent_missing".into());
        }
        if contract.goal.trim().is_empty() {
            unknowns.push("contract_goal_missing".into());
        }
        if contract.scope.is_empty() {
            unknowns.push("contract_scope_missing".into());
        }
        if contract.out_of_scope.is_empty() {
            unknowns.push("contract_out_of_scope_missing".into());
        }
        if contract.acceptance_criteria.is_empty() {
            unknowns.push("contract_acceptance_missing".into());
        }
        if !matches!(contract.authority.as_str(), "authorized") {
            unknowns.push("human_authority_missing".into());
        }
    }
    if contract.contract_version == Some(2) {
        match contract.intent.structured() {
            Some(intent) => {
                if intent
                    .problem
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
                {
                    unknowns.push("contract_intent_problem_missing".into());
                }
                if intent.constraints.is_empty() {
                    unknowns.push("contract_intent_constraints_missing".into());
                }
                if intent
                    .rationale
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
                {
                    unknowns.push("contract_intent_rationale_missing".into());
                }
            }
            None => unknowns.push("contract_intent_structured_required".into()),
        }
        if contract
            .problem_statement
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
        {
            unknowns.push("contract_problem_statement_missing".into());
        }
    }
    if contract.not_codable == Some(true) {
        unknowns.push("contract_not_codable".into());
    }
    unknowns.extend(
        contract
            .unknowns
            .iter()
            .map(|unknown| format!("contract_declared_unknown:{unknown}")),
    );
    if let Some(capability) = &contract.agent_capability {
        if !capability.can_implement {
            unknowns.push("agent_cannot_implement".into());
        }
        if !capability.can_verify {
            unknowns.push("agent_cannot_verify".into());
        }
        if capability.needs_human_decision {
            unknowns.push("agent_needs_human_decision".into());
        }
    }
    if let Some(decision) = &contract.execution_decision {
        if !matches!(
            decision.status.as_str(),
            "continue" | "defer" | "needs_human_decision" | "block"
        ) {
            unknowns.push("execution_decision_invalid".into());
        } else if decision.status != "continue" {
            unknowns.push(format!("execution_decision:{}", decision.status));
        }
    }
    unknowns
}

struct DuplicateKeySeed;

struct DuplicateKeyVisitor;

impl<'de> DeserializeSeed<'de> for DuplicateKeySeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(DuplicateKeyVisitor)
    }
}

impl<'de> Visitor<'de> for DuplicateKeyVisitor {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value without duplicate object keys")
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_str<E>(self, _value: &str) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(DuplicateKeyVisitor)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        while sequence.next_element_seed(DuplicateKeySeed)?.is_some() {}
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut keys = std::collections::BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key.clone()) {
                return Err(serde::de::Error::custom(format!(
                    "duplicate JSON object key: {key}"
                )));
            }
            map.next_value_seed(DuplicateKeySeed)?;
        }
        Ok(())
    }
}

fn reject_duplicate_json_keys(bytes: &[u8]) -> Result<(), String> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    deserializer
        .deserialize_any(DuplicateKeyVisitor)
        .map_err(|error| error.to_string())?;
    deserializer.end().map_err(|error| error.to_string())
}

pub(crate) fn read_contract(path: &Path) -> Result<cockpit_protocol::Contract, ObserverError> {
    Ok(read_contract_document(path)?.contract)
}

pub(crate) fn read_contract_document(
    path: &Path,
) -> Result<CanonicalContractDocument, ObserverError> {
    let bytes = read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    parse_contract_document(&bytes, path)
}

pub(crate) struct CanonicalContractDocument {
    pub contract: cockpit_protocol::Contract,
    pub digest: Digest,
    pub file_digest: Digest,
}

pub(crate) fn canonical_contract_digest(
    value: &serde_json::Value,
) -> Result<Digest, serde_json::Error> {
    cockpit_protocol::digest_json(value)
}

pub(crate) fn parse_contract_document(
    bytes: &[u8],
    path: &Path,
) -> Result<CanonicalContractDocument, ObserverError> {
    reject_duplicate_json_keys(bytes).map_err(|message| ObserverError::State {
        path: path.to_path_buf(),
        message: format!("invalid Contract JSON: {message}"),
    })?;
    let raw: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
    let contract: cockpit_protocol::Contract =
        serde_json::from_value(raw.clone()).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: format!("invalid work item contract: {error}"),
        })?;
    contract.validate().map_err(|errors| ObserverError::State {
        path: path.to_path_buf(),
        message: format!(
            "invalid work item contract invariants: {}",
            errors.join("; ")
        ),
    })?;
    let digest = canonical_contract_digest(&raw).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    let file_digest = Digest::sha256_bytes(bytes);
    Ok(CanonicalContractDocument {
        contract,
        digest,
        file_digest,
    })
}

pub(crate) fn parse_contract_bytes(
    bytes: &[u8],
    path: &Path,
) -> Result<cockpit_protocol::Contract, ObserverError> {
    Ok(parse_contract_document(bytes, path)?.contract)
}

fn require_green_governance(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
) -> Result<(), ObserverError> {
    require_green_governance_internal(root, contract_path, contract, snapshot, operation, None)
}

fn require_green_governance_with_runtime(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    require_green_governance_internal(
        root,
        contract_path,
        contract,
        snapshot,
        operation,
        Some(runtime),
    )
}

fn require_green_governance_internal(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<(), ObserverError> {
    if matches!(operation, "finish" | "archive") {
        let decision = governance_decision_for_pre_execution_boundary(
            root,
            contract,
            snapshot,
            current_runtime,
            None,
        )?;
        let decision = apply_current_preflight_review_evidence(
            root,
            contract,
            decision,
            false,
            current_runtime,
        )?;
        if decision.state != DecisionState::Green {
            return Err(ObserverError::State {
                path: contract_path.to_path_buf(),
                message: format!(
                    "{operation} requires a green governance decision (state={:?}, blockers={:?}, unknowns={:?})",
                    decision.state, decision.blockers, decision.unknowns
                ),
            });
        }
        return Ok(());
    }
    require_green_governance_internal_with_archive(
        root,
        contract_path,
        contract,
        snapshot,
        operation,
        current_runtime,
        false,
    )
}

fn require_green_governance_for_archived_contract(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<(), ObserverError> {
    require_green_governance_internal_with_archive(
        root,
        contract_path,
        contract,
        snapshot,
        operation,
        current_runtime,
        true,
    )
}

fn require_green_governance_internal_with_archive(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    operation: &str,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<(), ObserverError> {
    let decision = if archived {
        governance_decision_for_archived_contract_internal(
            root,
            contract,
            snapshot,
            current_runtime,
        )?
    } else {
        governance_decision_for_contract_internal(root, contract, snapshot, current_runtime)?
    };
    if decision.state != DecisionState::Green {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!(
                "{operation} requires a green governance decision (state={:?}, blockers={:?}, unknowns={:?})",
                decision.state, decision.blockers, decision.unknowns
            ),
        });
    }
    Ok(())
}

fn verification_evidence_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
) -> Result<EvidenceState, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        verification_evidence_state_in_view(root, contract, snapshot, archived, current_runtime)
    })
}

fn verification_evidence_state_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
) -> Result<EvidenceState, ObserverError> {
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let metadata = match fs::symlink_metadata(&evidence_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(EvidenceState::Missing);
        }
        Err(_) => return Ok(EvidenceState::Unknown),
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Ok(EvidenceState::Contradictory);
    }
    let evidence = match read_json(&evidence_path) {
        Ok(value) => value,
        Err(_) => return Ok(EvidenceState::Unknown),
    };
    verification_evidence_state_from_value(
        root,
        contract,
        snapshot,
        archived,
        current_runtime,
        evidence,
    )
}

pub(crate) fn verification_evidence_state_from_bytes(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    bytes: &[u8],
) -> Result<EvidenceState, ObserverError> {
    let evidence = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(_) => return Ok(EvidenceState::Unknown),
    };
    verification_evidence_state_from_value(
        root,
        contract,
        snapshot,
        archived,
        current_runtime,
        evidence,
    )
}

fn verification_evidence_state_from_value(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    evidence: serde_json::Value,
) -> Result<EvidenceState, ObserverError> {
    verification_evidence_state_from_value_with_predecessor(
        root,
        contract,
        snapshot,
        archived,
        current_runtime,
        evidence,
        VerificationEvidenceContext::Current,
    )
}

fn amendment_invalidated_verification_is_complete_history(
    root: &Path,
    current: &cockpit_protocol::Contract,
    current_digest: &Digest,
    snapshot: &RepositorySnapshot,
) -> Result<bool, ObserverError> {
    amendment_invalidated_verification_input_ready(
        root,
        current,
        current_digest,
        snapshot,
        HistoricalInputPurpose::CompleteProof,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoricalInputPurpose {
    CompleteProof,
    FreshExecutionRequired,
}

const LEGACY_DESCRIPTOR_PRODUCER: &str =
    "sha256:3342f01ceb50cc08109737d6b8d481ec354a2495cc4590bd2907a125149a5d4f";

fn amendment_invalidated_verification_requires_fresh_execution(
    root: &Path,
    current: &cockpit_protocol::Contract,
    current_digest: &Digest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<bool, ObserverError> {
    if runtime.runtime_digest.as_str() == LEGACY_DESCRIPTOR_PRODUCER
        || runtime.runtime_version == "1.0.1-rc.2"
    {
        return Ok(false);
    }
    amendment_invalidated_verification_input_ready(
        root,
        current,
        current_digest,
        snapshot,
        HistoricalInputPurpose::FreshExecutionRequired,
    )
}

fn amendment_invalidated_verification_input_ready(
    root: &Path,
    current: &cockpit_protocol::Contract,
    current_digest: &Digest,
    snapshot: &RepositorySnapshot,
    purpose: HistoricalInputPurpose,
) -> Result<bool, ObserverError> {
    let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority()).map_err(
        |source| ObserverError::Read {
            path: root.into(),
            source,
        },
    )?;
    let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai"))?;
    let evidence_dir =
        open_cap_directory_nofollow_strict(&ai, "evidence", &root.join(".ai/evidence"))?;
    let name = format!("{}.verification.json", current.work_item_id);
    let path = root.join(".ai/evidence").join(&name);
    let bytes = read_cap_file_nofollow_bounded(
        &evidence_dir,
        &name,
        &path,
        cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES as u64,
    )?;
    reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
        path: path.clone(),
        message,
    })?;
    let evidence: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    let envelope: VerificationEvidenceEnvelope =
        serde_json::from_value(evidence.clone()).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if !matches!(
        envelope.capture_mode,
        VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture
    ) {
        return Ok(false);
    }
    let Some(raw_receipt) = envelope.receipt.as_ref() else {
        return Ok(false);
    };
    let typed: cockpit_verification::VerificationReceipt =
        match serde_json::from_value(raw_receipt.clone()) {
            Ok(receipt) => receipt,
            Err(_) => return Ok(false),
        };
    if !complete_historical_execution(&typed) {
        return Err(ObserverError::State {
            path,
            message: "retained verification lacks a complete bound plan and successful durable execution records".into(),
        });
    }
    let Some(old_digest) = envelope.contract_digest.as_ref() else {
        return Ok(false);
    };
    let Some(predecessor) = contract_amendment::validated_amendment_predecessor(
        root,
        &current.work_item_id,
        old_digest,
        current_digest,
    )?
    else {
        return Ok(false);
    };
    if predecessor.contract().base_revision != current.base_revision
        || typed.plan_receipt.as_ref().is_none_or(|plan| {
            plan.base_revision.as_deref() != Some(predecessor.contract().base_revision.as_str())
                || plan.work_item_id.as_deref() != Some(current.work_item_id.as_str())
                || plan.repository_id.as_deref() != Some(current.repository_id.as_str())
                || plan.repository_snapshot_digest.as_deref()
                    != Some(envelope.repository_snapshot_digest.as_str())
        })
    {
        return Ok(false);
    }
    let state = verification_evidence_state_from_value_with_predecessor(
        root,
        predecessor.contract(),
        snapshot,
        false,
        None,
        evidence,
        VerificationEvidenceContext::Amendment(&predecessor),
    )?;
    if state != EvidenceState::Complete {
        return Err(ObserverError::State {
            path,
            message: format!(
                "retained verification failed complete historical validation: {state:?}"
            ),
        });
    }
    if !historical_attempt_binds_complete_receipt(
        root,
        &evidence_dir,
        &predecessor,
        &envelope,
        raw_receipt,
        &typed,
    )? {
        if purpose == HistoricalInputPurpose::FreshExecutionRequired
            && envelope.runtime_version == "1.0.1-rc.2"
            && envelope.runtime_digest.as_str() == LEGACY_DESCRIPTOR_PRODUCER
            && typed.nodes_reused == 0
            && historical_attempt_binds_input(
                root,
                &evidence_dir,
                &predecessor,
                &envelope,
                (raw_receipt, &typed),
                HistoricalInputPurpose::FreshExecutionRequired,
            )?
        {
            return Ok(true);
        }
        return Err(ObserverError::State {
            path,
            message: "historical command bindings require an intact matching native verification-attempt record".into(),
        });
    }
    Ok(purpose == HistoricalInputPurpose::CompleteProof)
}

fn complete_historical_execution(typed: &cockpit_verification::VerificationReceipt) -> bool {
    use cockpit_verification::{PlannedAction, PlannedSatisfaction};

    let Some(plan) = typed.plan_receipt.as_ref() else {
        return false;
    };
    let result_ids = typed
        .results
        .iter()
        .map(|result| result.node_id.as_str())
        .collect::<BTreeSet<_>>();
    if !typed.passed
        || typed.results.is_empty()
        || typed.process_spawn_failures != 0
        || typed
            .results
            .iter()
            .any(|result| !result.passed || result.timed_out)
        || result_ids.len() != typed.results.len()
        || typed.nodes_planned != typed.results.len()
        || typed.nodes_executed.checked_add(typed.nodes_reused) != Some(typed.nodes_planned)
    {
        return false;
    }
    let executed = plan
        .executed_nodes
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let reused = plan
        .reused_nodes
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if executed.len() != plan.executed_nodes.len()
        || reused.len() != plan.reused_nodes.len()
        || !executed.is_disjoint(&reused)
        || executed.union(&reused).copied().collect::<BTreeSet<_>>() != result_ids
        || executed.len() != typed.nodes_executed
        || reused.len() != typed.nodes_reused
        || typed.execution_records.len() != executed.len()
        || typed.processes_spawned != typed.execution_records.len()
        || typed.results.iter().any(|result| {
            if result.reused {
                !reused.contains(result.node_id.as_str())
                    || result.action != PlannedAction::Reuse
                    || result.satisfied_by != PlannedSatisfaction::ReusedReceipt
                    || result.protected
                    || result
                        .receipt_id
                        .as_deref()
                        .is_none_or(|id| id.parse::<Digest>().is_err())
            } else {
                !executed.contains(result.node_id.as_str())
                    || result.action != PlannedAction::Execute
                    || result.satisfied_by != PlannedSatisfaction::Execution
                    || result
                        .output_digest
                        .as_deref()
                        .is_none_or(|digest| digest.parse::<Digest>().is_err())
            }
        })
    {
        return false;
    }
    let mut record_ids = BTreeSet::new();
    typed.execution_records.iter().all(|record| {
        record_ids.insert(record.node_id.as_str())
            && executed.contains(record.node_id.as_str())
            && record.command_digest.parse::<Digest>().is_ok()
            && record.spawned
            && record.passed
            && record.exit_code == Some(0)
            && record.termination_signal.is_none()
            && !record.timed_out
    })
}

fn historical_attempt_binds_complete_receipt(
    root: &Path,
    evidence_dir: &cap_std::fs::Dir,
    predecessor: &contract_amendment::ValidatedAmendmentPredecessor,
    envelope: &VerificationEvidenceEnvelope,
    raw_receipt: &serde_json::Value,
    typed: &cockpit_verification::VerificationReceipt,
) -> Result<bool, ObserverError> {
    historical_attempt_binds_input(
        root,
        evidence_dir,
        predecessor,
        envelope,
        (raw_receipt, typed),
        HistoricalInputPurpose::CompleteProof,
    )
}

fn historical_attempt_binds_input(
    root: &Path,
    evidence_dir: &cap_std::fs::Dir,
    predecessor: &contract_amendment::ValidatedAmendmentPredecessor,
    envelope: &VerificationEvidenceEnvelope,
    receipt: (
        &serde_json::Value,
        &cockpit_verification::VerificationReceipt,
    ),
    purpose: HistoricalInputPurpose,
) -> Result<bool, ObserverError> {
    let (raw_receipt, typed) = receipt;
    let directory = root.join(".ai/evidence");
    let prefix = format!(
        "{}.verification-attempt.",
        predecessor.contract().work_item_id
    );
    let scope_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "scope": &predecessor.contract().scope,
    }))
    .map_err(|error| ObserverError::State {
        path: directory.clone(),
        message: error.to_string(),
    })?;
    for entry in fs::read_dir(&directory).map_err(|source| ObserverError::Read {
        path: directory.clone(),
        source,
    })? {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: directory.clone(),
            source,
        })?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(hex) = name
            .strip_prefix(&prefix)
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        let Ok(id) = format!("sha256:{hex}").parse::<Digest>() else {
            continue;
        };
        let path = directory.join(name);
        let bytes = read_cap_file_nofollow_bounded(evidence_dir, name, &path, 4 * 1024 * 1024)?;
        reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
            path: path.clone(),
            message,
        })?;
        let attempt: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
        let mut unsigned = attempt.clone();
        let Some(object) = unsigned.as_object_mut() else {
            continue;
        };
        object.remove("attemptId");
        if attempt["attemptId"] != serde_json::json!(id)
            || cockpit_protocol::digest_json(&unsigned).ok().as_ref() != Some(&id)
            || attempt["protocolVersion"] != 1
            || attempt["schemaVersion"] != 1
            || attempt["kind"] != "verification_attempt"
            || attempt["state"] != "execution_completed"
            || attempt["passed"] != true
            || attempt["repositoryId"] != envelope.repository_id
            || attempt["workItemId"] != envelope.work_item_id
            || attempt["runtimeVersion"] != envelope.runtime_version
            || attempt["runtimeDigest"] != serde_json::json!(envelope.runtime_digest)
            || attempt["contractDigest"] != serde_json::json!(predecessor.digest())
            || attempt["contractExecutionScopeDigest"] != serde_json::json!(scope_digest)
            || attempt["repositorySnapshotDigest"]
                != serde_json::json!(envelope.repository_snapshot_digest)
            || attempt["receipt"] != *raw_receipt
            || attempt["executionRecords"]
                != raw_receipt
                    .get("executionRecords")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([]))
            || attempt["processesSpawned"] != serde_json::json!(typed.processes_spawned)
            || attempt["createdAt"]
                .as_str()
                .is_none_or(|value| DateTime::parse_from_rfc3339(value).is_err())
        {
            continue;
        }
        let Some(commands) = attempt["commands"].as_array() else {
            continue;
        };
        let mut by_id = BTreeMap::new();
        let valid = commands.iter().all(|command| {
            let Some(node) = command["nodeId"].as_str() else {
                return false;
            };
            by_id.insert(node, command).is_none()
                && command["program"]
                    .as_str()
                    .is_some_and(|value| !value.trim().is_empty())
                && command["args"]
                    .as_array()
                    .is_some_and(|args| args.iter().all(|arg| arg.is_string()))
                && command["runtimeDigest"] == serde_json::json!(envelope.runtime_digest)
                && command["baseCommit"] == predecessor.contract().base_revision
                && command["stage"].as_str()
                    == typed.plan_receipt.as_ref().map(|plan| plan.stage.as_str())
                && command["runner"] == "local"
                && command["commandDigest"]
                    .as_str()
                    .is_some_and(|value| value.parse::<Digest>().is_ok())
                && command["timeoutSeconds"].as_u64().is_some_and(|value| {
                    value > 0 && value <= cockpit_verification::MAX_ALLOWED_EXECUTION_SECONDS
                })
        });
        let covered = valid
            && typed.plan_receipt.as_ref().is_some_and(|plan| {
                historical_commands_cover_declarations(
                    &predecessor.contract().verification,
                    plan.coverage_manifest.as_ref(),
                    &by_id,
                )
            })
            && by_id.len() == typed.results.len()
            && typed
                .results
                .iter()
                .all(|result| by_id.contains_key(result.node_id.as_str()));
        if covered
            && typed.execution_records.iter().all(|record| {
                by_id.get(record.node_id.as_str()).is_some_and(|command| {
                    command["commandDigest"] == record.command_digest
                        && command["timeoutSeconds"] == record.timeout_seconds
                })
            })
        {
            return Ok(purpose == HistoricalInputPurpose::CompleteProof);
        }
        if purpose == HistoricalInputPurpose::FreshExecutionRequired
            && covered
            && typed.execution_records.iter().all(|record| {
                by_id.get(record.node_id.as_str()).is_some_and(|command| {
                    command["commandDigest"] != record.command_digest
                        && command["timeoutSeconds"] == record.timeout_seconds
                })
            })
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn historical_commands_cover_declarations(
    declarations: &[cockpit_protocol::VerificationDeclaration],
    manifest: Option<&cockpit_verification::VerificationCoverageManifest>,
    commands: &BTreeMap<&str, &serde_json::Value>,
) -> bool {
    let mut covered = BTreeSet::new();
    let mut manifest_source_matched = false;
    for (index, declaration) in declarations.iter().enumerate() {
        let (node, text) = match declaration {
            cockpit_protocol::VerificationDeclaration::Legacy(text) => {
                (format!("project-command-{index}"), text)
            }
            cockpit_protocol::VerificationDeclaration::Check(check) => {
                (check.check.clone(), &check.check)
            }
        };
        let words = text.split_ascii_whitespace().collect::<Vec<_>>();
        let Some((program, args)) = words.split_first() else {
            return false;
        };
        if text.chars().any(|c| {
            matches!(
                c,
                '\'' | '"' | '\\' | '|' | '&' | ';' | '`' | '$' | '(' | ')' | '<' | '>'
            )
        }) {
            return false;
        }
        if *program == "cargo" && args.contains(&"--workspace") {
            let Some(manifest) = manifest else {
                return false;
            };
            if manifest.source_program != *program {
                return false;
            }
            manifest_source_matched |= manifest
                .source_args
                .iter()
                .map(String::as_str)
                .eq(args.iter().copied());
            for member in &manifest.workspace_members {
                let id = format!("{node}-package-{member}");
                let Some(command) = commands.get(id.as_str()) else {
                    return false;
                };
                let expanded = args
                    .iter()
                    .flat_map(|arg| {
                        if *arg == "--workspace" {
                            vec!["--package", member.as_str()]
                        } else {
                            vec![*arg]
                        }
                    })
                    .collect::<Vec<_>>();
                if command["program"] != *program
                    || command["args"] != serde_json::json!(expanded)
                    || !covered.insert(id)
                {
                    return false;
                }
            }
        } else {
            let Some(command) = commands.get(node.as_str()) else {
                return false;
            };
            if command["program"] != *program
                || command["args"] != serde_json::json!(args)
                || !covered.insert(node)
            {
                return false;
            }
        }
    }
    !covered.is_empty()
        && covered.len() == commands.len()
        && (manifest.is_none() || manifest_source_matched)
}

#[cfg(test)]
mod historical_workspace_command_tests {
    use super::*;

    #[test]
    fn one_manifest_covers_two_exact_workspace_commands_but_no_forged_argv() {
        let declarations = [
            cockpit_protocol::VerificationDeclaration::Legacy("cargo clippy --workspace".into()),
            cockpit_protocol::VerificationDeclaration::Legacy("cargo test --workspace".into()),
        ];
        let manifest = cockpit_verification::VerificationCoverageManifest {
            schema_version: 1,
            source_program: "cargo".into(),
            source_args: vec!["clippy".into(), "--workspace".into()],
            planning_program: "cargo".into(),
            planning_args: Vec::new(),
            planning_processes_spawned: 0,
            metadata_digest:
                "sha256:0000000000000000000000000000000000000000000000000000000000000000".into(),
            workspace_members: vec!["a".into(), "b".into()],
            node_ids: Vec::new(),
            command_digests: Vec::new(),
        };
        let mut owned = BTreeMap::from([
            (
                "project-command-0-package-a",
                serde_json::json!({"program":"cargo","args":["clippy","--package","a"]}),
            ),
            (
                "project-command-0-package-b",
                serde_json::json!({"program":"cargo","args":["clippy","--package","b"]}),
            ),
            (
                "project-command-1-package-a",
                serde_json::json!({"program":"cargo","args":["test","--package","a"]}),
            ),
            (
                "project-command-1-package-b",
                serde_json::json!({"program":"cargo","args":["test","--package","b"]}),
            ),
        ]);
        let covers =
            |owned: &BTreeMap<&str, serde_json::Value>,
             manifest: &cockpit_verification::VerificationCoverageManifest| {
                let commands = owned.iter().map(|(id, value)| (*id, value)).collect();
                historical_commands_cover_declarations(&declarations, Some(manifest), &commands)
            };
        assert!(covers(&owned, &manifest));
        owned.get_mut("project-command-1-package-a").unwrap()["args"] =
            serde_json::json!(["test", "--package", "a", "--nocapture"]);
        assert!(!covers(&owned, &manifest));
        owned.get_mut("project-command-1-package-a").unwrap()["args"] =
            serde_json::json!(["test", "--package", "a"]);
        let mut unrelated_manifest = manifest.clone();
        unrelated_manifest.source_args = vec!["build".into(), "--workspace".into()];
        assert!(!covers(&owned, &unrelated_manifest));
        owned.remove("project-command-1-package-b");
        assert!(!covers(&owned, &manifest));
    }
}

enum VerificationEvidenceContext<'a> {
    Current,
    Amendment(&'a contract_amendment::ValidatedAmendmentPredecessor),
    SourcePredecessor,
}

fn verification_evidence_state_from_value_with_predecessor(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    archived: bool,
    current_runtime: Option<&RuntimeContext>,
    evidence: serde_json::Value,
    context: VerificationEvidenceContext<'_>,
) -> Result<EvidenceState, ObserverError> {
    let envelope = match serde_json::from_value::<VerificationEvidenceEnvelope>(evidence.clone()) {
        Ok(value) => value,
        Err(_) => return Ok(EvidenceState::Contradictory),
    };
    if envelope.protocol_version != 1
        || envelope.evidence_schema_version != 2
        || envelope.work_item_id != contract.work_item_id
        || !envelope.passed
        || DateTime::parse_from_rfc3339(&envelope.created_at).is_err()
        || envelope.retention.as_ref().is_some_and(|policy| {
            DateTime::parse_from_rfc3339(&policy.created_at).is_err()
                || policy
                    .retention
                    .expires_at
                    .as_deref()
                    .is_some_and(|value| !valid_retention_expiry(value))
        })
        || envelope
            .runtime_digest
            .to_string()
            .parse::<Digest>()
            .is_err()
        || envelope
            .repository_snapshot_digest
            .to_string()
            .parse::<Digest>()
            .is_err()
        || envelope
            .receipt_digest
            .to_string()
            .parse::<Digest>()
            .is_err()
    {
        return Ok(EvidenceState::Contradictory);
    }

    let expected_repository_id = repository_id(root).to_string();
    if contract.repository_id != expected_repository_id
        || envelope.repository_id != expected_repository_id
    {
        return Ok(EvidenceState::Contradictory);
    }
    let expected_contract_digest = match context {
        VerificationEvidenceContext::Amendment(proof) => proof.digest().clone(),
        _ => contract_digest_for_evidence(root, contract)?,
    };
    let amendment_invalidates_previous = !archived
        && contract_amendment_invalidates_verification(root, contract, &expected_contract_digest);
    if envelope.contract_digest.as_ref() != Some(&expected_contract_digest) {
        return Ok(
            if amendment_invalidates_previous
                || retry_recovery_pending_is_valid(root, contract, current_runtime)
            {
                EvidenceState::Stale
            } else {
                EvidenceState::Contradictory
            },
        );
    }

    if let Some(embedded_retention) = envelope.retention.as_ref() {
        let retention_path = root
            .join(".ai/evidence")
            .join(format!("{}.retention.json", contract.work_item_id));
        if validate_retention_policy_binding(
            embedded_retention,
            &expected_repository_id,
            &contract.work_item_id,
            &retention_path,
        )
        .is_err()
            || validate_evidence_retention(&embedded_retention.retention).is_err()
        {
            return Ok(EvidenceState::Contradictory);
        }
        match read_evidence_retention_policy(root, &contract.work_item_id) {
            Ok(Some(standalone_retention)) if standalone_retention == *embedded_retention => {}
            _ => return Ok(EvidenceState::Contradictory),
        }
    }

    let runtime_digest_changed =
        current_runtime.is_some_and(|runtime| envelope.runtime_digest != runtime.runtime_digest);
    if let Some(runtime) = current_runtime
        && (envelope.runtime_version != runtime.runtime_version
            || (archived && runtime_digest_changed))
    {
        let retry_pending = !archived
            && root
                .join(".ai/work-items/active")
                .join(format!("{}.summary.json", contract.work_item_id))
                .is_file()
            && read_json(
                &root
                    .join(".ai/work-items/active")
                    .join(format!("{}.summary.json", contract.work_item_id)),
            )
            .ok()
            .and_then(|summary| summary.get("recoveryRetryPending").cloned())
            .is_some_and(|value| value == serde_json::json!(true));
        return Ok(if retry_pending {
            EvidenceState::Stale
        } else {
            EvidenceState::Contradictory
        });
    }
    let historical_snapshot = !matches!(context, VerificationEvidenceContext::Current);
    let current_snapshot_digest = if historical_snapshot {
        envelope.repository_snapshot_digest.clone()
    } else {
        snapshot_digest(snapshot)?
    };
    if !archived && envelope.repository_snapshot_digest != current_snapshot_digest {
        return Ok(EvidenceState::Stale);
    }

    if envelope.runtime_version.trim().is_empty() {
        return Ok(EvidenceState::Contradictory);
    }
    match envelope.capture_mode {
        VerificationCaptureMode::DigestOnly => {
            if envelope.receipt.is_some() {
                return Ok(EvidenceState::Contradictory);
            }
        }
        VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture => {
            let Some(receipt) = envelope.receipt.as_ref() else {
                return Ok(EvidenceState::Contradictory);
            };
            let typed: cockpit_verification::VerificationReceipt =
                match serde_json::from_value(receipt.clone()) {
                    Ok(value) => value,
                    Err(_) => return Ok(EvidenceState::Contradictory),
                };
            let plan_valid = if historical_snapshot {
                validate_plan_receipt_binding_for_snapshot_digest(
                    root,
                    contract,
                    &current_snapshot_digest,
                    &envelope,
                    typed.plan_receipt.as_ref(),
                    archived,
                )?
            } else {
                validate_plan_receipt_binding(
                    root,
                    contract,
                    snapshot,
                    &envelope,
                    typed.plan_receipt.as_ref(),
                    archived,
                )?
            };
            if !plan_valid {
                return Ok(EvidenceState::Contradictory);
            }
            if !typed.passed
                || typed.work_item_id.as_deref() != Some(contract.work_item_id.as_str())
                || typed.repository_id.as_deref() != Some(expected_repository_id.as_str())
                || typed.runtime_version.as_deref() != Some(envelope.runtime_version.as_str())
                || typed.runtime_digest.as_deref()
                    != Some(envelope.runtime_digest.to_string().as_str())
                || !validate_execution_boundary_receipt(&typed)
            {
                return Ok(EvidenceState::Contradictory);
            }
            let Ok(computed) = cockpit_protocol::digest_json(receipt) else {
                return Ok(EvidenceState::Contradictory);
            };
            if computed != envelope.receipt_digest {
                return Ok(EvidenceState::Contradictory);
            }
        }
        VerificationCaptureMode::LegacyUntyped => {
            if current_runtime.is_some() {
                return Ok(EvidenceState::Contradictory);
            }
        }
    }

    if archived {
        let archive = root.join(".ai/work-items/archive");
        let outcome_path = archive.join(format!("{}.outcome.json", contract.work_item_id));
        let manifest_path = archive.join(format!("{}.archive.json", contract.work_item_id));
        let outcome = match read_json(&outcome_path) {
            Ok(value) => value,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
        let manifest = match read_json(&manifest_path) {
            Ok(value) => value,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
        let Ok(evidence_digest) = cockpit_protocol::digest_json(&evidence) else {
            return Ok(EvidenceState::Contradictory);
        };
        let outcome_bytes = match read_governance_bytes(&outcome_path) {
            Ok(bytes) => bytes,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
        let outcome_file_digest = Digest::sha256_bytes(&outcome_bytes);
        if outcome["evidenceDigest"] != serde_json::json!(evidence_digest.to_string())
            || manifest["files"]["outcomeDigest"]
                != serde_json::json!(outcome_file_digest.to_string())
        {
            return Ok(EvidenceState::Contradictory);
        }
    }
    if runtime_digest_changed {
        return Ok(EvidenceState::Stale);
    }
    Ok(EvidenceState::Complete)
}

fn contract_amendment_invalidates_verification(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    current_contract_digest: &Digest,
) -> bool {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    let Ok(summary) = read_json(&summary_path) else {
        return false;
    };
    summary
        .get("verificationInvalidatedByContractAmendment")
        .and_then(|value| value.get("contractHash"))
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
        .is_some_and(|digest| digest == *current_contract_digest)
}

pub(crate) fn retry_recovery_pending_is_valid(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    current_runtime: Option<&RuntimeContext>,
) -> bool {
    let Some(runtime) = current_runtime else {
        return false;
    };
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    if read_json(&summary_path)
        .ok()
        .and_then(|summary| summary.get("recoveryRetryPending").cloned())
        != Some(serde_json::json!(true))
    {
        return false;
    }
    load_recovery_decision(root, &contract.work_item_id, Some(runtime))
        .ok()
        .flatten()
        .is_some_and(|decision| decision.decision == "retry")
}

fn archived_evidence_is_historical(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<bool, ObserverError> {
    let Some(current_runtime) = current_runtime else {
        return Ok(false);
    };
    if verification_evidence_state(root, contract, snapshot, true, None)? != EvidenceState::Complete
    {
        return Ok(false);
    }
    Ok(
        verification_evidence_state(root, contract, snapshot, true, Some(current_runtime))?
            != EvidenceState::Complete,
    )
}

fn validate_historical_archive_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let evidence_bytes =
        read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
            path: evidence_path.clone(),
            source,
        })?;
    let evidence: VerificationEvidenceEnvelope =
        serde_json::from_slice(&evidence_bytes).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!(
                "historical archive requires a typed schema-v2 verification receipt: {error}"
            ),
        })?;
    if evidence.evidence_schema_version != 2
        || matches!(
            evidence.capture_mode,
            VerificationCaptureMode::LegacyUntyped
        )
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "historical archive accepts only typed schema-v2 verification evidence".into(),
        });
    }
    let state = verification_evidence_state(root, contract, snapshot, false, None)?;
    if state != EvidenceState::Complete {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{}.verification.json", contract.work_item_id)),
            message: format!(
                "historical archive requires complete repository-bound verification evidence; observed {state:?}"
            ),
        });
    }
    if evidence.runtime_version == current_runtime.runtime_version
        && evidence.runtime_digest == current_runtime.runtime_digest
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{}.verification.json", contract.work_item_id)),
            message:
                "historical archive route requires a different Runtime identity; use normal archive"
                    .into(),
        });
    }
    let contract_digest = contract_digest_for_evidence(root, contract)?;
    if evidence.contract_digest.as_ref() != Some(&contract_digest) {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{}.verification.json", contract.work_item_id)),
            message: "historical verification evidence Contract digest is not bound to the active Contract".into(),
        });
    }
    let capture_mode =
        serde_json::to_value(&evidence.capture_mode).map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?;
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "path": format!(".ai/evidence/{}.verification.json", contract.work_item_id),
        "fileDigest": Digest::sha256_bytes(&evidence_bytes),
        "evidenceSchemaVersion": evidence.evidence_schema_version,
        "protocolVersion": evidence.protocol_version,
        "workItemId": evidence.work_item_id,
        "repositoryId": evidence.repository_id,
        "contractDigest": contract_digest,
        "repositorySnapshotDigest": evidence.repository_snapshot_digest,
        "runtimeVersion": evidence.runtime_version,
        "runtimeDigest": evidence.runtime_digest,
        "captureMode": capture_mode,
        "receiptDigest": evidence.receipt_digest,
        "compatibility": "historical_low"
    }))
}

fn validate_plan_receipt_binding(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    envelope: &VerificationEvidenceEnvelope,
    plan: Option<&cockpit_verification::VerificationPlanReceipt>,
    archived: bool,
) -> Result<bool, ObserverError> {
    validate_plan_receipt_binding_for_snapshot_digest(
        root,
        contract,
        &snapshot_digest(snapshot)?,
        envelope,
        plan,
        archived,
    )
}

fn validate_plan_receipt_binding_for_snapshot_digest(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    expected_snapshot: &Digest,
    envelope: &VerificationEvidenceEnvelope,
    plan: Option<&cockpit_verification::VerificationPlanReceipt>,
    archived: bool,
) -> Result<bool, ObserverError> {
    let Some(plan) = plan else {
        let has_policy_requirement = effective_policy_for_contract(root, contract)?
            .as_ref()
            .and_then(|policy| {
                policy
                    .rules
                    .iter()
                    .find(|rule| rule.operation == verification_operation_for_contract(contract))
            })
            .and_then(|rule| rule.verification_requirement.as_ref())
            .is_some();
        return Ok(!has_policy_requirement);
    };
    if plan.validate_monotonic().is_err() {
        return Ok(false);
    }
    let expected_repository_id = repository_id(root).to_string();
    let expected = effective_policy_requirement_for_contract(root, contract, plan.stage.as_str())?;
    let Some(requirement) = expected else {
        if plan.required_tier.is_some()
            || plan.required_assurance.is_some()
            || !plan.policy_refs.is_empty()
        {
            return Ok(false);
        }
        if plan.work_item_id.is_none()
            && plan.repository_id.is_none()
            && plan.repository_snapshot_digest.is_none()
        {
            return Ok(true);
        }
        let snapshot_matches_current = archived
            || plan.repository_snapshot_digest.as_deref()
                == Some(expected_snapshot.to_string().as_str());
        return Ok(
            plan.work_item_id.as_deref() == Some(contract.work_item_id.as_str())
                && plan.repository_id.as_deref() == Some(expected_repository_id.as_str())
                && snapshot_matches_current
                && plan.repository_snapshot_digest.as_deref()
                    == Some(envelope.repository_snapshot_digest.to_string().as_str()),
        );
    };
    if plan.work_item_id.as_deref() != Some(contract.work_item_id.as_str())
        || plan.repository_id.as_deref() != Some(expected_repository_id.as_str())
        || plan.repository_snapshot_digest.as_deref()
            != Some(envelope.repository_snapshot_digest.to_string().as_str())
    {
        return Ok(false);
    }
    if !archived
        && plan
            .repository_snapshot_digest
            .as_deref()
            .is_none_or(|digest| digest != expected_snapshot.to_string())
    {
        return Ok(false);
    }
    if plan.required_tier != Some(requirement.required_tier)
        || plan.required_assurance != Some(requirement.required_assurance)
        || plan.policy_refs != requirement.policy_refs
        || plan.dependency_confidence.is_none()
        || plan.base_revision.as_deref() != Some(contract.base_revision.as_str())
        || !requirement.is_satisfied_by(plan.final_tier, plan.assurance)
    {
        return Ok(false);
    }
    Ok(true)
}

fn validate_execution_boundary_receipt(
    receipt: &cockpit_verification::VerificationReceipt,
) -> bool {
    let Some(plan) = receipt.plan_receipt.as_ref() else {
        return true;
    };
    let Some(manifest) = plan.coverage_manifest.as_ref() else {
        return true;
    };
    if manifest.validate().is_err() {
        return false;
    }
    let result_ids = receipt
        .results
        .iter()
        .map(|result| result.node_id.clone())
        .collect::<BTreeSet<_>>();
    if result_ids.len() != receipt.results.len()
        || !manifest
            .node_ids
            .iter()
            .all(|node_id| result_ids.contains(node_id))
    {
        return false;
    }
    let mut record_ids = BTreeSet::new();
    let expected_digests = manifest
        .node_ids
        .iter()
        .zip(&manifest.command_digests)
        .map(|(node, digest)| (node.as_str(), digest.as_str()))
        .collect::<BTreeMap<_, _>>();
    for record in &receipt.execution_records {
        if !record_ids.insert(record.node_id.clone())
            || record.command_digest.parse::<Digest>().is_err()
            || expected_digests
                .get(record.node_id.as_str())
                .is_some_and(|expected| *expected != record.command_digest)
            || !record.spawned
            || !record.passed
            || record.timed_out
        {
            return false;
        }
    }
    let expected_record_ids = receipt
        .results
        .iter()
        .filter(|result| !result.reused)
        .map(|result| result.node_id.clone())
        .collect::<BTreeSet<_>>();
    let planned_ids = plan
        .executed_nodes
        .iter()
        .chain(&plan.reused_nodes)
        .cloned()
        .collect::<BTreeSet<_>>();
    record_ids == expected_record_ids
        && receipt.results.iter().all(|result| result.passed)
        && planned_ids == result_ids
        && receipt.nodes_planned == result_ids.len()
}

fn effective_policy_requirement_for_contract(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    stage: &str,
) -> Result<Option<cockpit_protocol::VerificationRequirement>, ObserverError> {
    let Some(policy) = effective_policy_for_contract(root, contract)? else {
        return Ok(None);
    };
    let operation = verification_operation_for_contract(contract);
    let Some(rule) = policy.rules.iter().find(|rule| rule.operation == operation) else {
        return Ok(None);
    };
    if rule.verification_requirement.is_none() {
        return Ok(None);
    }
    let plan =
        cockpit_verification::plan_policy_requirement(&cockpit_verification::PolicyPlannerInput {
            operation: operation.into(),
            stage: stage.into(),
            protected_gate: None,
            policies: vec![policy],
        })
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/policy.json"),
            message: error.to_string(),
        })?;
    Ok(Some(plan.requirement))
}

pub fn evidence_state_for_contract(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
) -> Result<EvidenceState, ObserverError> {
    evidence_state_for_contract_internal(root, contract, snapshot, None)
}

pub fn evidence_state_for_contract_with_runtime(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<EvidenceState, ObserverError> {
    evidence_state_for_contract_internal(root, contract, snapshot, Some(runtime))
}

pub(crate) fn custom_required_evidence_classes(
    contract: &cockpit_protocol::Contract,
) -> Vec<String> {
    contract.custom_required_evidence_classes()
}

pub(crate) fn require_verification_custom_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
) -> Result<(), ObserverError> {
    let state = evidence_class_projection_state_at(
        root,
        contract,
        summary,
        false,
        cockpit_protocol::EvidenceClassStage::Verification,
    )?;
    let code = match state {
        EvidenceState::Complete => return Ok(()),
        EvidenceState::Missing => "missing",
        EvidenceState::Stale => "stale",
        EvidenceState::Contradictory => "contradictory",
        EvidenceState::Unknown => "unknown",
    };
    Err(ObserverError::State {
        path: root
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", contract.work_item_id)),
        message: format!("verification preconditions are blocked: evidence_classes_{code}"),
    })
}

pub(crate) fn evidence_class_projection_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    evidence_class_projection_state_at(
        root,
        contract,
        summary,
        archived,
        cockpit_protocol::EvidenceClassStage::Finish,
    )
}

fn evidence_class_projection_state_at(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
    archived: bool,
    boundary: cockpit_protocol::EvidenceClassStage,
) -> Result<EvidenceState, ObserverError> {
    let required = contract
        .custom_evidence_classes_required_at(boundary)
        .map_err(|message| ObserverError::State {
            path: root.into(),
            message,
        })?;
    let declared = custom_required_evidence_classes(contract);
    if declared.is_empty() {
        return Ok(EvidenceState::Complete);
    }
    let Some(projection) = summary.get("evidenceClasses") else {
        return Ok(if required.is_empty() {
            EvidenceState::Complete
        } else {
            EvidenceState::Missing
        });
    };
    let Some(projection) = projection.as_object() else {
        return Ok(EvidenceState::Contradictory);
    };
    if projection["schemaVersion"] != serde_json::json!(1) {
        return Ok(EvidenceState::Contradictory);
    }
    let contract_path = root
        .join(".ai/work-items")
        .join(if archived { "archive" } else { "active" })
        .join(format!("{}.contract.json", contract.work_item_id));
    let current_contract_digest = crate::lifecycle::contract_digest(&contract_path)?;
    if projection["contractDigest"] != serde_json::json!(current_contract_digest.to_string()) {
        return Ok(EvidenceState::Stale);
    }
    let Some(items) = projection["items"].as_array() else {
        return Ok(EvidenceState::Missing);
    };
    let required_set = declared.iter().map(String::as_str).collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    for item in items {
        let Some(item_object) = item.as_object() else {
            return Ok(EvidenceState::Contradictory);
        };
        let Some(class) = item_object.get("class").and_then(|value| value.as_str()) else {
            return Ok(EvidenceState::Contradictory);
        };
        if !required_set.contains(class) || !seen.insert(class.to_owned()) {
            return Ok(EvidenceState::Contradictory);
        }
        let Some(evidence) = item_object
            .get("evidence")
            .and_then(|value| value.as_array())
        else {
            return Ok(EvidenceState::Missing);
        };
        if evidence.is_empty() {
            return Ok(EvidenceState::Missing);
        }
        for evidence_item in evidence {
            let Some(evidence_object) = evidence_item.as_object() else {
                return Ok(EvidenceState::Contradictory);
            };
            if ["type", "path", "locator", "verification", "digest"]
                .into_iter()
                .any(|key| {
                    evidence_object
                        .get(key)
                        .and_then(|value| value.as_str())
                        .is_none_or(|value| value.trim().is_empty())
                })
            {
                return Ok(EvidenceState::Contradictory);
            }
            if evidence_object["verification"] != serde_json::json!("passed") {
                return Ok(EvidenceState::Missing);
            }
            let relative = Path::new(evidence_object["path"].as_str().unwrap_or_default());
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|component| matches!(component, std::path::Component::ParentDir))
            {
                return Ok(EvidenceState::Contradictory);
            }
            let mut components = Vec::new();
            for component in relative.components() {
                match component {
                    std::path::Component::Normal(component) => components.push(component),
                    std::path::Component::CurDir => {}
                    _ => return Ok(EvidenceState::Contradictory),
                }
            }
            if components.is_empty() {
                return Ok(EvidenceState::Contradictory);
            }
            let mut evidence_path = root.to_path_buf();
            for (index, component) in components.iter().enumerate() {
                evidence_path.push(component);
                let metadata = match fs::symlink_metadata(&evidence_path) {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        return Ok(EvidenceState::Missing);
                    }
                    Err(_) => return Ok(EvidenceState::Unknown),
                };
                if metadata.file_type().is_symlink() {
                    return Ok(EvidenceState::Contradictory);
                }
                let is_leaf = index + 1 == components.len();
                if (is_leaf && !metadata.file_type().is_file())
                    || (!is_leaf && !metadata.file_type().is_dir())
                {
                    return Ok(EvidenceState::Contradictory);
                }
            }
            let bytes =
                read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
                    path: evidence_path.clone(),
                    source,
                })?;
            let actual_digest = Digest::sha256_bytes(&bytes).to_string();
            if evidence_object["digest"] != serde_json::json!(actual_digest) {
                return Ok(EvidenceState::Stale);
            }
        }
    }
    if seen.iter().filter(|class| required.contains(class)).count() != required.len() {
        return Ok(EvidenceState::Missing);
    }
    Ok(EvidenceState::Complete)
}

fn evidence_state_for_contract_internal(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<EvidenceState, ObserverError> {
    evidence_state_for_contract_internal_with_archive(
        root,
        contract,
        snapshot,
        current_runtime,
        false,
    )
}

fn evidence_state_for_contract_internal_with_archive(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    lifecycle_lock_guard::read_committed_for_contract(root, contract, |root| {
        contract_evidence_in_view(root, contract, snapshot, current_runtime, archived)
    })
}

fn contract_evidence_in_view(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    archived: bool,
) -> Result<EvidenceState, ObserverError> {
    if contract.required_evidence_classes.is_empty() {
        let evidence_path = root
            .join(".ai/evidence")
            .join(format!("{}.verification.json", contract.work_item_id));
        if fs::symlink_metadata(&evidence_path).is_ok() {
            let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
                path: root.into(),
                source,
            })?;
            return verification_evidence_state_in_view(
                &root,
                contract,
                snapshot,
                archived,
                current_runtime,
            );
        }
        return Ok(EvidenceState::Complete);
    }
    if contract.work_item_id.trim().is_empty() {
        return Ok(EvidenceState::Missing);
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let summary_path = root
        .join(".ai/work-items")
        .join(if archived { "archive" } else { "active" })
        .join(format!("{}.summary.json", contract.work_item_id));
    let summary = read_json(&summary_path)?;
    let requires_verification = contract.required_evidence_classes.iter().any(|class| {
        matches!(
            class.to_ascii_lowercase().as_str(),
            "verification" | "verification_receipt" | "verification-receipt"
        )
    });
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    if requires_verification || fs::symlink_metadata(&evidence_path).is_ok() {
        let state = verification_evidence_state_in_view(
            &root,
            contract,
            snapshot,
            archived,
            current_runtime,
        )?;
        if state != EvidenceState::Complete {
            return Ok(state);
        }
    }
    let mut custom_state = evidence_class_projection_state(&root, contract, &summary, archived)?;
    if archived
        && custom_state == EvidenceState::Stale
        && lifecycle::archived_verification_recovery_state(
            &root,
            contract,
            &summary,
            snapshot,
            current_runtime,
        )? == EvidenceState::Complete
    {
        custom_state = EvidenceState::Complete;
    }
    if custom_state != EvidenceState::Complete {
        return Ok(custom_state);
    }
    for class in &contract.required_evidence_classes {
        let normalized = class.to_ascii_lowercase();
        if matches!(
            normalized.as_str(),
            "verification" | "verification_receipt" | "verification-receipt"
        ) {
            continue;
        }
        if (normalized.starts_with("delegated:")
            || matches!(
                normalized.as_str(),
                "delegated_evidence" | "external_evidence"
            ))
            && !delegated_evidence_satisfies(&root, &contract.work_item_id, &normalized)?
        {
            return Ok(EvidenceState::Missing);
        }
    }
    Ok(EvidenceState::Complete)
}

pub fn archive_work_item(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_work_item_internal(root, work_item_id, None, None, None)
}

pub fn archive_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_work_item_internal(root, work_item_id, Some(runtime), None, None)
}

pub fn archive_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_work_item_internal(root, work_item_id, Some(runtime), None, caller)
}

pub fn archive_historical_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_work_item_internal(root, work_item_id, None, Some(runtime), None)
}

pub fn retire_active_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    request: &ActiveWorkItemRetirementRequest,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if request.schema_version != 1 || request.decision_id != "work-item-retirement" {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "retirement request schema or decision id is invalid".into(),
        });
    }
    if !matches!(request.disposition.as_str(), "integrated" | "replaced") {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "retirement disposition must be integrated or replaced".into(),
        });
    }
    if request.actor.trim().is_empty()
        || request.authority_source.trim().is_empty()
        || request.reason.trim().is_empty()
        || runtime.runtime_version.trim().is_empty()
    {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "retirement request requires actor, authority, reason, and Runtime identity"
                .into(),
        });
    }
    if request.disposition == "integrated" && request.successor_work_item_id.is_some() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "integrated retirement cannot include a successor Work Item".into(),
        });
    }
    if request.disposition == "replaced" && request.successor_work_item_id.is_none() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "replaced retirement requires an explicitly linked successor Work Item".into(),
        });
    }

    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let decisions = root.join(".ai/decisions");
    let active_contract_path = active.join(format!("{work_item_id}.contract.json"));
    let active_summary_path = active.join(format!("{work_item_id}.summary.json"));
    if !is_regular_non_symlink(&active_contract_path)?
        || !is_regular_non_symlink(&active_summary_path)?
    {
        return Err(ObserverError::State {
            path: active_contract_path,
            message: "retirement requires regular active Contract and Summary files".into(),
        });
    }
    let contract = read_contract(&active_contract_path)?;
    let summary = read_json(&active_summary_path)?;
    let expected_repository_id = repository_id(&root).to_string();
    if contract.work_item_id != work_item_id
        || contract.repository_id != expected_repository_id
        || summary["workItemId"] != serde_json::json!(work_item_id)
        || summary["repositoryId"] != serde_json::json!(expected_repository_id)
    {
        return Err(ObserverError::State {
            path: active_contract_path,
            message: "retirement active Contract/Summary identity mismatch".into(),
        });
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let current_snapshot_digest = snapshot_digest(&snapshot)?;
    let current_contract_digest = contract_digest(&active_contract_path)?;
    let current_summary_digest =
        cockpit_protocol::digest_json(&summary).map_err(|error| ObserverError::State {
            path: active_summary_path.clone(),
            message: error.to_string(),
        })?;
    if request
        .repository_id
        .as_ref()
        .is_some_and(|value| value != &expected_repository_id)
        || request
            .contract_digest
            .as_ref()
            .is_some_and(|value| value != &current_contract_digest)
        || request
            .summary_digest
            .as_ref()
            .is_some_and(|value| value != &current_summary_digest)
        || request
            .repository_snapshot_digest
            .as_ref()
            .is_some_and(|value| value != &current_snapshot_digest)
    {
        return Err(ObserverError::State {
            path: active_contract_path,
            message: "retirement request contains a stale or foreign repository identity, Contract, Summary, or snapshot binding".into(),
        });
    }

    if let Some(successor_id) = request.successor_work_item_id.as_deref() {
        validate_work_item_id(successor_id).map_err(|_| ObserverError::State {
            path: root.join(".ai/work-items"),
            message: "successor Work Item identity is invalid".into(),
        })?;
        if successor_id == work_item_id {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: "successor Work Item equals retired Work Item".into(),
            });
        }
        let successor_candidates = [
            root.join(".ai/work-items/active")
                .join(format!("{successor_id}.contract.json")),
            root.join(".ai/work-items/archive")
                .join(format!("{successor_id}.contract.json")),
        ];
        let mut successor_paths = Vec::new();
        for path in successor_candidates {
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                    return Err(ObserverError::State {
                        path,
                        message:
                            "replacement successor Contract must be a regular non-symlink file"
                                .into(),
                    });
                }
                Ok(_) => successor_paths.push(path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => return Err(ObserverError::Read { path, source }),
            }
        }
        if successor_paths.is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: "replacement successor Work Item does not exist".into(),
            });
        }
        if successor_paths.len() > 1 {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message:
                    "replacement successor Work Item has duplicate active and archived Contracts"
                        .into(),
            });
        }
        let successor_path = successor_paths.pop().expect("checked non-empty");
        let successor = read_contract(&successor_path)?;
        if successor.repository_id != expected_repository_id
            || successor.predecessor_work_item_id.as_deref() != Some(work_item_id)
        {
            return Err(ObserverError::State {
                path: successor_path,
                message: "replacement successor is not explicitly linked to the retired Work Item"
                    .into(),
            });
        }
    }

    let receipt_path = decisions.join(format!("{work_item_id}.retirement.json"));
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if fs::symlink_metadata(&receipt_path).is_ok() || fs::symlink_metadata(&manifest_path).is_ok() {
        return Err(ObserverError::State {
            path: receipt_path,
            message: "Work Item retirement already has a terminal record".into(),
        });
    }

    let mut planned = Vec::<(String, PathBuf, PathBuf, Vec<u8>)>::new();
    for (key, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
        ("approach", "approach.json"),
        ("intelligence", "intelligence.json"),
        ("events", "events.jsonl"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        let source = active.join(format!("{work_item_id}.{suffix}"));
        if optional_regular_artifact(&source, "active retirement artifact")? {
            let bytes =
                read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
                    path: source.clone(),
                    source: source_error,
                })?;
            planned.push((
                key.into(),
                source,
                archive.join(format!("{work_item_id}.{suffix}")),
                bytes,
            ));
        }
    }
    for variant in active_artifact_variants(&active)? {
        let Some((variant_work_item_id, _)) = active_artifact_variant_name(&variant.name) else {
            continue;
        };
        if variant_work_item_id != work_item_id {
            continue;
        }
        let source = active.join(&variant.name);
        if !is_regular_non_symlink(&source)? {
            return Err(ObserverError::State {
                path: source,
                message: "retirement artifact variant must be a regular non-symlink file".into(),
            });
        }
        planned.push((
            format!("historicalArtifact{}", planned.len()),
            source.clone(),
            archive.join(&variant.name),
            read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
                path: source,
                source: source_error,
            })?,
        ));
    }
    if !planned.iter().any(|(key, _, _, _)| key == "outcome") {
        let outcome = serde_json::json!({
            "protocolVersion": 1,
            "workItemId": work_item_id,
            "repositoryId": expected_repository_id,
            "state": "retired",
            "verification": {
                "status": "not_verified",
                "required": true,
                "claim": "retirement never asserts verification"
            },
            "historicalStatus": request.disposition,
            "summary": "This Work Item was explicitly retired; its original active records were preserved and were not revalidated as a current result."
        });
        planned.push((
            "outcome".into(),
            PathBuf::new(),
            archive.join(format!("{work_item_id}.outcome.json")),
            serde_json::to_vec_pretty(&outcome).map_err(|error| ObserverError::State {
                path: archive.join(format!("{work_item_id}.outcome.json")),
                message: error.to_string(),
            })?,
        ));
    }
    for (_, _, target, _) in &planned {
        if fs::symlink_metadata(target).is_ok() {
            return Err(ObserverError::State {
                path: target.clone(),
                message: "retirement archive target already exists".into(),
            });
        }
    }

    let mut artifacts = BTreeMap::new();
    for (key, _, target, bytes) in &planned {
        artifacts.insert(
            key.clone(),
            ActiveWorkItemRetirementArtifact {
                path: repository_relative_path(&root, target),
                digest: Digest::sha256_bytes(bytes),
            },
        );
    }
    let mut files = serde_json::Map::new();
    for (key, artifact) in &artifacts {
        files.insert(format!("{key}Path"), serde_json::json!(artifact.path));
        files.insert(format!("{key}Digest"), serde_json::json!(artifact.digest));
    }
    fs::create_dir_all(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })?;
    fs::create_dir_all(&decisions).map_err(|source| ObserverError::Read {
        path: decisions.clone(),
        source,
    })?;

    let manifest = serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "state": if request.disposition == "integrated" { "retired" } else { "replaced" },
        "historicalEvidence": true,
        "closeRequired": false,
        "retirementDisposition": request.disposition,
        "retirementReceiptPath": repository_relative_path(&root, &receipt_path),
        "successorWorkItemId": request.successor_work_item_id,
        "files": files,
        "createdAt": now(),
    });
    let manifest_digest =
        cockpit_protocol::digest_json(&manifest).map_err(|error| ObserverError::State {
            path: manifest_path.clone(),
            message: error.to_string(),
        })?;
    let receipt = ActiveWorkItemRetirementReceipt {
        schema_version: 1,
        decision_id: request.decision_id.clone(),
        disposition: request.disposition.clone(),
        work_item_id: work_item_id.into(),
        repository_id: expected_repository_id,
        contract_digest: current_contract_digest,
        summary_digest: current_summary_digest,
        repository_snapshot_digest: current_snapshot_digest,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        actor: request.actor.clone(),
        authority_source: request.authority_source.clone(),
        reason: request.reason.clone(),
        successor_work_item_id: request.successor_work_item_id.clone(),
        artifacts,
        archive_manifest_digest: manifest_digest,
        verification_claim: "not_verified".into(),
        original_bytes_preserved: true,
        recorded_at: now(),
    };
    let receipt_value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: receipt_path.clone(),
        message: error.to_string(),
    })?;

    let mut moved = Vec::new();
    let mut generated = Vec::new();
    let rollback = |moved: &mut Vec<(PathBuf, PathBuf)>, generated: &mut Vec<PathBuf>| {
        let mut failures = Vec::new();
        for path in generated.drain(..).rev() {
            if let Err(error) = fs::remove_file(&path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                failures.push(format!("remove {}: {error}", path.display()));
            }
        }
        for (source, target) in moved.drain(..).rev() {
            if let Err(error) = fs::rename(&target, &source) {
                failures.push(format!(
                    "restore {} from {}: {error}",
                    source.display(),
                    target.display()
                ));
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: format!(
                    "retirement rollback did not restore all original bytes: {}",
                    failures.join("; ")
                ),
            })
        }
    };
    for (_, source, target, bytes) in &planned {
        let result = if source.as_os_str().is_empty() {
            atomic_write(target, bytes).map(|_| generated.push(target.clone()))
        } else {
            fs::rename(source, target)
                .map(|_| moved.push((source.clone(), target.clone())))
                .map_err(|source_error| ObserverError::Read {
                    path: target.clone(),
                    source: source_error,
                })
        };
        if let Err(error) = result {
            return match rollback(&mut moved, &mut generated) {
                Ok(()) => Err(error),
                Err(rollback_error) => Err(ObserverError::State {
                    path: root.join(".ai/work-items"),
                    message: format!("{error}; {rollback_error}"),
                }),
            };
        }
    }
    if let Err(error) = atomic_json(&manifest_path, &manifest) {
        let cleanup_error = match fs::remove_file(&manifest_path) {
            Ok(()) => None,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => Some(format!("remove manifest: {error}")),
        };
        return match rollback(&mut moved, &mut generated) {
            Ok(()) if cleanup_error.is_none() => Err(error),
            Ok(()) => Err(ObserverError::State {
                path: manifest_path,
                message: format!("{error}; {}", cleanup_error.expect("checked some")),
            }),
            Err(rollback_error) => Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: format!("{error}; {rollback_error}"),
            }),
        };
    }
    if let Err(error) = atomic_json(&receipt_path, &receipt_value) {
        let mut cleanup_failures = Vec::new();
        for path in [&manifest_path, &receipt_path] {
            if let Err(remove_error) = fs::remove_file(path)
                && remove_error.kind() != std::io::ErrorKind::NotFound
            {
                cleanup_failures.push(format!("remove {}: {remove_error}", path.display()));
            }
        }
        return match rollback(&mut moved, &mut generated) {
            Ok(()) if cleanup_failures.is_empty() => Err(error),
            Ok(()) => Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: format!("{error}; {}", cleanup_failures.join("; ")),
            }),
            Err(rollback_error) => Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: format!("{error}; {rollback_error}"),
            }),
        };
    }
    let _ = fs::remove_file(root.join(".ai/knowledge/index.json"));
    Ok(receipt_value)
}

pub fn reconcile_active_artifacts(
    root: &Path,
    work_item_id: &str,
) -> Result<ActiveArtifactReconciliationReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&manifest_path)?;
    verify_archive_manifest(&root, work_item_id, &manifest)?;
    let archived_contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let archived_contract = read_contract(&archived_contract_path)?;
    let expected_repository_id = repository_id(&root).to_string();
    if archived_contract.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: archived_contract_path,
            message: "archived Work Item repository identity does not match the current repository"
                .into(),
        });
    }
    let active_contract_path = active.join(format!("{work_item_id}.contract.json"));
    match fs::symlink_metadata(&active_contract_path) {
        Ok(_) => {
            return Err(ObserverError::State {
                path: active_contract_path,
                message:
                    "active Work Item must be archived before reconciling historical artifacts"
                        .into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: active_contract_path,
                source,
            });
        }
    }

    let variants = active_artifact_variants(&active)?
        .into_iter()
        .filter(|variant| {
            active_artifact_variant_name(&variant.name).is_some_and(|(id, _)| id == work_item_id)
        })
        .collect::<Vec<_>>();
    let receipt_path = archive.join(format!("{work_item_id}.artifact-reconciliation.json"));
    if variants.is_empty() {
        if optional_regular_artifact(&receipt_path, "artifact reconciliation receipt")? {
            let value = read_json(&receipt_path)?;
            return serde_json::from_value(value).map_err(|error| ObserverError::State {
                path: receipt_path,
                message: format!("invalid artifact reconciliation receipt: {error}"),
            });
        }
        return Ok(ActiveArtifactReconciliationReceipt {
            schema_version: 1,
            repository_id: expected_repository_id,
            work_item_id: work_item_id.into(),
            state: "already_clean".into(),
            archive_manifest_path: repository_relative_path(&root, &manifest_path),
            moved_artifacts: Vec::new(),
            recorded_at: now(),
        });
    }

    let mut moved: Vec<ActiveArtifactReconciliationArtifact> = Vec::new();
    for variant in &variants {
        let source = active.join(&variant.name);
        optional_regular_artifact(&source, "historical Work Item artifact")?;
        let target = archive.join(&variant.name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(ObserverError::State {
                path: target,
                message: "artifact reconciliation target already exists".into(),
            });
        }
        let bytes = read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
            path: source.clone(),
            source: source_error,
        })?;
        let digest = Digest::sha256_bytes(&bytes);
        if let Err(source_error) = fs::rename(&source, &target) {
            for artifact in moved.iter().rev() {
                let moved_source = root.join(&artifact.source_path);
                let moved_target = root.join(&artifact.target_path);
                let _ = fs::rename(&moved_target, &moved_source);
            }
            return Err(ObserverError::Read {
                path: target,
                source: source_error,
            });
        }
        moved.push(ActiveArtifactReconciliationArtifact {
            source_path: repository_relative_path(&root, &source),
            target_path: repository_relative_path(&root, &target),
            digest,
        });
    }

    let receipt = ActiveArtifactReconciliationReceipt {
        schema_version: 1,
        repository_id: expected_repository_id,
        work_item_id: work_item_id.into(),
        state: "reconciled".into(),
        archive_manifest_path: repository_relative_path(&root, &manifest_path),
        moved_artifacts: moved,
        recorded_at: now(),
    };
    let value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: receipt_path.clone(),
        message: error.to_string(),
    })?;
    let destination = if fs::symlink_metadata(&receipt_path).is_ok() {
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: receipt_path.clone(),
                message: error.to_string(),
            })?;
        let digest_string = digest.to_string();
        let digest_suffix = digest_string
            .strip_prefix("sha256:")
            .unwrap_or(&digest_string);
        archive.join(format!(
            "{work_item_id}.artifact-reconciliation.{digest_suffix}.json"
        ))
    } else {
        receipt_path.clone()
    };
    if let Err(error) = atomic_json(&destination, &value) {
        for artifact in &receipt.moved_artifacts {
            let source = root.join(&artifact.source_path);
            let target = root.join(&artifact.target_path);
            let _ = fs::rename(target, source);
        }
        return Err(error);
    }
    Ok(receipt)
}

type PendingArchiveArtifact = (String, String, PathBuf, PathBuf, Vec<u8>, Vec<u8>);
type MovedArchiveArtifact = (PathBuf, PathBuf, Vec<u8>, bool);

fn rollback_archive_artifacts(moved: &[MovedArchiveArtifact]) -> Result<(), String> {
    let mut failures = Vec::new();
    for (source, target, original, normalized) in moved.iter().rev() {
        if *normalized {
            if let Err(error) = fs::remove_file(target)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                failures.push(format!("remove {}: {error}", target.display()));
            }
            if let Err(error) = atomic_write(source, original) {
                failures.push(format!("restore {}: {error}", source.display()));
            }
        } else if let Err(error) = fs::rename(target, source) {
            failures.push(format!("restore {}: {error}", source.display()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

fn move_archive_artifacts(
    pending: &[PendingArchiveArtifact],
    mut install: impl FnMut(&Path, &Path, &[u8], &[u8]) -> Result<(), ObserverError>,
) -> Result<Vec<MovedArchiveArtifact>, ObserverError> {
    let mut moved = Vec::new();
    for (_, _, source, target, source_bytes, archived_bytes) in pending {
        let normalized = source_bytes != archived_bytes;
        if let Err(error) = install(source, target, source_bytes, archived_bytes) {
            return match rollback_archive_artifacts(&moved) {
                Ok(()) => Err(error),
                Err(rollback_error) => Err(ObserverError::State {
                    path: source.clone(),
                    message: format!(
                        "archive install failed: {error}; rollback failed: {rollback_error}"
                    ),
                }),
            };
        }
        moved.push((
            source.clone(),
            target.clone(),
            source_bytes.clone(),
            normalized,
        ));
    }
    Ok(moved)
}

fn archive_work_item_internal(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    historical_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    if let Some(runtime) = current_runtime {
        task_authorization::require_task_caller(
            &root,
            work_item_id,
            "archive_when_reviewed",
            runtime,
            caller,
        )?;
    } else {
        task_authorization::reject_legacy_task_write(&root, work_item_id)?;
    }

    let ai = root.join(".ai");
    let active = ai.join("work-items/active");
    let archive = ai.join("work-items/archive");
    let existing_manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    match fs::symlink_metadata(&existing_manifest_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: existing_manifest_path,
                message: "archive manifest must not be a symlink".into(),
            });
        }
        Ok(_) => {
            return Err(ObserverError::State {
                path: existing_manifest_path,
                message: "work item is already archived".into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: existing_manifest_path,
                source,
            });
        }
    }
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let summary: serde_json::Value = read_json(&summary_path)?;
    material_review::require_material_review_gate(&root, &contract, &summary_path, "archive")?;
    let active_leases = list_parallel_slots(&root)?;
    if let Some(lease) = active_leases
        .iter()
        .find(|lease| lease.work_item_id == work_item_id)
    {
        return Err(ObserverError::State {
            path: slot_lease_path(&root, lease.slot_id),
            message: "archive requires releasing the Work Item's active parallel slot".into(),
        });
    }
    if let Some(decision) = load_recovery_decision(&root, work_item_id, current_runtime)?
        .filter(|decision| decision.decision == "supersede")
    {
        if let Some(runtime) = current_runtime
            && (decision.runtime_version != runtime.runtime_version
                || decision.runtime_digest != runtime.runtime_digest)
        {
            return Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message:
                    "supersession decision Runtime identity does not match the current Runtime"
                        .into(),
            });
        }
        if let Some(runtime) = current_runtime {
            action_admission::require_current_action_admission_with_caller(
                &root,
                work_item_id,
                "archive_when_reviewed",
                runtime,
                caller,
            )?;
        }
        return archive_superseded_work_item(&root, work_item_id, &decision);
    }
    require_explicit_resource_finalization_plan(&contract, &contract_path, "archive")?;
    if summary["state"] != serde_json::json!("finish_ready") {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "archive requires a finish_ready Work Item state".into(),
        });
    }
    if summary["checkpointCount"] != serde_json::json!(1)
        || summary["preflightState"] != serde_json::json!("green")
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "archive requires one checkpoint and a green preflight result".into(),
        });
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    if contract.checkpoint_policy.is_some() {
        let current_contract_hash = contract_digest(&contract_path)?.to_string();
        if let Err(errors) = validate_checkpoint_evidence_bindings(
            &contract,
            &summary,
            &repository_id(&root).to_string(),
            &snapshot_digest(&snapshot)?.to_string(),
            &current_contract_hash,
        ) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: format!("checkpoint evidence is invalid: {}", errors.join(", ")),
            });
        }
    }
    let historical_evidence = historical_runtime
        .map(|runtime| validate_historical_archive_evidence(&root, &contract, &snapshot, runtime))
        .transpose()?;
    let evidence_state = if historical_runtime.is_some() {
        verification_evidence_state(&root, &contract, &snapshot, false, None)?
    } else {
        verification_evidence_state(&root, &contract, &snapshot, false, current_runtime)?
    };
    if evidence_state != EvidenceState::Complete {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{work_item_id}.verification.json")),
            message: "archive requires valid verification evidence".into(),
        });
    }
    if let Some(runtime) = current_runtime {
        require_green_governance_with_runtime(
            &root,
            &contract_path,
            &contract,
            &snapshot,
            "archive",
            runtime,
        )?;
    } else {
        require_green_governance(&root, &contract_path, &contract, &snapshot, "archive")?;
    }
    if let Some(runtime) = current_runtime {
        action_admission::require_current_action_admission_with_caller(
            &root,
            work_item_id,
            "archive_when_reviewed",
            runtime,
            caller,
        )?;
    }
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let outcome = read_json(&outcome_path)?;
    if outcome["verification"]["status"] != "verified" {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "archive requires a verified outcome".into(),
        });
    }
    let mut policy_bound_projection = false;
    if outcome.get("taskOutcomeReport").is_some() {
        let events_path = task_outcome_event_path(&root, work_item_id, false);
        let events = validate_task_outcome_events(
            &root,
            &events_path,
            &contract.repository_id,
            work_item_id,
        )?;
        validate_active_task_outcome_projection_binding(
            &root,
            work_item_id,
            &contract,
            &summary,
            &outcome,
            &events,
            &snapshot_digest(&snapshot).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?,
        )?;
        policy_bound_projection = !summary["taskOutcomeProjectionPolicy"].is_null()
            && !summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null();
        if !policy_bound_projection {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "archive requires the validated Task Outcome projection policy and finish binding".into(),
            });
        }
    }
    fs::create_dir_all(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })?;
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if manifest_path.exists() {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "archive manifest already exists".into(),
        });
    }
    let mut artifacts: Vec<(String, String)> = vec![
        ("contract".into(), "contract.json".into()),
        ("summary".into(), "summary.json".into()),
        ("outcome".into(), "outcome.json".into()),
    ];
    let events_source = task_outcome_event_path(&root, work_item_id, false);
    if optional_regular_artifact(&events_source, "Task Outcome event stream")? {
        artifacts.push(("events".into(), "events.jsonl".into()));
    }
    let report_source = active.join(format!("{work_item_id}.task-report.json"));
    if optional_regular_artifact(&report_source, "Task Outcome report")? {
        artifacts.push(("taskReport".into(), "task-report.json".into()));
    }
    let markdown_source = active.join(format!("{work_item_id}.task-report.md"));
    if optional_regular_artifact(&markdown_source, "Task Outcome Markdown report")? {
        artifacts.push(("taskReportMarkdown".into(), "task-report.md".into()));
    }
    let approach_source = active.join(format!("{work_item_id}.approach.json"));
    if optional_regular_artifact(&approach_source, "Implementation approach")? {
        artifacts.push(("approach".into(), "approach.json".into()));
    }
    let intelligence_source = active.join(format!("{work_item_id}.intelligence.json"));
    if optional_regular_artifact(&intelligence_source, "Work Item intelligence sidecar")? {
        artifacts.push(("intelligence".into(), "intelligence.json".into()));
    }
    for (index, variant) in active_artifact_variants(&active)?.into_iter().enumerate() {
        let Some(suffix) = variant.name.strip_prefix(&format!("{work_item_id}.")) else {
            continue;
        };
        artifacts.push((format!("historicalArtifact{index}"), suffix.to_owned()));
    }
    let mut pending = Vec::new();
    let cutoff_bound_report = if artifacts
        .iter()
        .any(|(_, suffix)| suffix == "task-report.json")
    {
        let bytes =
            read_governance_bytes(&report_source).map_err(|source| ObserverError::Read {
                path: report_source.clone(),
                source,
            })?;
        let report: TaskOutcomeReport =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: report_source.clone(),
                message: format!("active Task Outcome report is invalid: {error}"),
            })?;
        if let Some(usage) = report.usage.as_ref() {
            usage::validate_frozen_usage_snapshot(&root, usage)?;
        }
        report.usage.is_some()
    } else {
        false
    };
    for (name, suffix) in artifacts {
        let source_path = active.join(format!("{work_item_id}.{suffix}"));
        if name.starts_with("historicalArtifact")
            && !optional_regular_artifact(&source_path, "historical Work Item artifact")?
        {
            continue;
        }
        let target = archive.join(format!("{work_item_id}.{suffix}"));
        let source_bytes =
            read_governance_bytes(&source_path).map_err(|error| ObserverError::Read {
                path: source_path.clone(),
                source: error,
            })?;
        let archived_bytes = if cutoff_bound_report
            && matches!(suffix.as_str(), "task-report.json" | "task-report.md")
        {
            source_bytes.clone()
        } else {
            normalized_archive_artifact_bytes(&suffix, &source_bytes, work_item_id)?
        };
        let archived_bytes = if policy_bound_projection && suffix == "outcome.json" {
            let mut normalized: serde_json::Value = serde_json::from_slice(&archived_bytes)
                .map_err(|error| ObserverError::State {
                    path: target.clone(),
                    message: format!("invalid normalized Outcome while preserving report: {error}"),
                })?;
            let original: serde_json::Value =
                serde_json::from_slice(&source_bytes).map_err(|error| ObserverError::State {
                    path: source_path.clone(),
                    message: format!("invalid active Outcome while preserving report: {error}"),
                })?;
            if let Some(report) = original.get("taskOutcomeReport") {
                normalized["taskOutcomeReport"] = report.clone();
            }
            serde_json::to_vec_pretty(&normalized).map_err(|error| ObserverError::State {
                path: target.clone(),
                message: format!("serialize frozen Outcome report copy: {error}"),
            })?
        } else {
            archived_bytes
        };
        if target.exists() {
            return Err(ObserverError::State {
                path: target,
                message: "archive target already exists".into(),
            });
        }
        pending.push((
            name.to_string(),
            suffix.to_string(),
            source_path,
            target,
            source_bytes,
            archived_bytes,
        ));
    }
    let task_report_digest = pending
        .iter()
        .find(|(_, suffix, ..)| suffix == "task-report.json")
        .map(|(_, _, _, _, _, bytes)| Digest::sha256_bytes(bytes).to_string());
    let task_report_markdown_digest = pending
        .iter()
        .find(|(_, suffix, ..)| suffix == "task-report.md")
        .map(|(_, _, _, _, _, bytes)| Digest::sha256_bytes(bytes).to_string());
    if let Some((_, suffix, _, _, _, archived_bytes)) = pending
        .iter_mut()
        .find(|(_, suffix, ..)| suffix == "outcome.json")
    {
        let mut outcome: serde_json::Value =
            serde_json::from_slice(archived_bytes).map_err(|error| ObserverError::State {
                path: archive.join(format!("{work_item_id}.{suffix}")),
                message: format!("invalid normalized Outcome while archiving: {error}"),
            })?;
        if let Some(digest) = task_report_digest {
            outcome["taskReportDigest"] = serde_json::Value::String(digest);
        }
        if let Some(digest) = task_report_markdown_digest {
            outcome["taskReportMarkdownDigest"] = serde_json::Value::String(digest);
        }
        *archived_bytes =
            serde_json::to_vec_pretty(&outcome).map_err(|error| ObserverError::State {
                path: archive.join(format!("{work_item_id}.{suffix}")),
                message: format!("serialize normalized Outcome while archiving: {error}"),
            })?;
    }
    let mut files = serde_json::Map::new();
    let mut historical_artifacts = Vec::new();
    for (name, suffix, _, _, _, archived_bytes) in &pending {
        files.insert(
            format!("{name}Path"),
            serde_json::Value::String(format!(".ai/work-items/archive/{work_item_id}.{suffix}")),
        );
        files.insert(
            format!("{name}Digest"),
            serde_json::Value::String(Digest::sha256_bytes(archived_bytes).to_string()),
        );
        if name.starts_with("historicalArtifact") {
            let path = format!(".ai/work-items/archive/{work_item_id}.{suffix}");
            let kind = if suffix.starts_with("outcome.") {
                "outcome"
            } else {
                "events"
            };
            historical_artifacts.push(serde_json::json!({
                "path": path,
                "kind": kind,
                "digest": Digest::sha256_bytes(archived_bytes),
            }));
        }
    }
    let moved =
        move_archive_artifacts(&pending, |source, target, source_bytes, archived_bytes| {
            if source_bytes != archived_bytes {
                atomic_write(target, archived_bytes)
            } else {
                fs::rename(source, target).map_err(|source_error| ObserverError::Read {
                    path: target.into(),
                    source: source_error,
                })
            }
        })?;
    for (source, _target, _original, normalized) in &moved {
        if *normalized && let Err(source_error) = fs::remove_file(source) {
            let rollback = rollback_archive_artifacts(&moved);
            return Err(ObserverError::Read {
                path: source.clone(),
                source: if let Err(rollback_error) = rollback {
                    std::io::Error::other(format!(
                        "{source_error}; archive rollback failed: {rollback_error}"
                    ))
                } else {
                    source_error
                },
            });
        }
    }
    let timestamp = now();
    let lifecycle_time = usage::lifecycle_now();
    let mut manifest = serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "repositoryId": repository_id(&root).to_string(),
        "state": "archived",
        "closeRequired": true,
        "files": files,
        "historicalArtifacts": historical_artifacts,
        "createdAt": timestamp,
        "occurredAt": lifecycle_time,
        "recordedAt": lifecycle_time,
        "actorProvenance": "unknown",
    });
    if let Some(runtime) = current_runtime {
        manifest["runtimeVersion"] = runtime.runtime_version.clone().into();
        manifest["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    }
    if let Some(binding) = historical_evidence {
        manifest["historicalEvidence"] = binding;
        manifest["archiveRoute"] = serde_json::json!("historical_evidence_compatibility");
    }
    if let Err(error) = atomic_json(&manifest_path, &manifest) {
        return match rollback_archive_artifacts(&moved) {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(ObserverError::State {
                path: manifest_path,
                message: format!(
                    "archive manifest write failed: {error}; rollback failed: {rollback_error}"
                ),
            }),
        };
    }
    let _ = fs::remove_file(ai.join("knowledge/index.json"));
    Ok(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "archived".into(),
        timestamp,
        start_advisory: None,
    })
}

#[cfg(test)]
mod archive_transaction_tests {
    use super::*;

    #[test]
    fn archive_install_failure_restores_prior_split_artifacts() {
        let directory = tempfile::tempdir().expect("transaction fixture directory");
        let active = directory.path().join("active");
        let archive = directory.path().join("archive");
        fs::create_dir_all(&active).expect("active directory");
        fs::create_dir_all(&archive).expect("archive directory");

        let first_source = active.join("contract.json");
        let first_target = archive.join("contract.json");
        let first_bytes = b"original contract".to_vec();
        fs::write(&first_source, &first_bytes).expect("first source artifact");

        let second_source = active.join("summary.json");
        let second_target = archive.join("summary.json");
        let second_original = b"active summary".to_vec();
        let second_normalized = b"normalized summary".to_vec();
        fs::write(&second_source, &second_original).expect("second source artifact");

        let third_source = active.join("outcome.json");
        let third_target = archive.join("outcome.json");
        let third_bytes = b"active outcome".to_vec();
        fs::write(&third_source, &third_bytes).expect("third source artifact");

        let pending = vec![
            (
                "contract".into(),
                "contract.json".into(),
                first_source.clone(),
                first_target.clone(),
                first_bytes.clone(),
                first_bytes.clone(),
            ),
            (
                "summary".into(),
                "summary.json".into(),
                second_source.clone(),
                second_target.clone(),
                second_original.clone(),
                second_normalized,
            ),
            (
                "outcome".into(),
                "outcome.json".into(),
                third_source.clone(),
                third_target.clone(),
                third_bytes.clone(),
                third_bytes.clone(),
            ),
        ];
        let mut writes = 0;
        let error = move_archive_artifacts(&pending, |source, target, original, normalized| {
            writes += 1;
            if writes == 3 {
                return Err(ObserverError::State {
                    path: target.into(),
                    message: "injected archive install failure".into(),
                });
            }
            if original == normalized {
                fs::rename(source, target).map_err(|source| ObserverError::Read {
                    path: target.into(),
                    source,
                })
            } else {
                atomic_write(target, normalized)
            }
        })
        .expect_err("the third install fails after two prior artifact moves");
        assert!(
            error
                .to_string()
                .contains("injected archive install failure")
        );

        assert_eq!(
            fs::read(&first_source).expect("first source restored"),
            first_bytes
        );
        assert!(!first_target.exists(), "first archive target rolled back");
        assert_eq!(
            fs::read(&second_source).expect("second source preserved"),
            second_original
        );
        assert!(!second_target.exists(), "normalized target rolled back");
        assert_eq!(
            fs::read(&third_source).expect("failed source untouched"),
            third_bytes
        );
        assert!(!third_target.exists(), "failed target was never installed");
    }
}

fn archive_superseded_work_item(
    root: &Path,
    work_item_id: &str,
    decision: &RecoveryDecisionReceipt,
) -> Result<LifecycleReceipt, ObserverError> {
    let ai = root.join(".ai");
    let active = ai.join("work-items/active");
    let archive = ai.join("work-items/archive");
    fs::create_dir_all(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })?;
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if fs::symlink_metadata(&manifest_path).is_ok() {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "archive manifest already exists".into(),
        });
    }
    let mut candidates: Vec<(String, String)> = vec![
        ("contract".into(), "contract.json".into()),
        ("summary".into(), "summary.json".into()),
        ("outcome".into(), "outcome.json".into()),
        ("approach".into(), "approach.json".into()),
        ("intelligence".into(), "intelligence.json".into()),
        ("events".into(), "events.jsonl".into()),
        ("taskReport".into(), "task-report.json".into()),
        ("taskReportMarkdown".into(), "task-report.md".into()),
    ];
    for (index, variant) in active_artifact_variants(&active)?.into_iter().enumerate() {
        let Some(suffix) = variant.name.strip_prefix(&format!("{work_item_id}.")) else {
            continue;
        };
        candidates.push((format!("historicalArtifact{index}"), suffix.to_owned()));
    }
    let mut files = serde_json::Map::new();
    let mut historical_artifacts = Vec::new();
    let mut pending = Vec::new();
    for (name, suffix) in candidates {
        let source = active.join(format!("{work_item_id}.{suffix}"));
        if !optional_regular_artifact(&source, name.as_str())? {
            continue;
        }
        let target = archive.join(format!("{work_item_id}.{suffix}"));
        if fs::symlink_metadata(&target).is_ok() {
            return Err(ObserverError::State {
                path: target,
                message: "superseded archive target already exists".into(),
            });
        }
        let bytes = read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
            path: source.clone(),
            source: source_error,
        })?;
        files.insert(
            format!("{name}Path"),
            serde_json::json!(format!(".ai/work-items/archive/{work_item_id}.{suffix}")),
        );
        files.insert(
            format!("{name}Digest"),
            serde_json::json!(Digest::sha256_bytes(&bytes).to_string()),
        );
        if name.starts_with("historicalArtifact") {
            historical_artifacts.push(serde_json::json!({
                "path": format!(".ai/work-items/archive/{work_item_id}.{suffix}"),
                "kind": if suffix.starts_with("outcome.") { "outcome" } else { "events" },
                "digest": Digest::sha256_bytes(&bytes),
            }));
        }
        pending.push((source, target));
    }
    for (required, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
    ] {
        if !files.contains_key(&format!("{required}Digest")) {
            return Err(ObserverError::State {
                path: active.join(format!("{work_item_id}.{suffix}")),
                message: "superseded archive requires contract, summary, and outcome".into(),
            });
        }
    }
    let mut moved = Vec::new();
    for (source, target) in &pending {
        if let Err(source_error) = fs::rename(source, target) {
            for (moved_source, moved_target) in moved.into_iter().rev() {
                let _ = fs::rename(moved_target, moved_source);
            }
            return Err(ObserverError::Read {
                path: target.clone(),
                source: source_error,
            });
        }
        moved.push((source.clone(), target.clone()));
    }
    let timestamp = now();
    let decision_value = serde_json::to_value(decision).map_err(|error| ObserverError::State {
        path: ai.join("decisions"),
        message: error.to_string(),
    })?;
    let canonical_decision_path = ai
        .join("decisions")
        .join(format!("{work_item_id}.recovery.json"));
    let decision_path =
        if read_json(&canonical_decision_path).ok().as_ref() == Some(&decision_value) {
            canonical_decision_path
        } else {
            let digest = cockpit_protocol::digest_json(&decision_value).map_err(|error| {
                ObserverError::State {
                    path: ai.join("decisions"),
                    message: error.to_string(),
                }
            })?;
            let digest_string = digest.to_string();
            let suffix = digest_string
                .strip_prefix("sha256:")
                .unwrap_or(&digest_string);
            ai.join("decisions")
                .join(format!("{work_item_id}.recovery.{suffix}.json"))
        };
    let manifest = serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "state": "superseded",
        "historicalEvidence": true,
        "supersededBy": decision.successor_work_item_id,
        "supersessionDecisionPath": repository_relative_path(root, &decision_path),
        "files": files,
        "historicalArtifacts": historical_artifacts,
        "createdAt": timestamp,
    });
    if let Err(error) = atomic_json(&manifest_path, &manifest) {
        for (moved_source, moved_target) in moved.into_iter().rev() {
            let _ = fs::rename(moved_target, moved_source);
        }
        return Err(error);
    }
    let _ = fs::remove_file(ai.join("knowledge/index.json"));
    Ok(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "superseded".into(),
        timestamp,
        start_advisory: None,
    })
}

fn git_text(root: &Path, args: &[&str]) -> Option<String> {
    let output = cockpit_git::observation_command()
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

fn set_resource_context_on_active_contract(
    root: &Path,
    work_item_id: &str,
    context: &ResourceFinalizationContext,
) -> Result<Contract, ObserverError> {
    cockpit_protocol::validate_resource_finalization_context(context).map_err(|error| {
        ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.contract.json")),
            message: error.to_string(),
        }
    })?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut value = read_json(&contract_path)?;
    value["resourceContext"] =
        serde_json::to_value(context).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    atomic_json(&contract_path, &value)?;
    read_contract(&contract_path)
}

fn require_explicit_resource_finalization_plan(
    contract: &Contract,
    contract_path: &Path,
    operation: &str,
) -> Result<(), ObserverError> {
    let Some(context) = contract.resource_context.as_ref() else {
        return Ok(());
    };
    if context.is_provisional() {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!(
                "{operation} requires a non-provisional resource finalization plan; run finalize-plan before {operation}"
            ),
        });
    }
    cockpit_protocol::validate_resource_finalization_context(context).map_err(|error| {
        ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!("{operation} resource finalization plan is invalid: {error}"),
        }
    })
}

pub fn close_work_item(root: &Path, work_item_id: &str) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    Err(ObserverError::State {
        path: root.join(".ai/decisions"),
        message: "close requires an explicit human decision".into(),
    })
}

pub fn close_work_item_with_decision(
    root: &Path,
    work_item_id: &str,
    human_decision: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    if human_decision.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "human decision must not be empty".into(),
        });
    }
    close_work_item_with_structured_decision(
        root,
        work_item_id,
        &HumanDecision {
            decision: human_decision.trim().into(),
            actor: "legacy-cli".into(),
            authority_source: "explicit-cli".into(),
            reason:
                "legacy human-decision input; provide structured fields for enterprise assurance"
                    .into(),
            evidence_refs: Vec::new(),
            policy_refs: Vec::new(),
            decided_at: now(),
            resume_condition: None,
        },
    )
}

pub fn close_work_item_with_decision_and_runtime(
    root: &Path,
    work_item_id: &str,
    human_decision: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    if human_decision.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "human decision must not be empty".into(),
        });
    }
    close_work_item_with_structured_decision_and_runtime(
        root,
        work_item_id,
        &HumanDecision {
            decision: human_decision.trim().into(),
            actor: "legacy-cli".into(),
            authority_source: "explicit-cli".into(),
            reason:
                "legacy human-decision input; provide structured fields for enterprise assurance"
                    .into(),
            evidence_refs: Vec::new(),
            policy_refs: Vec::new(),
            decided_at: now(),
            resume_condition: None,
        },
        runtime,
    )
}

pub fn close_work_item_with_structured_decision(
    root: &Path,
    work_item_id: &str,
    human_decision: &HumanDecision,
) -> Result<LifecycleReceipt, ObserverError> {
    close_work_item_with_structured_decision_internal(root, work_item_id, human_decision, None)
}

pub fn close_work_item_with_structured_decision_and_runtime(
    root: &Path,
    work_item_id: &str,
    human_decision: &HumanDecision,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    close_work_item_with_structured_decision_internal(
        root,
        work_item_id,
        human_decision,
        Some(runtime),
    )
}

fn close_work_item_with_structured_decision_internal(
    root: &Path,
    work_item_id: &str,
    human_decision: &HumanDecision,
    current_runtime: Option<&RuntimeContext>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if !is_canonical_close_decision(&human_decision.decision) {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: format!(
                "human decision must be one of: {}",
                canonical_close_decisions().join(", ")
            ),
        });
    }
    for (field, value) in [
        ("decision", human_decision.decision.as_str()),
        ("actor", human_decision.actor.as_str()),
        ("authoritySource", human_decision.authority_source.as_str()),
        ("reason", human_decision.reason.as_str()),
        ("decidedAt", human_decision.decided_at.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message: format!("human decision field {field} must not be empty"),
            });
        }
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let archive = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&archive)?;
    let recovery_decision = load_recovery_decision(&root, work_item_id, current_runtime)?;
    let amendment_revalidation = recovery_decision.as_ref().is_some_and(|decision| {
        decision.decision == "successor"
            && decision.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
    });
    let amendment_revalidation_resolved = amendment_revalidation
        && recovery_successor_resolves_pending_close(
            &root,
            work_item_id,
            &repository_id(&root).to_string(),
        );
    let mut historical_archive_integrity = None;
    if let Err(manifest_error) = verify_archive_manifest(&root, work_item_id, &manifest) {
        let can_quarantine = recovery_decision
            .as_ref()
            .is_some_and(|decision| decision.decision == "supersede");
        if can_quarantine {
            if recovery_decision
                .as_ref()
                .and_then(|decision| decision.predecessor_archive_manifest_digest.as_ref())
                .is_some()
            {
                match verify_historical_supersede_manifest(
                    &root,
                    work_item_id,
                    &manifest,
                    recovery_decision
                        .as_ref()
                        .expect("supersede decision exists"),
                ) {
                    Ok(Some(artifact)) => historical_archive_integrity = Some(artifact),
                    Ok(None) => return Err(manifest_error),
                    Err(error) => return Err(error),
                }
            } else {
                return Err(manifest_error);
            }
        } else {
            return Err(manifest_error);
        }
    }
    let manifest_superseded = manifest["state"] == serde_json::json!("superseded");
    let superseded = manifest_superseded
        || recovery_decision
            .as_ref()
            .is_some_and(|decision| decision.decision == "supersede");
    if manifest_superseded
        && (!manifest["historicalEvidence"].as_bool().unwrap_or(false)
            || manifest["supersededBy"].as_str().is_none())
    {
        return Err(ObserverError::State {
            path: archive.clone(),
            message: "superseded archive manifest is missing historical binding".into(),
        });
    }
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let effective_resource_context = effective_resource_context(&root, work_item_id, &contract)?;
    if !superseded && !amendment_revalidation_resolved {
        let documentation_findings = documentation_projection_findings(&root, &contract)?;
        if !documentation_findings.is_empty() {
            return Err(ObserverError::State {
                path: root.join("docs"),
                message: format!(
                    "close documentation projection preconditions are blocked: {}",
                    documentation_findings.join(", ")
                ),
            });
        }
    }
    let summary_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.summary.json"));
    let summary: serde_json::Value = read_json(&summary_path)?;
    let mut finalization_binding: Option<serde_json::Value> = None;
    if amendment_revalidation_resolved && effective_resource_context.is_some() {
        let finalization_path = resource_finalization_decision_path(&root, work_item_id);
        finalization_binding = Some(require_resource_finalization_for_close(
            &root,
            work_item_id,
            current_runtime,
            human_decision,
        )?);
        if !finalization_path.exists() {
            return Err(ObserverError::State {
                path: finalization_path,
                message: "resolved Contract-amendment revalidation still requires provider finalization evidence".into(),
            });
        }
    }
    if (!superseded && summary["state"] != serde_json::json!("finish_ready"))
        || summary["checkpointCount"] != serde_json::json!(1)
        || (!superseded && summary["preflightState"] != serde_json::json!("green"))
    {
        return Err(ObserverError::State {
            path: summary_path,
            message:
                "close requires archived finish_ready state, one checkpoint, and green preflight"
                    .into(),
        });
    }
    if !superseded && !amendment_revalidation_resolved {
        let git =
            cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
        let snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        if contract.checkpoint_policy.is_some() {
            let current_contract_hash = contract_digest(&contract_path)?.to_string();
            let archived_snapshot = summary
                .get("preflightRepositorySnapshotDigest")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let expected_snapshot = if archived_snapshot.is_empty() {
                snapshot_digest(&snapshot)?.to_string()
            } else {
                archived_snapshot
            };
            if let Err(errors) = validate_checkpoint_evidence_bindings(
                &contract,
                &summary,
                &repository_id(&root).to_string(),
                &expected_snapshot,
                &current_contract_hash,
            ) {
                return Err(ObserverError::State {
                    path: summary_path.clone(),
                    message: format!("checkpoint evidence is invalid: {}", errors.join(", ")),
                });
            }
        }
        let evidence_state =
            verification_evidence_state(&root, &contract, &snapshot, true, current_runtime)?;
        if evidence_state != EvidenceState::Complete
            && !archived_evidence_is_historical(&root, &contract, &snapshot, current_runtime)?
        {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/evidence")
                    .join(format!("{work_item_id}.verification.json")),
                message: "close requires valid verification evidence".into(),
            });
        }
        require_green_governance_for_archived_contract(
            &root,
            &contract_path,
            &contract,
            &snapshot,
            "close",
            current_runtime,
        )?;
        if let Some(runtime) = current_runtime {
            let requested_action = if effective_resource_context.is_some() {
                let status = work_item_status_snapshot_with_runtime(&root, work_item_id, runtime)?;
                if status.safe_actions.iter().any(|action| action == "close") {
                    "close"
                } else {
                    "close_after_cleanup"
                }
            } else {
                "close_after_review"
            };
            action_admission::require_current_action_admission(
                &root,
                work_item_id,
                requested_action,
                runtime,
            )?;
        }
        if effective_resource_context.is_some() {
            finalization_binding = Some(require_resource_finalization_for_close(
                &root,
                work_item_id,
                current_runtime,
                human_decision,
            )?);
        }
    }
    validate_policy_decision(&root, &contract, human_decision)?;
    let outcome = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.outcome.json"));
    let outcome_value = read_json(&outcome)?;
    if !superseded && outcome_value["verification"]["status"] != "verified" {
        return Err(ObserverError::State {
            path: outcome,
            message: "close requires a verified outcome".into(),
        });
    }
    let ordinary_cleanup_binding = if effective_resource_context.is_none()
        && !superseded
        && !amendment_revalidation_resolved
    {
        current_runtime
            .map(|runtime| {
                capture_ordinary_cleanup_binding(
                    &root,
                    work_item_id,
                    &contract,
                    &contract_path,
                    &archive,
                    runtime,
                )
            })
            .transpose()?
    } else {
        None
    };
    let timestamp = now();
    let receipt = LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "closed".into(),
        timestamp: timestamp.clone(),
        start_advisory: None,
    };
    let receipt_value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let decision_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    if decision_path.exists() {
        return Err(ObserverError::State {
            path: decision_path,
            message: "work item is already closed".into(),
        });
    }
    let mut decision = receipt_value;
    decision["repositoryId"] = contract.repository_id.clone().into();
    let lifecycle_time = usage::lifecycle_now();
    decision["occurredAt"] = lifecycle_time.clone().into();
    decision["recordedAt"] = lifecycle_time.into();
    decision["actorProvenance"] = "structuredDecision.actor".into();
    if let Some(runtime) = current_runtime {
        decision["runtimeVersion"] = runtime.runtime_version.clone().into();
        decision["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    }
    if let Some(binding) = finalization_binding {
        decision["resourceFinalizationHeadPath"] = binding["headPath"].clone();
        decision["resourceFinalizationHeadDigest"] = binding["headDigest"].clone();
        decision["resourceFinalizationSequence"] = binding["sequence"].clone();
    }
    if let Some(binding) = ordinary_cleanup_binding {
        let binding = serde_json::to_value(binding).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
        decision["ordinaryCleanupBindingDigest"] = cockpit_protocol::digest_json(&binding)
            .map_err(|error| ObserverError::State {
                path: root.join(".ai/decisions"),
                message: error.to_string(),
            })?
            .to_string()
            .into();
        decision["ordinaryCleanupBinding"] = binding;
    }
    decision["humanDecision"] = serde_json::Value::String(human_decision.decision.trim().into());
    decision["decisionState"] = serde_json::Value::String("confirmed".into());
    if amendment_revalidation_resolved {
        let recovery = recovery_decision
            .as_ref()
            .expect("amendment revalidation resolution has a recovery decision");
        decision["historicalRevalidation"] = serde_json::json!({
            "state": "current_successor_revalidated",
            "successorWorkItemId": recovery.successor_work_item_id,
            "historicalContractDigest": recovery.predecessor_contract_digest,
            "currentContractDigest": recovery.current_contract_digest,
            "historicalVerificationEvidenceDigest": recovery.predecessor_verification_evidence_digest,
            "archiveManifestDigest": recovery.predecessor_archive_manifest_digest,
            "assurance": "historical_low",
            "originalEvidencePreserved": true,
        });
    }
    if let Some(artifact) = historical_archive_integrity {
        decision["historicalArchiveIntegrity"] = serde_json::json!({
            "state": "quarantined",
            "artifact": artifact.artifact,
            "expectedDigest": artifact.expected_digest,
            "actualDigest": artifact.actual_digest,
            "manifestDigest": recovery_decision
                .as_ref()
                .and_then(|value| value.predecessor_archive_manifest_digest.as_ref())
                .map(ToString::to_string),
            "assurance": "historical_low",
            "reason": "optional archived Task Outcome Markdown bytes differ from the immutable manifest digest; bytes were preserved"
        });
    }
    if let Some(final_report) = outcome_value.get("taskOutcomeReport") {
        let mut final_report: TaskOutcomeReport = serde_json::from_value(final_report.clone())
            .map_err(|error| ObserverError::State {
                path: outcome.clone(),
                message: format!("archived Task Outcome report is invalid: {error}"),
            })?;
        final_report.sections.human_decisions.push(OutcomeClaim {
            text: format!(
                "Human decision '{}' by {} via {} at {}.",
                human_decision.decision,
                human_decision.actor,
                human_decision.authority_source,
                human_decision.decided_at
            ),
            evidence_refs: human_decision.evidence_refs.clone(),
            inference: human_decision.evidence_refs.is_empty(),
        });
        if let Some(frozen) = final_report.usage.as_ref() {
            usage::validate_frozen_usage_snapshot(&root, frozen)?;
        }
        let close_cutoff = usage::now_nanos();
        final_report.usage = Some(read_work_item_usage(
            &root,
            work_item_id,
            Some(&close_cutoff),
        )?);
        decision["usageCutoff"] = close_cutoff.into();
        let final_report =
            serde_json::to_value(&final_report).map_err(|error| ObserverError::State {
                path: outcome.clone(),
                message: format!("final Task Outcome report cannot be encoded: {error}"),
            })?;
        decision["finalReport"] = final_report.clone();
        decision["finalReportDigest"] = cockpit_protocol::digest_json(&final_report)
            .map_err(|error| ObserverError::State {
                path: outcome.clone(),
                message: error.to_string(),
            })?
            .to_string()
            .into();
    }
    decision["structuredDecision"] =
        serde_json::to_value(human_decision).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
    atomic_json(&decision_path, &decision)?;
    Ok(receipt)
}

fn require_resource_finalization_for_close(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    human_decision: &HumanDecision,
) -> Result<serde_json::Value, ObserverError> {
    let result = verify_resource_finalization_internal(root, work_item_id, runtime)?;
    let disposition = result["disposition"].as_str().unwrap_or_default();
    let historical_kind = result["receipt"]["historical"]["kind"].as_str();
    let recovered_historical_kind = result["historicalKind"].as_str();
    let decision_path = resource_finalization_decision_path(root, work_item_id);
    let cited_head = result["headDigest"].as_str().map(|digest| {
        format!(
            "{}@{digest}",
            repository_relative_path(root, &decision_path)
        )
    });
    let retained_legacy_runtime_authorized = disposition == "retained"
        && matches!(human_decision.decision.as_str(), "approved" | "confirmed")
        && result["receipt"]["after"]["pullRequest"] == "merged"
        && result["receipt"]["after"]["branch"] == "present"
        && cited_head.as_ref().is_some_and(|expected| {
            human_decision
                .evidence_refs
                .iter()
                .any(|reference| reference == expected)
        });
    let historical_retained = disposition == "retained"
        && (historical_kind == Some("shared_worktree_retained")
            || recovered_historical_kind == Some("shared_worktree_retained")
            || historical_kind == Some("direct_merge_no_pr")
            || recovered_historical_kind == Some("contract_amendment_revalidation")
            || retained_legacy_runtime_authorized);
    if !matches!(disposition, "deleted" | "abandoned") && !historical_retained {
        return Err(ObserverError::State {
            path: decision_path,
            message: format!(
                "close requires resource finalization disposition deleted or abandoned; retained resources require cleanup before close, got {disposition}"
            ),
        });
    }
    Ok(result)
}

fn validate_policy_decision(
    root: &Path,
    contract: &Contract,
    decision: &HumanDecision,
) -> Result<(), ObserverError> {
    let Some(policy) = effective_policy_for_contract(root, contract)? else {
        return Ok(());
    };
    let Some(rule) = contract_policy_rule(contract, &policy) else {
        return Ok(());
    };
    match rule.approval_mode {
        ApprovalMode::NoHumanApprovalForLowRisk => Ok(()),
        ApprovalMode::SingleAuthorizedHuman => {
            if decision.actor == "legacy-cli" || decision.authority_source == "explicit-cli" {
                return Err(ObserverError::State {
                    path: root.join(".ai/decisions"),
                    message: "policy-protected close requires structured human identity and authority source".into(),
                });
            }
            let policy_ids = policy
                .policy_id
                .strip_prefix("effective:")
                .unwrap_or(&policy.policy_id)
                .split(':')
                .collect::<Vec<_>>();
            if !decision.policy_refs.iter().any(|reference| {
                reference == &policy.policy_id || policy_ids.contains(&reference.as_str())
            }) {
                return Err(ObserverError::State {
                    path: root.join(".ai/decisions"),
                    message: format!("structured decision must bind policy {}", policy.policy_id),
                });
            }
            Ok(())
        }
        ApprovalMode::MultiPartyApproval | ApprovalMode::ExternalProviderApproval => {
            Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message: format!(
                    "policy approval mode {:?} is fail-closed until its external receipt is bound",
                    rule.approval_mode
                ),
            })
        }
    }
}

fn verify_archive_manifest(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
) -> Result<(), ObserverError> {
    verify_archive_manifest_with_options(root, work_item_id, manifest, None).map(|_| ())
}

fn verify_archive_manifest_with_options(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
) -> Result<Option<QuarantinedArchiveArtifact>, ObserverError> {
    verify_archive_manifest_with_report_options(root, work_item_id, manifest, supersede_receipt)
        .map(|verified| verified.markdown_digest_mismatch)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct QuarantinedArchiveArtifact {
    artifact: String,
    expected_digest: Digest,
    actual_digest: Digest,
}

fn supersede_receipt_binds_manifest_bytes(
    receipt: &RecoveryDecisionReceipt,
    work_item_id: &str,
    repository_id: &str,
    manifest_bytes: &[u8],
) -> bool {
    receipt.schema_version == 1
        && receipt.decision_id == "work-item-recovery"
        && receipt.decision == "supersede"
        && receipt.work_item_id == work_item_id
        && receipt.predecessor_work_item_id == work_item_id
        && receipt.repository_id == repository_id
        && receipt
            .successor_work_item_id
            .as_deref()
            .is_some_and(|successor| !successor.trim().is_empty() && successor != work_item_id)
        && receipt.predecessor_archive_manifest_digest.as_ref()
            == Some(&Digest::sha256_bytes(manifest_bytes))
}

struct VerifiedArchiveArtifacts {
    markdown_digest_mismatch: Option<QuarantinedArchiveArtifact>,
    task_outcome_report: Option<TaskOutcomeReport>,
    archived_summary: serde_json::Value,
    archived_outcome: serde_json::Value,
    archived_contract_digest: Digest,
    archived_events_bytes: Option<Vec<u8>>,
    verification_evidence_bytes: Option<Vec<u8>>,
    archive_manifest_digest: Digest,
    archive_manifest: serde_json::Value,
}

#[derive(Clone, Debug)]
enum ArchiveTaskOutcomeValidationContext {
    OrdinaryRead,
    InitialContractAmendmentRevalidation {
        predecessor_contract_digest: Digest,
        current_contract_digest: Digest,
        verification_evidence_digest: Digest,
    },
}

struct CapturedArchiveProjection {
    archive_manifest_bytes: Vec<u8>,
    repository_id: String,
    contract_bytes: Vec<u8>,
    summary_bytes: Vec<u8>,
    outcome_bytes: Vec<u8>,
    events_bytes: Option<Vec<u8>>,
    contract: CanonicalContractDocument,
    summary: serde_json::Value,
    outcome: serde_json::Value,
    events: Vec<TaskOutcomeEvent>,
    task_report_json_bytes: Option<Vec<u8>>,
    task_report_markdown_bytes: Option<Vec<u8>>,
    verification_evidence_bytes: Option<Vec<u8>>,
}

fn verify_archive_manifest_with_report_options(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    let mut no_op = || {};
    verify_archive_manifest_with_report_options_and_hook(
        root,
        work_item_id,
        manifest,
        supersede_receipt,
        &mut no_op,
    )
}

fn verify_archive_manifest_with_report_options_and_hook(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    verify_archive_manifest_with_context_and_hook(
        root,
        work_item_id,
        manifest,
        supersede_receipt,
        ArchiveTaskOutcomeValidationContext::OrdinaryRead,
        after_outer_digest_checks,
    )
}

fn verify_archive_manifest_for_contract_amendment_revalidation(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    predecessor_contract_digest: Digest,
    current_contract_digest: Digest,
    verification_evidence_digest: Digest,
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    let mut no_op = || {};
    verify_archive_manifest_with_context_and_hook(
        root,
        work_item_id,
        manifest,
        None,
        ArchiveTaskOutcomeValidationContext::InitialContractAmendmentRevalidation {
            predecessor_contract_digest,
            current_contract_digest,
            verification_evidence_digest,
        },
        &mut no_op,
    )
}

fn verify_archive_manifest_with_context_and_hook(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
    validation_context: ArchiveTaskOutcomeValidationContext,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    if manifest["workItemId"] != serde_json::Value::String(work_item_id.into())
        || !matches!(
            manifest["state"].as_str(),
            Some("archived" | "superseded" | "retired" | "replaced")
        )
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
            message: "archive manifest identity or state is invalid".into(),
        });
    }
    let archive = root.join(".ai/work-items/archive");
    let archive_manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if !is_regular_non_symlink(&archive_manifest_path)? {
        return Err(ObserverError::State {
            path: archive_manifest_path,
            message: "archive manifest must be a regular non-symlink file".into(),
        });
    }
    let archive_manifest_bytes =
        read_governance_bytes(&archive_manifest_path).map_err(|source| ObserverError::Read {
            path: archive_manifest_path.clone(),
            source,
        })?;
    let captured_manifest: serde_json::Value = serde_json::from_slice(&archive_manifest_bytes)
        .map_err(|error| ObserverError::State {
            path: archive_manifest_path.clone(),
            message: format!("archive manifest JSON is invalid: {error}"),
        })?;
    if &captured_manifest != manifest {
        return Err(ObserverError::State {
            path: archive_manifest_path,
            message: "archive manifest changed after it was read for Outcome projection".into(),
        });
    }
    if let Some(receipt) = supersede_receipt
        && !supersede_receipt_binds_manifest_bytes(
            receipt,
            work_item_id,
            &repository_id(root).to_string(),
            &archive_manifest_bytes,
        )
    {
        return Err(ObserverError::State {
            path: archive_manifest_path.clone(),
            message:
                "supersede quarantine receipt does not bind the captured archive manifest bytes"
                    .into(),
        });
    }
    let mut captured_files = BTreeMap::<String, Vec<u8>>::new();
    let expected_repository_id = repository_id(root).to_string();
    for name in ["contract", "summary", "outcome"] {
        let path = archive.join(format!("{work_item_id}.{name}.json"));
        if !is_regular_non_symlink(&path)? {
            return Err(ObserverError::State {
                path,
                message: format!("archived {name} must be a regular non-symlink file"),
            });
        }
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let expected = manifest["files"][format!("{name}Digest")]
            .as_str()
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: format!("archive manifest is missing {name} digest"),
            })?;
        let actual = Digest::sha256_bytes(&bytes).to_string();
        if actual != expected {
            return Err(ObserverError::State {
                path,
                message: format!("archived {name} digest does not match manifest"),
            });
        }
        captured_files.insert(name.to_owned(), bytes);
    }
    if !matches!(
        manifest["state"].as_str(),
        Some("superseded" | "retired" | "replaced")
    ) {
        let archived_outcome: serde_json::Value = serde_json::from_slice(
            captured_files
                .get("outcome")
                .expect("mandatory archived Outcome bytes were captured"),
        )
        .map_err(|error| ObserverError::State {
            path: archive.join(format!("{work_item_id}.outcome.json")),
            message: format!("archived Outcome JSON is invalid: {error}"),
        })?;
        for name in ["taskReport", "taskReportMarkdown"] {
            let manifest_digest = manifest["files"][format!("{name}Digest")].as_str();
            let outcome_key = match name {
                "taskReport" => "taskReportDigest",
                _ => "taskReportMarkdownDigest",
            };
            let outcome_digest = archived_outcome
                .get(outcome_key)
                .and_then(|value| value.as_str());
            if manifest_digest != outcome_digest {
                return Err(ObserverError::State {
                    path: archive.join(format!("{work_item_id}.outcome.json")),
                    message: format!("archived outcome and manifest {name} digests are not bound"),
                });
            }
        }
    }
    for (name, suffix) in [
        ("events", "events.jsonl"),
        ("approach", "approach.json"),
        ("intelligence", "intelligence.json"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        if !manifest["files"][format!("{name}Digest")].is_string() {
            continue;
        }
        let path = archive.join(format!("{work_item_id}.{suffix}"));
        if !optional_regular_artifact(&path, "archived manifest file")? {
            return Err(ObserverError::State {
                path,
                message: format!("archived {name} is missing"),
            });
        }
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        captured_files.insert(name.to_owned(), bytes.clone());
        let expected = manifest["files"][format!("{name}Digest")]
            .as_str()
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: format!("archive manifest has an invalid {name} digest"),
            })?;
        if Digest::sha256_bytes(&bytes).to_string() != expected {
            if supersede_receipt.is_some() && name == "taskReportMarkdown" {
                continue;
            }
            return Err(ObserverError::State {
                path: path.clone(),
                message: format!("archived {name} digest does not match manifest"),
            });
        }
        if name == "events" {
            validate_task_outcome_events_bytes(
                &path,
                &bytes,
                &expected_repository_id,
                work_item_id,
            )?;
        } else if name == "taskReport" {
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            let report: TaskOutcomeReport =
                serde_json::from_value(value).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: format!("archived Task Outcome report is invalid: {error}"),
                })?;
            if report.bindings.repository_id != expected_repository_id
                || report.bindings.work_item_id != work_item_id
                || report.work_item_id != work_item_id
            {
                return Err(ObserverError::State {
                    path,
                    message: "archived Task Outcome report identity does not match repository or Work Item".into(),
                });
            }
            if let Some(usage) = report.usage.as_ref() {
                usage::validate_frozen_usage_snapshot(root, usage)?;
            }
        } else if name == "intelligence" {
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            let intelligence: WorkItemIntelligence =
                serde_json::from_value(value).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: format!("archived Work Item intelligence is invalid: {error}"),
                })?;
            if intelligence.repository_id != expected_repository_id
                || intelligence.work_item_id != work_item_id
            {
                return Err(ObserverError::State {
                    path,
                    message: "archived Work Item intelligence identity does not match repository or Work Item".into(),
                });
            }
        }
    }
    if let Some(historical) = manifest.get("historicalArtifacts") {
        let entries = historical.as_array().ok_or_else(|| ObserverError::State {
            path: archive.join(format!("{work_item_id}.archive.json")),
            message: "archive historicalArtifacts must be an array".into(),
        })?;
        let expected_prefix = format!(".ai/work-items/archive/{work_item_id}.");
        let mut paths = BTreeSet::new();
        for entry in entries {
            let path_value = entry
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| ObserverError::State {
                    path: archive.join(format!("{work_item_id}.archive.json")),
                    message: "archive historical artifact path is missing".into(),
                })?;
            let digest = entry
                .get("digest")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| ObserverError::State {
                    path: archive.join(format!("{work_item_id}.archive.json")),
                    message: "archive historical artifact digest is missing".into(),
                })?;
            if !path_value.starts_with(&expected_prefix)
                || path_value.contains("..")
                || path_value.contains('\\')
                || !paths.insert(path_value.to_owned())
            {
                return Err(ObserverError::State {
                    path: archive.join(format!("{work_item_id}.archive.json")),
                    message: "archive historical artifact path is unsafe or duplicated".into(),
                });
            }
            let relative = path_value.strip_prefix("./").unwrap_or(path_value);
            let path = root.join(relative);
            if !optional_regular_artifact(&path, "archived historical Work Item artifact")? {
                return Err(ObserverError::State {
                    path,
                    message: "archive historical artifact is missing".into(),
                });
            }
            let bytes = if let Some(bytes) =
                captured_files.get(path_value.strip_prefix("./").unwrap_or(path_value))
            {
                bytes.clone()
            } else {
                read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                    path: path.clone(),
                    source,
                })?
            };
            let actual = Digest::sha256_bytes(&bytes);
            if actual.to_string() != digest {
                return Err(ObserverError::State {
                    path,
                    message: "archive historical artifact digest does not match manifest".into(),
                });
            }
        }
    }
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let contract = parse_contract_document(
        captured_files
            .get("contract")
            .expect("mandatory archived Contract bytes were captured"),
        &contract_path,
    )?;
    let summary: serde_json::Value = serde_json::from_slice(
        captured_files
            .get("summary")
            .expect("mandatory archived Summary bytes were captured"),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("archived Summary JSON is invalid: {error}"),
    })?;
    let outcome: serde_json::Value = serde_json::from_slice(
        captured_files
            .get("outcome")
            .expect("mandatory archived Outcome bytes were captured"),
    )
    .map_err(|error| ObserverError::State {
        path: outcome_path,
        message: format!("archived Outcome JSON is invalid: {error}"),
    })?;
    let event_bytes = captured_files.get("events");
    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
    let events = event_bytes
        .map(|bytes| {
            validate_task_outcome_events_bytes(
                &events_path,
                bytes,
                &contract.contract.repository_id,
                work_item_id,
            )
        })
        .transpose()?
        .unwrap_or_default();
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let verification_evidence_bytes =
        if optional_regular_artifact(&evidence_path, "archived verification evidence")? {
            Some(
                read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
                    path: evidence_path,
                    source,
                })?,
            )
        } else {
            None
        };
    let projection = CapturedArchiveProjection {
        archive_manifest_bytes,
        repository_id: expected_repository_id,
        contract_bytes: captured_files
            .get("contract")
            .expect("mandatory archived Contract bytes were captured")
            .clone(),
        summary_bytes: captured_files
            .get("summary")
            .expect("mandatory archived Summary bytes were captured")
            .clone(),
        outcome_bytes: captured_files
            .get("outcome")
            .expect("mandatory archived Outcome bytes were captured")
            .clone(),
        events_bytes: event_bytes.cloned(),
        contract,
        summary,
        outcome,
        events,
        task_report_json_bytes: captured_files.get("taskReport").cloned(),
        task_report_markdown_bytes: captured_files.get("taskReportMarkdown").cloned(),
        verification_evidence_bytes,
    };
    validate_historical_archive_manifest_binding(
        root,
        work_item_id,
        manifest,
        projection.verification_evidence_bytes.as_deref(),
        &projection.contract.digest,
        &projection.repository_id,
    )?;
    after_outer_digest_checks();
    let task_outcome_report = validate_archived_task_outcome_projection_binding(
        root,
        work_item_id,
        manifest,
        &projection,
        supersede_receipt,
        &validation_context,
    )?;
    let mismatched_report = if supersede_receipt.is_some() {
        let expected = manifest["files"]["taskReportMarkdownDigest"].as_str();
        expected
            .zip(projection.task_report_markdown_bytes.as_deref())
            .and_then(|(expected, bytes)| {
                let actual_digest = Digest::sha256_bytes(bytes);
                (actual_digest.to_string() != expected)
                    .then(|| {
                        expected.parse::<Digest>().ok().map(|expected_digest| {
                            QuarantinedArchiveArtifact {
                                artifact: "taskReportMarkdown".to_owned(),
                                expected_digest,
                                actual_digest,
                            }
                        })
                    })
                    .flatten()
            })
    } else {
        None
    };
    let archive_manifest_digest = Digest::sha256_bytes(&projection.archive_manifest_bytes);
    Ok(VerifiedArchiveArtifacts {
        markdown_digest_mismatch: mismatched_report,
        task_outcome_report,
        archived_summary: projection.summary,
        archived_outcome: projection.outcome,
        archived_contract_digest: projection.contract.digest,
        archived_events_bytes: projection.events_bytes,
        verification_evidence_bytes: projection.verification_evidence_bytes,
        archive_manifest_digest,
        archive_manifest: manifest.clone(),
    })
}

fn validate_archived_task_outcome_projection_binding(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    captured: &CapturedArchiveProjection,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
    validation_context: &ArchiveTaskOutcomeValidationContext,
) -> Result<Option<TaskOutcomeReport>, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let summary = &captured.summary;
    validate_task_outcome_projection_predecessors(summary, &summary_path)?;
    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
    let events = &captured.events;
    let outcome = &captured.outcome;
    let policy_value = &summary["taskOutcomeProjectionPolicy"];
    if policy_value.is_null() {
        let explicit_unfinished_supersede = manifest["state"] == "superseded"
            && manifest["historicalEvidence"] == true
            && manifest["supersededBy"].is_string()
            && manifest["supersessionDecisionPath"].is_string();
        let has_finish_binding = summary
            .get("lifecycleFacts")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|facts| facts.contains_key("taskOutcomeProjectionFinishBinding"));
        let has_event_binding = events
            .iter()
            .any(|event| event.projection_binding.is_some());
        if (has_finish_binding || has_event_binding) && !explicit_unfinished_supersede {
            return Err(ObserverError::State {
                path: summary_path,
                message: "Task Outcome projection policy was removed or downgraded while a finish binding remains".into(),
            });
        }
        if explicit_unfinished_supersede {
            validate_unfinished_superseded_archive(root, work_item_id, manifest, captured)?;
            return Ok(None);
        }
        if manifest["archiveRoute"] == "historical_evidence_compatibility"
            && manifest["historicalEvidence"].is_object()
        {
            return Ok(None);
        }
        return validate_legacy_archive_git_anchor(root, work_item_id, manifest, captured);
    }
    let policy: cockpit_protocol::TaskOutcomeProjectionPolicy =
        serde_json::from_value(policy_value.clone()).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: format!("archived Task Outcome projection policy is invalid: {error}"),
        })?;
    let binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding = serde_json::from_value(
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("archived Task Outcome finish binding is missing or invalid: {error}"),
    })?;
    let contract = &captured.contract.contract;
    let contract_hash = &captured.contract.digest;
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence_bytes = captured
        .verification_evidence_bytes
        .as_deref()
        .ok_or_else(|| ObserverError::State {
            path: evidence_path.clone(),
            message:
                "current-format archived Task Outcome requires its original verification receipt"
                    .into(),
        })?;
    let evidence: serde_json::Value =
        serde_json::from_slice(evidence_bytes).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!("current-format archived verification receipt is invalid: {error}"),
        })?;
    let evidence_envelope: VerificationEvidenceEnvelope = serde_json::from_value(evidence.clone())
        .map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!(
                "current-format archived verification receipt schema is invalid: {error}"
            ),
        })?;
    validate_task_outcome_projection_policy(
        &policy,
        &contract.repository_id,
        work_item_id,
        &policy.contract_digest,
        &policy.source_snapshot_digest,
    )
    .map_err(|message| ObserverError::State {
        path: summary_path.clone(),
        message,
    })?;
    if summary["checkpointRepositorySnapshotDigest"] != policy.source_snapshot_digest.to_string()
        || summary["preflightRepositorySnapshotDigest"] != policy.source_snapshot_digest.to_string()
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "archived Task Outcome projection policy source snapshot differs from its fixed lifecycle facts".into(),
        });
    }
    let evidence_digest =
        cockpit_protocol::digest_json(&evidence).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!(
                "current-format archived verification receipt digest is invalid: {error}"
            ),
        })?;
    let captured_receipt_matches = match evidence_envelope.capture_mode {
        VerificationCaptureMode::DigestOnly => evidence_envelope.receipt.is_none(),
        VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture => {
            evidence_envelope.receipt.as_ref().is_some_and(|receipt| {
                cockpit_protocol::digest_json(receipt).ok().as_ref()
                    == Some(&evidence_envelope.receipt_digest)
            })
        }
        VerificationCaptureMode::LegacyUntyped => {
            evidence_envelope.receipt.as_ref().is_some_and(|receipt| {
                cockpit_protocol::digest_json(receipt).ok().as_ref()
                    == Some(&evidence_envelope.receipt_digest)
            })
        }
    };
    if evidence_envelope.protocol_version != 1
        || evidence_envelope.evidence_schema_version != 2
        || !evidence_envelope.passed
        || evidence_envelope.work_item_id != work_item_id
        || evidence_envelope.repository_id != contract.repository_id
        || evidence_envelope.contract_digest.as_ref() != Some(&policy.contract_digest)
        || evidence_envelope.repository_snapshot_digest != policy.source_snapshot_digest
        || evidence_envelope.runtime_version != policy.producer_runtime_version
        || evidence_envelope.runtime_digest != policy.producer_runtime_digest
        || !captured_receipt_matches
        || outcome["evidenceDigest"] != evidence_digest.to_string()
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "archived Task Outcome projection policy differs from its fixed historical verification evidence or Outcome digest".into(),
        });
    }
    if policy.contract_digest != *contract_hash {
        let evidence_file_digest = Digest::sha256_bytes(evidence_bytes);
        let exact_initial_revalidation_context = match validation_context {
            ArchiveTaskOutcomeValidationContext::OrdinaryRead => false,
            ArchiveTaskOutcomeValidationContext::InitialContractAmendmentRevalidation {
                predecessor_contract_digest,
                current_contract_digest,
                verification_evidence_digest,
            } => {
                predecessor_contract_digest == &policy.contract_digest
                    && current_contract_digest == contract_hash
                    && verification_evidence_digest == &evidence_file_digest
            }
        };
        let recovery = load_recovery_decision(root, work_item_id, None)?;
        if let Some(recovery) = recovery {
            if !archived_outcome_revalidation_receipt_matches(
                &recovery,
                work_item_id,
                &contract.repository_id,
                &policy.contract_digest,
                contract_hash,
                &evidence_file_digest,
            ) {
                return Err(ObserverError::State {
                    path: root
                        .join(".ai/decisions")
                        .join(format!("{work_item_id}.recovery.json")),
                    message: "archived Task Outcome policy does not match the validated Contract amendment predecessor chain".into(),
                });
            }
        } else if !exact_initial_revalidation_context {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/decisions")
                    .join(format!("{work_item_id}.recovery.json")),
                message: "archived Task Outcome Contract differs from its fixed policy without an exact validated revalidation chain".into(),
            });
        }
    }
    let policy_digest =
        cockpit_protocol::digest_json(&policy).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    let report_json_digest = manifest["files"]["taskReportDigest"]
        .as_str()
        .and_then(|value| value.parse::<Digest>().ok());
    let report_markdown_digest = manifest["files"]["taskReportMarkdownDigest"]
        .as_str()
        .and_then(|value| value.parse::<Digest>().ok());
    if binding.schema_version != 1
        || binding.projection_policy_digest != policy_digest
        || report_json_digest.as_ref() != Some(&binding.task_report_json_digest)
        || report_markdown_digest.as_ref() != Some(&binding.task_report_markdown_digest)
        || outcome["taskReportDigest"] != binding.task_report_json_digest.to_string()
        || outcome["taskReportMarkdownDigest"] != binding.task_report_markdown_digest.to_string()
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message:
                "archived Task Outcome policy, finish, Outcome, and manifest digests do not agree"
                    .into(),
        });
    }
    let completed = events
        .iter()
        .rev()
        .find(|event| event.event_type == "completed")
        .ok_or_else(|| ObserverError::State {
            path: events_path.clone(),
            message: "current-format archived Task Outcome has no completion event".into(),
        })?;
    if completed.projection_binding.as_ref() != Some(&binding) {
        return Err(ObserverError::State {
            path: events_path,
            message: "archived completion event does not repeat the finish projection binding"
                .into(),
        });
    }
    let report_path = archive.join(format!("{work_item_id}.task-report.json"));
    let report_bytes =
        captured
            .task_report_json_bytes
            .as_deref()
            .ok_or_else(|| ObserverError::State {
                path: report_path.clone(),
                message: "current-format archived Task Outcome JSON is missing".into(),
            })?;
    if Digest::sha256_bytes(report_bytes) != binding.task_report_json_digest {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "archived Task Outcome JSON bytes differ from the fixed finish binding".into(),
        });
    }
    let report_value: serde_json::Value =
        serde_json::from_slice(report_bytes).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("archived Task Outcome JSON is invalid: {error}"),
        })?;
    let report: TaskOutcomeReport =
        serde_json::from_value(report_value.clone()).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("archived Task Outcome JSON schema is unsupported: {error}"),
        })?;
    let outcome_report: TaskOutcomeReport =
        serde_json::from_value(outcome["taskOutcomeReport"].clone()).map_err(|error| {
            ObserverError::State {
                path: outcome_path.clone(),
                message: format!("archived Outcome Task Outcome copy is invalid: {error}"),
            }
        })?;
    if outcome_report != report {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message:
                "archived Task Outcome JSON differs from the frozen report embedded in Outcome"
                    .into(),
        });
    }
    if report.format != policy.json_format
        || report.schema_version != policy.json_schema_version
        || report.work_item_id != policy.work_item_id
        || report.bindings.repository_id != policy.repository_id
        || report.bindings.work_item_id != policy.work_item_id
        || report.bindings.repository_snapshot_digest.as_ref()
            != Some(&policy.source_snapshot_digest)
    {
        return Err(ObserverError::State {
            path: report_path,
            message: "archived Task Outcome JSON format, schema, or identity differs from its fixed projection policy".into(),
        });
    }
    let canonical_json =
        serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: error.to_string(),
        })?;
    if canonical_json != report_bytes {
        return Err(task_outcome_projection_mismatch(
            &report_path,
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            &canonical_json,
            report_bytes,
        ));
    }
    let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
    let markdown_bytes = captured
        .task_report_markdown_bytes
        .as_deref()
        .ok_or_else(|| ObserverError::State {
            path: markdown_path.clone(),
            message: "current-format archived Task Outcome Markdown is missing".into(),
        })?;
    let actual_markdown_digest = Digest::sha256_bytes(markdown_bytes);
    let markdown_differs_from_finish =
        actual_markdown_digest != binding.task_report_markdown_digest;
    if markdown_differs_from_finish
        && !supersede_receipt.is_some_and(|receipt| {
            supersede_receipt_binds_manifest_bytes(
                receipt,
                work_item_id,
                &captured.repository_id,
                &captured.archive_manifest_bytes,
            )
        })
    {
        return Err(ObserverError::State {
            path: markdown_path.clone(),
            message: "archived Task Outcome Markdown bytes differ from the fixed finish binding"
                .into(),
        });
    }
    if !markdown_differs_from_finish {
        let canonical_markdown = task_outcome_markdown(&report).into_bytes();
        if canonical_markdown != markdown_bytes {
            return Err(task_outcome_projection_mismatch(
                &markdown_path,
                "Markdown",
                &format!(
                    "{}/v{}",
                    policy.markdown_renderer, policy.markdown_renderer_version
                ),
                &canonical_markdown,
                markdown_bytes,
            ));
        }
    }
    Ok(Some(report))
}

fn validate_unfinished_superseded_archive(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    captured: &CapturedArchiveProjection,
) -> Result<(), ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let successor_id = manifest["supersededBy"].as_str().unwrap_or_default();
    if successor_id.trim().is_empty()
        || successor_id == work_item_id
        || manifest["state"] != "superseded"
        || manifest["historicalEvidence"] != true
        || captured.summary["workItemId"] != work_item_id
        || captured.outcome["workItemId"] != work_item_id
        || captured.outcome["state"] != "blocked"
        || captured.outcome["verification"]["status"] == "verified"
        || captured.outcome.get("taskOutcomeReport").is_some()
        || manifest["files"]["taskReportDigest"].is_string()
        || manifest["files"]["taskReportMarkdownDigest"].is_string()
        || captured.task_report_json_bytes.is_some()
        || captured.task_report_markdown_bytes.is_some()
        || captured
            .summary
            .get("lifecycleFacts")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|facts| facts.contains_key("taskOutcomeProjectionFinishBinding"))
    {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "unfinished superseded archive contains completed, missing, or unsupported projection facts".into(),
        });
    }
    let events = &captured.events;
    let predecessor_bindings =
        captured.summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| {
                serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPredecessor>(
                    value.clone(),
                )
                .ok()
                .and_then(|predecessor| predecessor.finish_binding)
            })
            .collect::<Vec<_>>();
    for event in events
        .iter()
        .filter(|event| event.event_type == "completed" || event.projection_binding.is_some())
    {
        if event
            .projection_binding
            .as_ref()
            .is_none_or(|binding| !predecessor_bindings.contains(binding))
        {
            return Err(ObserverError::State {
                path: archive.join(format!("{work_item_id}.events.jsonl")),
                message: "unfinished superseded archive has a completion event without a validated preserved predecessor".into(),
            });
        }
    }
    if captured.contract.contract.repository_id != captured.repository_id
        || captured.contract.contract.work_item_id != work_item_id
        || captured.summary["repositoryId"] != captured.repository_id
    {
        return Err(ObserverError::State {
            path: archive.join(format!("{work_item_id}.contract.json")),
            message: "unfinished superseded archive identity differs from its repository".into(),
        });
    }
    let selected_path = manifest["supersessionDecisionPath"]
        .as_str()
        .ok_or_else(|| ObserverError::State {
            path: manifest_path.clone(),
            message: "unfinished superseded archive has no recovery decision path".into(),
        })?;
    let selected_relative = Path::new(selected_path);
    let selected_name = selected_relative
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let canonical = format!("{work_item_id}.recovery.json");
    let versioned_prefix = format!("{work_item_id}.recovery.");
    if selected_relative.parent() != Some(Path::new(".ai/decisions"))
        || selected_relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
        || (selected_name != canonical
            && !(selected_name.starts_with(&versioned_prefix) && selected_name.ends_with(".json")))
    {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "unfinished superseded archive recovery path is unsafe or foreign".into(),
        });
    }
    let recovery_path = root.join(selected_relative);
    if !is_regular_non_symlink(&recovery_path)? {
        return Err(ObserverError::State {
            path: recovery_path,
            message: "unfinished superseded archive recovery receipt is missing or not regular"
                .into(),
        });
    }
    let recovery_bytes =
        read_governance_bytes(&recovery_path).map_err(|source| ObserverError::Read {
            path: recovery_path.clone(),
            source,
        })?;
    reject_duplicate_json_keys(&recovery_bytes).map_err(|message| ObserverError::State {
        path: recovery_path.clone(),
        message: format!("unfinished superseded recovery JSON is invalid: {message}"),
    })?;
    let recovery_value: serde_json::Value =
        serde_json::from_slice(&recovery_bytes).map_err(|error| ObserverError::State {
            path: recovery_path.clone(),
            message: format!("unfinished superseded recovery JSON is invalid: {error}"),
        })?;
    if selected_name != canonical {
        let digest = cockpit_protocol::digest_json(&recovery_value).map_err(|error| {
            ObserverError::State {
                path: recovery_path.clone(),
                message: error.to_string(),
            }
        })?;
        let expected_name = format!(
            "{versioned_prefix}{}.json",
            digest.to_string().trim_start_matches("sha256:")
        );
        if selected_name != expected_name {
            return Err(ObserverError::State {
                path: recovery_path,
                message:
                    "unfinished superseded recovery filename does not match its content digest"
                        .into(),
            });
        }
    }
    let recovery: RecoveryDecisionReceipt =
        serde_json::from_value(recovery_value).map_err(|error| ObserverError::State {
            path: recovery_path.clone(),
            message: format!("unfinished superseded recovery schema is invalid: {error}"),
        })?;
    let outcome_digest =
        cockpit_protocol::digest_json(&captured.outcome).map_err(|error| ObserverError::State {
            path: archive.join(format!("{work_item_id}.outcome.json")),
            message: error.to_string(),
        })?;
    let summary_digest =
        cockpit_protocol::digest_json(&captured.summary).map_err(|error| ObserverError::State {
            path: archive.join(format!("{work_item_id}.summary.json")),
            message: error.to_string(),
        })?;
    let event_digest = captured.events_bytes.as_deref().map(Digest::sha256_bytes);
    if recovery.schema_version != 1
        || recovery.decision_id != "work-item-recovery"
        || recovery.decision != "supersede"
        || recovery.work_item_id != work_item_id
        || recovery.predecessor_work_item_id != work_item_id
        || recovery.repository_id != captured.repository_id
        || recovery.successor_work_item_id.as_deref() != Some(successor_id)
        || recovery.predecessor_contract_digest != captured.contract.digest
        || recovery.predecessor_summary_digest != summary_digest
        || recovery.predecessor_outcome_digest.as_ref() != Some(&outcome_digest)
        || recovery.predecessor_events_digest != event_digest
        || recovery.actor.trim().is_empty()
        || recovery.authority_source.trim().is_empty()
        || recovery.reason.trim().is_empty()
        || recovery.resume_condition.trim().is_empty()
        || chrono::DateTime::parse_from_rfc3339(&recovery.decided_at).is_err()
    {
        return Err(ObserverError::State {
            path: recovery_path,
            message:
                "unfinished superseded archive does not match its exact recovery decision facts"
                    .into(),
        });
    }
    Ok(())
}

fn archived_outcome_revalidation_receipt_matches(
    receipt: &RecoveryDecisionReceipt,
    work_item_id: &str,
    repository_id: &str,
    predecessor_contract_digest: &Digest,
    current_contract_digest: &Digest,
    verification_evidence_digest: &Digest,
) -> bool {
    receipt.schema_version == 1
        && receipt.decision_id == "work-item-recovery"
        && receipt.decision == "successor"
        && receipt.work_item_id == work_item_id
        && receipt.repository_id == repository_id
        && receipt.predecessor_work_item_id == work_item_id
        && receipt
            .successor_work_item_id
            .as_deref()
            .is_some_and(|successor| successor != work_item_id)
        && receipt.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
        && receipt.predecessor_contract_digest == *predecessor_contract_digest
        && receipt.current_contract_digest.as_ref() == Some(current_contract_digest)
        && receipt.predecessor_verification_evidence_digest.as_ref()
            == Some(verification_evidence_digest)
        && receipt.predecessor_archive_manifest_digest.is_some()
}

#[cfg(test)]
mod archived_outcome_revalidation_binding_tests {
    use super::*;

    fn valid_receipt() -> RecoveryDecisionReceipt {
        RecoveryDecisionReceipt {
            schema_version: 1,
            decision_id: "work-item-recovery".into(),
            decision: "successor".into(),
            work_item_id: "WI-ARCHIVED".into(),
            repository_id: "repo-fixed".into(),
            predecessor_work_item_id: "WI-ARCHIVED".into(),
            predecessor_contract_digest: Digest::sha256_bytes(b"predecessor contract"),
            predecessor_summary_digest: Digest::sha256_bytes(b"summary"),
            predecessor_outcome_digest: Some(Digest::sha256_bytes(b"outcome")),
            predecessor_events_digest: Some(Digest::sha256_bytes(b"events")),
            predecessor_archive_manifest_digest: Some(Digest::sha256_bytes(b"manifest")),
            successor_work_item_id: Some("WI-ARCHIVED-REVALIDATION".into()),
            successor_binding_mode: Some("contract_amendment_revalidation".into()),
            current_contract_digest: Some(Digest::sha256_bytes(b"current contract")),
            predecessor_verification_evidence_digest: Some(Digest::sha256_bytes(b"receipt")),
            predecessor_finalization_contract_digest: None,
            runtime_version: "1.0.1".into(),
            runtime_digest: Digest::sha256_bytes(b"runtime"),
            actor: "human:reviewer".into(),
            authority_source: "reviewed amendment".into(),
            reason: "the archived Contract was reviewed and amended".into(),
            evidence_refs: Vec::new(),
            policy_refs: Vec::new(),
            decided_at: "2026-10-25T12:00:00Z".into(),
            resume_condition: "revalidate through the named successor".into(),
        }
    }

    #[test]
    fn amended_archive_accepts_only_the_exact_predecessor_and_successor_chain() {
        let receipt = valid_receipt();
        let predecessor = Digest::sha256_bytes(b"predecessor contract");
        let current = Digest::sha256_bytes(b"current contract");
        let evidence = Digest::sha256_bytes(b"receipt");
        let matches = |candidate: &RecoveryDecisionReceipt| {
            archived_outcome_revalidation_receipt_matches(
                candidate,
                "WI-ARCHIVED",
                "repo-fixed",
                &predecessor,
                &current,
                &evidence,
            )
        };
        assert!(matches(&receipt));

        let mut wrong_predecessor = receipt.clone();
        wrong_predecessor.predecessor_contract_digest = Digest::sha256_bytes(b"other contract");
        assert!(!matches(&wrong_predecessor));

        let mut foreign_repository = receipt.clone();
        foreign_repository.repository_id = "repo-foreign".into();
        assert!(!matches(&foreign_repository));

        let mut foreign_work_item = receipt.clone();
        foreign_work_item.work_item_id = "WI-FOREIGN".into();
        assert!(!matches(&foreign_work_item));

        let mut wrong_predecessor_identity = receipt.clone();
        wrong_predecessor_identity.predecessor_work_item_id = "WI-FOREIGN".into();
        assert!(!matches(&wrong_predecessor_identity));

        let mut wrong_current_contract = receipt.clone();
        wrong_current_contract.current_contract_digest =
            Some(Digest::sha256_bytes(b"unrelated current contract"));
        assert!(!matches(&wrong_current_contract));

        let mut wrong_evidence = receipt.clone();
        wrong_evidence.predecessor_verification_evidence_digest =
            Some(Digest::sha256_bytes(b"other receipt"));
        assert!(!matches(&wrong_evidence));

        let mut foreign_successor = receipt.clone();
        foreign_successor.successor_work_item_id = Some("WI-ARCHIVED".into());
        assert!(!matches(&foreign_successor));
    }
}

fn validate_task_outcome_projection_predecessors(
    summary: &serde_json::Value,
    summary_path: &Path,
) -> Result<(), ObserverError> {
    let Some(history) = summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"].as_array()
    else {
        if summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"].is_null() {
            return Ok(());
        }
        return Err(ObserverError::State {
            path: summary_path.to_path_buf(),
            message: "Task Outcome predecessor history is not an array".into(),
        });
    };
    for (index, value) in history.iter().enumerate() {
        let predecessor: cockpit_protocol::TaskOutcomeProjectionPredecessor =
            serde_json::from_value(value.clone()).map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!("Task Outcome predecessor {index} is invalid: {error}"),
            })?;
        if predecessor.schema_version != 1 {
            return Err(ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} uses unsupported schema version {}",
                    predecessor.schema_version
                ),
            });
        }
        let json = predecessor.task_report_json_utf8.as_bytes();
        let markdown = predecessor.task_report_markdown_utf8.as_bytes();
        let outcome: serde_json::Value = serde_json::from_str(&predecessor.outcome_json_utf8)
            .map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} has invalid Outcome JSON: {error}"
                ),
            })?;
        let json_digest = Digest::sha256_bytes(json);
        let markdown_digest = Digest::sha256_bytes(markdown);
        if outcome["taskReportDigest"] != json_digest.to_string()
            || outcome["taskReportMarkdownDigest"] != markdown_digest.to_string()
        {
            return Err(ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} raw bytes do not match its original Outcome digests"
                ),
            });
        }
        let report: TaskOutcomeReport =
            serde_json::from_slice(json).map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!("Task Outcome predecessor {index} report is invalid: {error}"),
            })?;
        if predecessor.policy.is_some() != predecessor.finish_binding.is_some() {
            return Err(ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} has an incomplete policy/finish binding"
                ),
            });
        }
        if let (Some(policy), Some(binding)) = (
            predecessor.policy.as_ref(),
            predecessor.finish_binding.as_ref(),
        ) {
            let policy_digest =
                cockpit_protocol::digest_json(policy).map_err(|error| ObserverError::State {
                    path: summary_path.to_path_buf(),
                    message: error.to_string(),
                })?;
            if binding.schema_version != 1
                || binding.projection_policy_digest != policy_digest
                || binding.task_report_json_digest != json_digest
                || binding.task_report_markdown_digest != markdown_digest
                || report.bindings.repository_id != policy.repository_id
                || report.bindings.work_item_id != policy.work_item_id
            {
                return Err(ObserverError::State {
                    path: summary_path.to_path_buf(),
                    message: format!(
                        "Task Outcome predecessor {index} differs from its typed policy or finish binding"
                    ),
                });
            }
        }
    }
    Ok(())
}

fn validate_active_task_outcome_projection_binding(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
    summary: &serde_json::Value,
    outcome: &serde_json::Value,
    events: &[cockpit_protocol::TaskOutcomeEvent],
    current_snapshot_digest: &Digest,
) -> Result<(), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let policy = serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPolicy>(
        summary["taskOutcomeProjectionPolicy"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("active Task Outcome projection policy is missing or invalid: {error}"),
    })?;
    let binding = serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionFinishBinding>(
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("active Task Outcome finish binding is missing or invalid: {error}"),
    })?;
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let contract_digest = contract_digest(&contract_path)?;
    validate_task_outcome_projection_policy(
        &policy,
        &contract.repository_id,
        work_item_id,
        &contract_digest,
        current_snapshot_digest,
    )
    .map_err(|message| ObserverError::State {
        path: summary_path.clone(),
        message,
    })?;
    let policy_digest =
        cockpit_protocol::digest_json(&policy).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    let report_bytes =
        read_governance_bytes(&report_path).map_err(|source| ObserverError::Read {
            path: report_path.clone(),
            source,
        })?;
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let markdown_bytes =
        read_governance_bytes(&markdown_path).map_err(|source| ObserverError::Read {
            path: markdown_path.clone(),
            source,
        })?;
    let completed = events
        .iter()
        .rev()
        .find(|event| event.event_type == "completed")
        .ok_or_else(|| ObserverError::State {
            path: task_outcome_event_path(root, work_item_id, false),
            message: "active Task Outcome has no completion event".into(),
        })?;
    if binding.schema_version != 1
        || binding.projection_policy_digest != policy_digest
        || binding.task_report_json_digest != Digest::sha256_bytes(&report_bytes)
        || binding.task_report_markdown_digest != Digest::sha256_bytes(&markdown_bytes)
        || outcome["taskReportDigest"] != binding.task_report_json_digest.to_string()
        || outcome["taskReportMarkdownDigest"] != binding.task_report_markdown_digest.to_string()
        || completed.projection_binding.as_ref() != Some(&binding)
    {
        return Err(ObserverError::State {
            path: report_path,
            message:
                "active Task Outcome policy, finish, Outcome, event, and report bytes do not agree"
                    .into(),
        });
    }
    let report_value: serde_json::Value =
        serde_json::from_slice(&report_bytes).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("active Task Outcome JSON is invalid: {error}"),
        })?;
    let report: TaskOutcomeReport =
        serde_json::from_value(report_value.clone()).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("active Task Outcome JSON schema is unsupported: {error}"),
        })?;
    let embedded_report: TaskOutcomeReport =
        serde_json::from_value(outcome["taskOutcomeReport"].clone()).map_err(|error| {
            ObserverError::State {
                path: outcome_path.clone(),
                message: format!("active Outcome Task Outcome copy is invalid: {error}"),
            }
        })?;
    if embedded_report != report
        || report.format != policy.json_format
        || report.schema_version != policy.json_schema_version
        || report.work_item_id != work_item_id
        || report.bindings.repository_id != contract.repository_id
        || report.bindings.work_item_id != work_item_id
        || report.bindings.repository_snapshot_digest.as_ref()
            != Some(&policy.source_snapshot_digest)
    {
        return Err(ObserverError::State {
            path: report_path,
            message:
                "active Task Outcome JSON differs from its fixed finish policy or Outcome copy"
                    .into(),
        });
    }
    let canonical_json =
        serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: error.to_string(),
        })?;
    if canonical_json != report_bytes {
        return Err(task_outcome_projection_mismatch(
            &report_path,
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            &canonical_json,
            &report_bytes,
        ));
    }
    let canonical_markdown = task_outcome_markdown(&report).into_bytes();
    if canonical_markdown != markdown_bytes {
        return Err(task_outcome_projection_mismatch(
            &markdown_path,
            "Markdown",
            &format!(
                "{}/v{}",
                policy.markdown_renderer, policy.markdown_renderer_version
            ),
            &canonical_markdown,
            &markdown_bytes,
        ));
    }
    Ok(())
}

fn validate_legacy_archive_git_anchor(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    captured: &CapturedArchiveProjection,
) -> Result<Option<TaskOutcomeReport>, ObserverError> {
    let manifest_path = format!(".ai/work-items/archive/{work_item_id}.archive.json");
    let revisions = git_text(
        root,
        &[
            "log",
            "--reverse",
            "--diff-filter=A",
            "--format=%H",
            "HEAD",
            "--",
            &manifest_path,
        ],
    )
    .filter(|revisions| !revisions.trim().is_empty())
    .ok_or_else(|| ObserverError::State {
        path: root.join(&manifest_path),
        message: "legacy Task Outcome has no fixed archive-introduction revision; preserve the raw report and use a Runtime with a supported adapter".into(),
    })?;
    let revision = revisions.lines().next().ok_or_else(|| ObserverError::State {
        path: root.join(&manifest_path),
        message: "legacy Task Outcome has no fixed archive-introduction revision; preserve the raw report and use a Runtime with a supported adapter".into(),
    })?;
    let mut paths = vec![
        manifest_path.clone(),
        format!(".ai/work-items/archive/{work_item_id}.contract.json"),
        format!(".ai/work-items/archive/{work_item_id}.summary.json"),
        format!(".ai/work-items/archive/{work_item_id}.outcome.json"),
    ];
    for (name, suffix) in [
        ("eventsDigest", "events.jsonl"),
        ("taskReportDigest", "task-report.json"),
        ("taskReportMarkdownDigest", "task-report.md"),
    ] {
        if manifest["files"][name].is_string() {
            paths.push(format!(".ai/work-items/archive/{work_item_id}.{suffix}"));
        }
    }
    let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
    let mut fixed_files = BTreeMap::<String, Vec<u8>>::new();
    for path in paths {
        let committed = git_revision_blob_bytes(root, revision, &path).map_err(|_| ObserverError::State {
            path: root.join(&path),
            message: format!("legacy Task Outcome path {path} is not present at fixed Git revision {revision}"),
        })?;
        let current =
            captured_archive_file_bytes(captured, &path).ok_or_else(|| ObserverError::State {
                path: root.join(&path),
                message: format!(
                    "legacy Task Outcome path {path} was not captured by archive verification"
                ),
            })?;
        if committed != current {
            return Err(ObserverError::State {
                path: root.join(&path),
                message: format!(
                    "legacy Task Outcome bytes differ from fixed Git revision {revision}; preserve the original and use a Runtime with a supported adapter"
                ),
            });
        }
        fixed_files.insert(path, committed);
    }
    let fixed_manifest_bytes = fixed_files
        .get(&manifest_path)
        .expect("fixed manifest path is included");
    let fixed_manifest: serde_json::Value =
        serde_json::from_slice(fixed_manifest_bytes).map_err(|error| ObserverError::State {
            path: root.join(&manifest_path),
            message: format!("fixed legacy archive manifest is invalid: {error}"),
        })?;
    if &fixed_manifest != manifest {
        return Err(ObserverError::State {
            path: root.join(&manifest_path),
            message: format!(
                "legacy Task Outcome manifest differs from fixed Git revision {revision}"
            ),
        });
    }
    if manifest["files"]["taskReportDigest"].is_string() {
        let relative_report_path =
            format!(".ai/work-items/archive/{work_item_id}.task-report.json");
        let report_path = root.join(&relative_report_path);
        let report_bytes = fixed_files
            .get(&relative_report_path)
            .expect("fixed report path is included");
        let report_value: serde_json::Value =
            serde_json::from_slice(report_bytes).map_err(|error| ObserverError::State {
                path: report_path.clone(),
                message: format!("legacy Task Outcome JSON is invalid: {error}"),
            })?;
        let report: TaskOutcomeReport =
            serde_json::from_value(report_value.clone()).map_err(|error| ObserverError::State {
                path: report_path.clone(),
                message: format!("legacy Task Outcome JSON schema is unsupported: {error}"),
            })?;
        if report.format != "ai-cockpit.task-outcome"
            || report.schema_version != 1
            || report.work_item_id != work_item_id
            || report.bindings.work_item_id != work_item_id
            || report.bindings.repository_id != captured.repository_id
        {
            return Err(ObserverError::State {
                path: report_path,
                message: "legacy Task Outcome JSON format, schema, or identity is unsupported"
                    .into(),
            });
        }
        let canonical_json =
            serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
                path: report_path.clone(),
                message: error.to_string(),
            })?;
        if canonical_json.as_slice() != report_bytes.as_slice() {
            return Err(task_outcome_projection_mismatch(
                &report_path,
                "JSON",
                "ai-cockpit.task-outcome/schema-v1",
                &canonical_json,
                report_bytes,
            ));
        }
        let relative_outcome_path = format!(".ai/work-items/archive/{work_item_id}.outcome.json");
        let outcome: serde_json::Value = serde_json::from_slice(
            fixed_files
                .get(&relative_outcome_path)
                .expect("fixed Outcome path is included"),
        )
        .map_err(|error| ObserverError::State {
            path: root.join(&relative_outcome_path),
            message: format!("fixed legacy Outcome JSON is invalid: {error}"),
        })?;
        let relative_summary_path = format!(".ai/work-items/archive/{work_item_id}.summary.json");
        let summary: serde_json::Value = serde_json::from_slice(
            fixed_files
                .get(&relative_summary_path)
                .expect("fixed Summary path is included"),
        )
        .map_err(|error| ObserverError::State {
            path: root.join(&relative_summary_path),
            message: format!("fixed legacy Summary JSON is invalid: {error}"),
        })?;
        let fixed_verification = fixed_legacy_verification_receipt(
            root,
            revision,
            work_item_id,
            &evidence_path,
            &report,
            &read_legacy_archive_verification_binding(
                root,
                work_item_id,
                &evidence_path,
                &report,
                &outcome,
                &summary,
                &captured.repository_id,
            )?,
            &captured.repository_id,
        )?;
        let current = captured
            .verification_evidence_bytes
            .as_deref()
            .ok_or_else(|| ObserverError::State {
                path: root.join(&evidence_path),
                message: "legacy Task Outcome verification receipt was not captured by archive verification".into(),
            })?;
        if current != fixed_verification {
            return Err(ObserverError::State {
                path: root.join(&evidence_path),
                message: "legacy Task Outcome verification receipt differs from the unique fixed receipt bound by its archived report".into(),
            });
        }
        let verification: VerificationEvidenceEnvelope =
            serde_json::from_slice(&fixed_verification).map_err(|error| ObserverError::State {
                path: root.join(&evidence_path),
                message: format!("fixed legacy verification receipt is invalid: {error}"),
            })?;
        if manifest["files"]["taskReportMarkdownDigest"].is_string() {
            let relative_markdown_path =
                format!(".ai/work-items/archive/{work_item_id}.task-report.md");
            let markdown_path = root.join(&relative_markdown_path);
            let markdown_bytes = fixed_files
                .get(&relative_markdown_path)
                .expect("fixed Markdown path is included");
            let canonical_markdown =
                task_outcome_markdown_legacy_for_runtime(&report, &verification.runtime_version)
                    .map_err(|message| ObserverError::State {
                        path: report_path.clone(),
                        message,
                    })?
                    .into_bytes();
            if canonical_markdown.as_slice() != markdown_bytes.as_slice() {
                return Err(task_outcome_projection_mismatch(
                    &markdown_path,
                    "Markdown",
                    "ai-cockpit.task-outcome-markdown/v1",
                    &canonical_markdown,
                    markdown_bytes,
                ));
            }
        }
        return Ok(Some(report));
    } else if manifest["files"]["taskReportMarkdownDigest"].is_string() {
        return Err(ObserverError::State {
            path: root.join(format!(
                ".ai/work-items/archive/{work_item_id}.task-report.md"
            )),
            message: "legacy Task Outcome Markdown has no bound canonical JSON source".into(),
        });
    }
    Ok(None)
}

fn captured_archive_file_bytes<'a>(
    captured: &'a CapturedArchiveProjection,
    path: &str,
) -> Option<&'a [u8]> {
    if path.ends_with(".archive.json") {
        Some(&captured.archive_manifest_bytes)
    } else if path.ends_with(".contract.json") {
        Some(&captured.contract_bytes)
    } else if path.ends_with(".summary.json") {
        Some(&captured.summary_bytes)
    } else if path.ends_with(".outcome.json") {
        Some(&captured.outcome_bytes)
    } else if path.ends_with(".events.jsonl") {
        captured.events_bytes.as_deref()
    } else if path.ends_with(".task-report.json") {
        captured.task_report_json_bytes.as_deref()
    } else if path.ends_with(".task-report.md") {
        captured.task_report_markdown_bytes.as_deref()
    } else {
        None
    }
}

struct LegacyArchiveVerificationBinding {
    evidence_digest: Digest,
    contract_digest: Digest,
}

fn read_legacy_archive_verification_binding(
    root: &Path,
    work_item_id: &str,
    evidence_path: &str,
    report: &TaskOutcomeReport,
    outcome: &serde_json::Value,
    summary: &serde_json::Value,
    expected_repository_id: &str,
) -> Result<LegacyArchiveVerificationBinding, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let evidence_digest: Digest = serde_json::from_value(outcome["evidenceDigest"].clone())
        .map_err(|error| ObserverError::State {
            path: outcome_path.clone(),
            message: format!(
                "fixed legacy Outcome has no valid verification evidence digest: {error}"
            ),
        })?;
    let contract_digest: Digest =
        serde_json::from_value(summary["preflightContractDigest"].clone()).map_err(|error| {
            ObserverError::State {
                path: summary_path.clone(),
                message: format!(
                    "fixed legacy Summary has no valid preflight Contract digest: {error}"
                ),
            }
        })?;
    let source_snapshot: Digest = serde_json::from_value(
        summary["preflightRepositorySnapshotDigest"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("fixed legacy Summary has no valid preflight source digest: {error}"),
    })?;
    let outcome_refs = outcome["evidenceRefs"].as_array();
    if outcome["workItemId"].as_str() != Some(work_item_id)
        || outcome["repositoryId"].as_str() != Some(expected_repository_id)
        || !outcome_refs.is_some_and(|refs| {
            refs.iter()
                .any(|reference| reference.as_str() == Some(evidence_path))
        })
        || summary["workItemId"].as_str() != Some(work_item_id)
        || summary["repositoryId"].as_str() != Some(expected_repository_id)
        || report.bindings.repository_snapshot_digest.as_ref() != Some(&source_snapshot)
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "fixed legacy Outcome/Summary identity or source binding does not match the archived report".into(),
        });
    }
    Ok(LegacyArchiveVerificationBinding {
        evidence_digest,
        contract_digest,
    })
}

fn fixed_legacy_verification_receipt(
    root: &Path,
    archive_revision: &str,
    work_item_id: &str,
    evidence_path: &str,
    report: &TaskOutcomeReport,
    binding: &LegacyArchiveVerificationBinding,
    expected_repository_id: &str,
) -> Result<Vec<u8>, ObserverError> {
    let path = root.join(evidence_path);
    let expected_snapshot = report.bindings.repository_snapshot_digest.as_ref();
    if report.bindings.repository_id != expected_repository_id
        || report.bindings.work_item_id != work_item_id
        || report.work_item_id != work_item_id
        || expected_snapshot.is_none()
        || !report
            .bindings
            .evidence_refs
            .iter()
            .any(|reference| reference == evidence_path)
    {
        return Err(ObserverError::State {
            path,
            message: "legacy Task Outcome report does not bind its fixed verification receipt and source snapshot".into(),
        });
    }
    if git_text(
        root,
        &["merge-base", "--is-ancestor", archive_revision, "HEAD"],
    )
    .is_none()
    {
        return Err(ObserverError::State {
            path,
            message: "legacy Task Outcome archive-introduction revision is not an ancestor of the current Git history".into(),
        });
    }
    let mut revisions = vec![archive_revision.to_owned()];
    if let Some(descendants) = git_text(
        root,
        &[
            "log",
            "--reverse",
            "--format=%H",
            &format!("{archive_revision}..HEAD"),
            "--",
            evidence_path,
        ],
    ) {
        revisions.extend(
            descendants
                .lines()
                .filter(|revision| !revision.is_empty())
                .map(str::to_owned),
        );
    }

    let mut candidates = Vec::<(String, Vec<u8>)>::new();
    for revision in revisions {
        let Ok(bytes) = git_revision_blob_bytes(root, &revision, evidence_path) else {
            continue;
        };
        if !legacy_verification_receipt_matches_report(
            &bytes,
            work_item_id,
            expected_repository_id,
            expected_snapshot.expect("checked above"),
            &binding.evidence_digest,
            &binding.contract_digest,
        ) {
            continue;
        }
        if !candidates
            .iter()
            .any(|(_, existing)| existing.as_slice() == bytes.as_slice())
        {
            candidates.push((revision, bytes));
        }
    }
    if candidates.len() != 1 {
        return Err(ObserverError::State {
            path,
            message: format!(
                "legacy Task Outcome report has {} fixed Git verification receipts matching its source identity; preserve the report and use a Runtime with a supported adapter",
                candidates.len()
            ),
        });
    }
    Ok(candidates.remove(0).1)
}

fn legacy_verification_receipt_matches_report(
    bytes: &[u8],
    work_item_id: &str,
    repository_id: &str,
    source_snapshot_digest: &Digest,
    evidence_digest: &Digest,
    contract_digest: &Digest,
) -> bool {
    if reject_duplicate_json_keys(bytes).is_err() {
        return false;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return false;
    };
    let Ok(evidence) = serde_json::from_value::<VerificationEvidenceEnvelope>(value.clone()) else {
        return false;
    };
    let Some(raw_receipt) = value.get("receipt") else {
        return false;
    };
    let Ok(receipt) =
        serde_json::from_value::<cockpit_verification::VerificationReceipt>(raw_receipt.clone())
    else {
        return false;
    };
    cockpit_protocol::digest_json(&value).ok().as_ref() == Some(evidence_digest)
        && evidence.contract_digest.as_ref() == Some(contract_digest)
        && evidence.protocol_version == 1
        && evidence.evidence_schema_version == 2
        && evidence.work_item_id == work_item_id
        && evidence.repository_id == repository_id
        && evidence.repository_snapshot_digest == *source_snapshot_digest
        && evidence.passed
        && !evidence.runtime_version.trim().is_empty()
        && matches!(
            evidence.capture_mode,
            VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture
        )
        && cockpit_protocol::digest_json(raw_receipt).ok().as_ref()
            == Some(&evidence.receipt_digest)
        && receipt.passed
        && receipt.work_item_id.as_deref() == Some(work_item_id)
        && receipt.repository_id.as_deref() == Some(repository_id)
        && receipt.runtime_version.as_deref() == Some(evidence.runtime_version.as_str())
        && receipt.runtime_digest.as_deref() == Some(evidence.runtime_digest.to_string().as_str())
}

fn git_revision_blob_bytes(
    root: &Path,
    revision: &str,
    repository_path: &str,
) -> Result<Vec<u8>, ObserverError> {
    let object = format!("{revision}:{repository_path}");
    let output = cockpit_git::observation_command()
        .arg("-C")
        .arg(root)
        .args(["show", "--no-ext-diff", "--no-textconv"])
        .arg(&object)
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.join(repository_path),
            source,
        })?;
    if !output.status.success() {
        return Err(ObserverError::State {
            path: root.join(repository_path),
            message: format!("fixed Git object {object} is unavailable"),
        });
    }
    Ok(output.stdout)
}

fn validate_historical_archive_manifest_binding(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    evidence_bytes: Option<&[u8]>,
    archived_contract_digest: &Digest,
    expected_repository_id: &str,
) -> Result<(), ObserverError> {
    let Some(historical) = manifest.get("historicalEvidence") else {
        if manifest.get("archiveRoute").is_some() {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/work-items/archive")
                    .join(format!("{work_item_id}.archive.json")),
                message: "historical archive route is missing its evidence binding".into(),
            });
        }
        return Ok(());
    };
    if historical.as_bool() == Some(true) {
        if manifest.get("archiveRoute").is_some() {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/work-items/archive")
                    .join(format!("{work_item_id}.archive.json")),
                message: "legacy historical marker cannot carry a compatibility route".into(),
            });
        }
        return Ok(());
    }
    if manifest["archiveRoute"] != serde_json::json!("historical_evidence_compatibility") {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
            message: "historical evidence binding has an unknown archive route".into(),
        });
    }
    let binding = historical.as_object().ok_or_else(|| ObserverError::State {
        path: root
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json")),
        message: "historical evidence binding must be an object".into(),
    })?;
    let expected_path = format!(".ai/evidence/{work_item_id}.verification.json");
    if binding.get("path").and_then(serde_json::Value::as_str) != Some(expected_path.as_str()) {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
            message: "historical evidence path is not bound to the Work Item".into(),
        });
    }
    let evidence_path = root.join(&expected_path);
    if !is_regular_non_symlink(&evidence_path)? {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "historical verification evidence must remain a regular file".into(),
        });
    }
    let evidence_bytes = evidence_bytes.ok_or_else(|| ObserverError::State {
        path: evidence_path.clone(),
        message: "historical verification evidence was not captured by archive verification".into(),
    })?;
    let actual_file_digest = Digest::sha256_bytes(evidence_bytes).to_string();
    if binding
        .get("fileDigest")
        .and_then(serde_json::Value::as_str)
        != Some(actual_file_digest.as_str())
    {
        return Err(ObserverError::State {
            path: evidence_path.clone(),
            message: "historical verification evidence file digest does not match manifest".into(),
        });
    }
    let evidence: VerificationEvidenceEnvelope =
        serde_json::from_slice(evidence_bytes).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!("historical verification evidence is invalid: {error}"),
        })?;
    let archived_contract_digest = archived_contract_digest.to_string();
    let envelope_matches = binding.get("schemaVersion") == Some(&serde_json::json!(1))
        && binding.get("evidenceSchemaVersion")
            == Some(&serde_json::json!(evidence.evidence_schema_version))
        && binding.get("protocolVersion") == Some(&serde_json::json!(evidence.protocol_version))
        && binding.get("workItemId") == Some(&serde_json::json!(work_item_id))
        && binding.get("repositoryId") == Some(&serde_json::json!(expected_repository_id))
        && binding.get("contractDigest") == Some(&serde_json::json!(archived_contract_digest))
        && binding.get("repositorySnapshotDigest")
            == Some(&serde_json::json!(evidence.repository_snapshot_digest))
        && binding.get("runtimeVersion") == Some(&serde_json::json!(evidence.runtime_version))
        && binding.get("runtimeDigest") == Some(&serde_json::json!(evidence.runtime_digest))
        && binding.get("receiptDigest") == Some(&serde_json::json!(evidence.receipt_digest));
    if !envelope_matches
        || evidence.protocol_version != 1
        || evidence.evidence_schema_version != 2
        || evidence.work_item_id != work_item_id
        || evidence.repository_id != expected_repository_id
        || !evidence.passed
        || matches!(
            evidence.capture_mode,
            VerificationCaptureMode::LegacyUntyped
        )
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "historical evidence binding does not match its typed receipt".into(),
        });
    }
    Ok(())
}

fn validate_recovery_archive_manifest_binding(
    root: &Path,
    work_item_id: &str,
    receipt: &RecoveryDecisionReceipt,
) -> Result<(), ObserverError> {
    let contract_amendment_revalidation =
        receipt.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation");
    if receipt.decision != "supersede" && !contract_amendment_revalidation {
        return Err(recovery_decision_error(
            root.join(".ai/decisions"),
            "archive_manifest_binding_invalid",
            "predecessorArchiveManifestDigest is only valid for supersede or contract amendment revalidation decisions",
        ));
    }
    let Some(expected) = receipt.predecessor_archive_manifest_digest.as_ref() else {
        return Ok(());
    };
    let path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    if !is_regular_non_symlink(&path)? {
        return Err(recovery_decision_error(
            path,
            "archive_manifest_binding_invalid",
            "predecessor archive manifest must be a regular non-symlink file",
        ));
    }
    let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    if Digest::sha256_bytes(&bytes) != *expected {
        return Err(recovery_decision_error(
            path,
            "archive_manifest_digest_mismatch",
            "predecessor archive manifest bytes do not match the recovery binding",
        ));
    }
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        recovery_decision_error(
            path.clone(),
            "archive_manifest_binding_invalid",
            format!("predecessor archive manifest is not valid JSON: {error}"),
        )
    })?;
    if manifest["workItemId"] != serde_json::Value::String(work_item_id.into())
        || !matches!(manifest["state"].as_str(), Some("archived" | "superseded"))
    {
        return Err(recovery_decision_error(
            path,
            "archive_manifest_binding_invalid",
            "predecessor archive manifest identity or state is invalid",
        ));
    }
    Ok(())
}

fn verify_historical_supersede_manifest(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    receipt: &RecoveryDecisionReceipt,
) -> Result<Option<QuarantinedArchiveArtifact>, ObserverError> {
    verify_historical_supersede_manifest_with_report(root, work_item_id, manifest, receipt)
        .map(|verified| verified.markdown_digest_mismatch)
}

fn verify_historical_supersede_manifest_with_report(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    receipt: &RecoveryDecisionReceipt,
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    validate_recovery_archive_manifest_binding(root, work_item_id, receipt)?;
    verify_archive_manifest_with_report_options(root, work_item_id, manifest, Some(receipt))
}

pub fn outcome_v2(root: &Path, work_item_id: &str) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal(root, work_item_id, None)
}

pub fn outcome_v2_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal(root, work_item_id, Some(runtime))
}

fn outcome_state_name(state: &OutcomeState) -> &'static str {
    match state {
        OutcomeState::Verified => "verified",
        OutcomeState::Partial => "partial",
        OutcomeState::NotReady => "not_ready",
        OutcomeState::Unknown => "unknown",
    }
}

fn report_claim(text: impl Into<String>, evidence_refs: &[String]) -> OutcomeClaim {
    let evidence_refs = evidence_refs.to_vec();
    OutcomeClaim {
        text: text.into(),
        inference: evidence_refs.is_empty(),
        evidence_refs,
    }
}

fn release_projection_from_summary(
    root: &Path,
    summary: Option<&serde_json::Value>,
) -> Option<OutcomeReleaseProjection> {
    let summary = summary?;
    let value = summary
        .get("release")
        .or_else(|| summary.get("releaseProjection"))
        .or_else(|| summary.get("releaseEvidence"))?;
    let object = value.as_object()?;
    let text = |key: &str| {
        object
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let evidence_refs = object
        .get("evidenceRefs")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let evidence_bound = evidence_refs.iter().any(|reference| {
        (reference.starts_with(".ai/") && root.join(reference).is_file())
            || reference.starts_with("https://")
    });
    let projection = OutcomeReleaseProjection {
        version: text("version").or_else(|| text("releaseVersion")),
        release_link: text("releaseLink").or_else(|| text("releaseUrl")),
        install_acceptance: text("installAcceptance"),
        upgrade_acceptance: text("upgradeAcceptance"),
        cleanup_status: text("cleanupStatus"),
        evidence_refs,
    };
    if !evidence_bound
        || (projection.version.is_none()
            && projection.release_link.is_none()
            && projection.install_acceptance.is_none()
            && projection.upgrade_acceptance.is_none()
            && projection.cleanup_status.is_none())
    {
        None
    } else {
        Some(projection)
    }
}

fn repository_relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn archived_work_item_reference(work_item_id: &str, value: &str) -> String {
    value.replace(
        &format!(".ai/work-items/active/{work_item_id}"),
        &format!(".ai/work-items/archive/{work_item_id}"),
    )
}

fn normalize_archived_task_report_value(value: &mut serde_json::Value, work_item_id: &str) {
    match value {
        serde_json::Value::Object(object) => {
            for (key, child) in object.iter_mut() {
                match key.as_str() {
                    "evidenceRefs" => {
                        if let serde_json::Value::Array(items) = child {
                            for item in items {
                                if let serde_json::Value::String(reference) = item {
                                    *reference =
                                        archived_work_item_reference(work_item_id, reference);
                                }
                            }
                        }
                    }
                    "text" => {
                        if let serde_json::Value::String(text) = child {
                            *text = archived_work_item_reference(work_item_id, text);
                        }
                    }
                    _ => normalize_archived_task_report_value(child, work_item_id),
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                normalize_archived_task_report_value(item, work_item_id);
            }
        }
        _ => {}
    }
}

fn normalize_archived_summary_value(value: &mut serde_json::Value, work_item_id: &str) {
    let Some(changed_paths) = value
        .get_mut("changedPaths")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    for path in changed_paths {
        if let serde_json::Value::String(path) = path {
            *path = archived_work_item_reference(work_item_id, path);
        }
    }
}

fn normalize_archived_events_bytes(
    bytes: &[u8],
    work_item_id: &str,
) -> Result<Vec<u8>, ObserverError> {
    let mut normalized = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        let (content, newline) = if line.last().is_some_and(|byte| *byte == b'\n') {
            (&line[..line.len() - 1], b'\n')
        } else {
            (line, 0)
        };
        if content.is_empty() {
            normalized.extend_from_slice(line);
            continue;
        }
        let mut value: serde_json::Value =
            serde_json::from_slice(content).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/active"),
                message: format!("invalid Task Outcome event while archiving: {error}"),
            })?;
        normalize_archived_task_report_value(&mut value, work_item_id);
        let encoded = serde_json::to_vec(&value).map_err(|error| ObserverError::State {
            path: PathBuf::from(".ai/work-items/archive"),
            message: format!("serialize Task Outcome event while archiving: {error}"),
        })?;
        normalized.extend_from_slice(&encoded);
        if newline != 0 {
            normalized.push(newline);
        }
    }
    Ok(normalized)
}

fn normalized_archive_artifact_bytes(
    suffix: &str,
    bytes: &[u8],
    work_item_id: &str,
) -> Result<Vec<u8>, ObserverError> {
    let active_reference = format!(".ai/work-items/active/{work_item_id}");
    if !String::from_utf8_lossy(bytes).contains(&active_reference) {
        return Ok(bytes.to_vec());
    }
    match suffix {
        "outcome.json" => {
            let mut value: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
                    path: PathBuf::from(".ai/work-items/active"),
                    message: format!("invalid Outcome while archiving: {error}"),
                })?;
            if let Some(report) = value.get_mut("taskOutcomeReport") {
                normalize_archived_task_report_value(report, work_item_id);
            }
            serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/archive"),
                message: format!("serialize Outcome while archiving: {error}"),
            })
        }
        "task-report.json" => {
            let mut value: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
                    path: PathBuf::from(".ai/work-items/active"),
                    message: format!("invalid Task Outcome report while archiving: {error}"),
                })?;
            normalize_archived_task_report_value(&mut value, work_item_id);
            serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/archive"),
                message: format!("serialize Task Outcome report while archiving: {error}"),
            })
        }
        "summary.json" => {
            let mut value: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
                    path: PathBuf::from(".ai/work-items/active"),
                    message: format!("invalid Summary while archiving: {error}"),
                })?;
            normalize_archived_summary_value(&mut value, work_item_id);
            serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/archive"),
                message: format!("serialize Summary while archiving: {error}"),
            })
        }
        "events.jsonl" => normalize_archived_events_bytes(bytes, work_item_id),
        "task-report.md" => String::from_utf8(bytes.to_vec())
            .map(|text| archived_work_item_reference(work_item_id, &text).into_bytes())
            .map_err(|error| ObserverError::State {
                path: PathBuf::from(".ai/work-items/active"),
                message: format!("invalid Task Outcome Markdown while archiving: {error}"),
            }),
        _ => Ok(bytes.to_vec()),
    }
}

fn resolve_archived_task_report_references(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    require_existing_file: bool,
    report: &mut TaskOutcomeReport,
) -> Result<(), ObserverError> {
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let archived_paths = manifest["files"]
        .as_object()
        .into_iter()
        .flat_map(|files| files.values())
        .filter_map(serde_json::Value::as_str)
        .filter(|value| value.starts_with(".ai/work-items/archive/"))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    let active_prefix = format!(".ai/work-items/active/{work_item_id}.");
    let archive_prefix = format!(".ai/work-items/archive/{work_item_id}.");

    fn resolve_path(
        path: &str,
        root: &Path,
        manifest_path: &Path,
        active_prefix: &str,
        archive_prefix: &str,
        archived_paths: &BTreeSet<String>,
        require_existing_file: bool,
    ) -> Result<String, ObserverError> {
        let Some(suffix) = path.strip_prefix(active_prefix) else {
            return Ok(path.to_owned());
        };
        let resolved = format!("{archive_prefix}{suffix}");
        if suffix.is_empty()
            || suffix.contains('/')
            || !archived_paths.contains(&resolved)
            || (require_existing_file && !root.join(&resolved).is_file())
        {
            return Err(ObserverError::State {
                path: manifest_path.into(),
                message: "archived Task Outcome reference does not resolve through the bound archive manifest".into(),
            });
        }
        Ok(resolved)
    }

    fn visit(
        value: &mut serde_json::Value,
        root: &Path,
        manifest_path: &Path,
        active_prefix: &str,
        archive_prefix: &str,
        archived_paths: &BTreeSet<String>,
        require_existing_file: bool,
    ) -> Result<(), ObserverError> {
        match value {
            serde_json::Value::Object(object) => {
                for (key, child) in object.iter_mut() {
                    if key == "evidenceRefs" {
                        if let Some(references) = child.as_array_mut() {
                            for reference in references {
                                if let Some(path) = reference.as_str() {
                                    *reference = serde_json::Value::String(resolve_path(
                                        path,
                                        root,
                                        manifest_path,
                                        active_prefix,
                                        archive_prefix,
                                        archived_paths,
                                        require_existing_file,
                                    )?);
                                }
                            }
                        }
                    } else if key == "text"
                        && let Some(text) = child.as_str()
                        && let Some(path) = text.strip_prefix("Changed path: ")
                    {
                        let resolved = resolve_path(
                            path,
                            root,
                            manifest_path,
                            active_prefix,
                            archive_prefix,
                            archived_paths,
                            require_existing_file,
                        )?;
                        *child = serde_json::Value::String(format!("Changed path: {resolved}"));
                    } else {
                        visit(
                            child,
                            root,
                            manifest_path,
                            active_prefix,
                            archive_prefix,
                            archived_paths,
                            require_existing_file,
                        )?;
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    visit(
                        item,
                        root,
                        manifest_path,
                        active_prefix,
                        archive_prefix,
                        archived_paths,
                        require_existing_file,
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    let mut value = serde_json::to_value(&*report).map_err(|error| ObserverError::State {
        path: manifest_path.clone(),
        message: format!("archived Task Outcome report cannot be resolved: {error}"),
    })?;
    visit(
        &mut value,
        root,
        &manifest_path,
        &active_prefix,
        &archive_prefix,
        &archived_paths,
        require_existing_file,
    )?;
    *report = serde_json::from_value(value).map_err(|error| ObserverError::State {
        path: manifest_path,
        message: format!("resolved archived Task Outcome report is invalid: {error}"),
    })?;
    Ok(())
}

fn persist_blocked_lifecycle_outcome(
    root: &Path,
    work_item_id: &str,
    error: &ObserverError,
) -> Result<(), ObserverError> {
    if validate_work_item_id(work_item_id).is_err() {
        return Ok(());
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&contract_path)? {
        return Ok(());
    }
    let contract = read_contract(&contract_path)?;
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let mut summary = if is_regular_non_symlink(&summary_path)? {
        Some(read_json(&summary_path)?)
    } else {
        None
    };
    if summary
        .as_ref()
        .and_then(|value| value["state"].as_str())
        .is_some_and(|state| matches!(state, "finish_ready" | "archived" | "closed"))
    {
        return Ok(());
    }
    let (failed_gate, recovery_condition) = lifecycle_failure_metadata(error);
    let evidence_ref = format!(".ai/evidence/{work_item_id}.verification.json");
    let snapshot = cockpit_git::GitRepository::discover(&root)
        .ok()
        .and_then(|git| git.snapshot().ok());
    let snapshot_digest = snapshot
        .as_ref()
        .and_then(|value| snapshot_digest(value).ok());
    let unknowns = vec!["lifecycle_gate_failed".to_string()];
    let usage_cutoff = usage::now_nanos();
    let task_report = task_outcome_report(TaskOutcomeReportInput {
        root: &root,
        contract_path: &contract_path,
        contract: &contract,
        summary: summary.as_ref(),
        snapshot_digest,
        state: OutcomeState::Unknown,
        decision_state: DecisionState::Red,
        summary_text: "A lifecycle gate failed; completion is not claimed and the Work Item remains recoverable.",
        unknowns: &unknowns,
        evidence_ref: &evidence_ref,
        failed_gate_override: Some(&failed_gate),
        recovery_condition_override: Some(&recovery_condition),
        historical: false,
        usage_cutoff: Some(&usage_cutoff),
        closed_usage_validation: None,
    })?;
    append_task_outcome_recovery_event(
        &root,
        &contract,
        &failed_gate,
        &recovery_condition,
        if root.join(&evidence_ref).is_file() {
            vec![evidence_ref.clone()]
        } else {
            Vec::new()
        },
    )?;
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    if !fs::symlink_metadata(&outcome_path).is_ok_and(|metadata| metadata.file_type().is_symlink())
    {
        let outcome_v2 = OutcomeV2 {
            schema_version: 2,
            repository_id: contract.repository_id.clone(),
            work_item_id: work_item_id.into(),
            state: OutcomeState::Unknown,
            decision_state: Some(DecisionState::Red),
            summary: "A lifecycle gate failed; completion is not claimed and the Work Item remains recoverable.".into(),
            acceptance_results: contract.acceptance_criteria.clone(),
            unknowns,
            evidence_refs: if root.join(&evidence_ref).is_file() {
                vec![evidence_ref.clone()]
            } else {
                Vec::new()
            },
            human_benefit_report: HumanBenefitReport {
                state: OutcomeState::Unknown,
                user_visible_changes: Vec::new(),
                affected_users: Vec::new(),
                unknowns: vec!["user_visible_benefit_not_declared".into()],
                evidence_refs: Vec::new(),
            },
            task_outcome_report: Some(task_report),
            failed_gate: Some(failed_gate.clone()),
            historical_status: None,
            recovery_condition: Some(recovery_condition.clone()),
            recovery_decision: None,
            governance_reasons: Vec::new(),
            finalization: None,
        };
        let mut value =
            serde_json::to_value(outcome_v2).map_err(|serialization| ObserverError::State {
                path: outcome_path.clone(),
                message: serialization.to_string(),
            })?;
        value["protocolVersion"] = serde_json::json!(1);
        value["workItemId"] = serde_json::json!(work_item_id);
        value["state"] = serde_json::json!("blocked");
        value["verification"] = serde_json::json!({
            "status": "blocked",
            "required": true,
            "evidencePath": evidence_ref,
        });
        atomic_json(&outcome_path, &value)?;
    }
    if let Some(summary) = summary.as_mut() {
        summary["outcomeState"] = "blocked".into();
        summary["failedGate"] = failed_gate.into();
        summary["recoveryCondition"] = recovery_condition.into();
        summary["updatedAt"] = now().into();
        atomic_json(&summary_path, summary)?;
    }
    Ok(())
}

fn lifecycle_failure_metadata(error: &ObserverError) -> (String, String) {
    let message = match error {
        ObserverError::State { message, .. } => message.as_str(),
        _ => "",
    };
    if matches!(
        message,
        "finish requires a recorded verification receipt"
            | "verification receipt is not a passed receipt for this work item"
            | "verification receipt is stale for the current repository snapshot"
            | "verification evidence is not a valid current receipt"
            | "finish requires a green preflight result for the current repository snapshot"
    ) || message.starts_with("verification evidence")
    {
        (
            "finish.verification".into(),
            "Record valid current verification evidence, rerun preflight, and retry finish.".into(),
        )
    } else if matches!(
        message,
        "finish requires a green preflight result after verification"
    ) {
        (
            "finish.preflight".into(),
            "Record a fresh non-red preflight result, then retry finish.".into(),
        )
    } else if message.starts_with("Contract/Summary governance controls are blocked:") {
        (
            "finish.governance".into(),
            "Repair the Contract or governance projection, rerun preflight, and retry finish."
                .into(),
        )
    } else if message.starts_with("finish requires a") && message.contains("finalization plan") {
        (
            "finish.finalization".into(),
            "Inspect the finalization plan and resource facts, then retry finish only under the Runtime rules."
                .into(),
        )
    } else {
        (
            "finish.lifecycle".into(),
            "Restore the required lifecycle state and retry finish after fresh checks.".into(),
        )
    }
}

pub(crate) fn new_task_outcome_projection_policy(
    repository_id: &str,
    work_item_id: &str,
    contract_digest: Digest,
    source_snapshot_digest: Digest,
    producer_runtime_version: &str,
    producer_runtime_digest: Digest,
) -> cockpit_protocol::TaskOutcomeProjectionPolicy {
    cockpit_protocol::TaskOutcomeProjectionPolicy {
        schema_version: cockpit_protocol::TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION,
        repository_id: repository_id.into(),
        work_item_id: work_item_id.into(),
        contract_digest,
        source_snapshot_digest,
        producer_runtime_version: producer_runtime_version.into(),
        producer_runtime_digest,
        json_format: cockpit_protocol::TASK_OUTCOME_JSON_FORMAT.into(),
        json_schema_version: cockpit_protocol::TASK_OUTCOME_JSON_SCHEMA_VERSION,
        markdown_renderer: cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER.into(),
        markdown_renderer_version: cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER_VERSION,
    }
}

pub(crate) fn validate_task_outcome_projection_policy(
    policy: &cockpit_protocol::TaskOutcomeProjectionPolicy,
    repository_id: &str,
    work_item_id: &str,
    contract_digest: &Digest,
    source_snapshot_digest: &Digest,
) -> Result<(), String> {
    if policy.schema_version != cockpit_protocol::TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION {
        return Err(format!(
            "unsupported Task Outcome projection policy schema version {}; preserve the original report and use a Runtime with an explicit adapter",
            policy.schema_version
        ));
    }
    if policy.markdown_renderer != cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER
        || policy.markdown_renderer_version
            != cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER_VERSION
    {
        return Err(format!(
            "unsupported Task Outcome Markdown renderer (identifier redacted), version {}; preserve the original report and use a Runtime with an explicit adapter",
            policy.markdown_renderer_version
        ));
    }
    if policy.json_format != cockpit_protocol::TASK_OUTCOME_JSON_FORMAT
        || policy.json_schema_version != cockpit_protocol::TASK_OUTCOME_JSON_SCHEMA_VERSION
    {
        return Err(format!(
            "unsupported Task Outcome JSON projection (format identifier redacted), schema version {}; preserve the original report and use a Runtime with an explicit adapter",
            policy.json_schema_version
        ));
    }
    if policy.repository_id != repository_id
        || policy.work_item_id != work_item_id
        || policy.contract_digest != *contract_digest
        || policy.source_snapshot_digest != *source_snapshot_digest
        || policy.producer_runtime_version.trim().is_empty()
    {
        return Err("Task Outcome projection policy identity or source binding does not match the fixed predecessor facts".into());
    }
    Ok(())
}

pub(crate) fn task_outcome_projection_mismatch(
    path: &Path,
    material: &str,
    profile: &str,
    expected: &[u8],
    actual: &[u8],
) -> ObserverError {
    let expected_digest = Digest::sha256_bytes(expected);
    let actual_digest = Digest::sha256_bytes(actual);
    let location = if material == "JSON" {
        match (
            serde_json::from_slice::<serde_json::Value>(expected),
            serde_json::from_slice::<serde_json::Value>(actual),
        ) {
            (Ok(expected), Ok(actual)) => first_json_difference(&expected, &actual, ""),
            _ => None,
        }
        .map(|pointer| safe_json_difference_location(&pointer))
        .unwrap_or_else(|| {
            format!(
                "first differing byte {}",
                first_differing_byte(expected, actual)
            )
        })
    } else {
        let offset = first_differing_byte(expected, actual);
        let line = expected[..offset.min(expected.len())]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count()
            + 1;
        format!("first differing Markdown line {line}, byte {offset}")
    };
    let safe_profile = match (material, profile) {
        ("JSON", "ai-cockpit.task-outcome/schema-v1") => profile,
        ("Markdown", "ai-cockpit.task-outcome-markdown/v1") => profile,
        ("Markdown", "ai-cockpit.task-outcome-markdown/v2") => profile,
        ("JSON", _) => "unrecognized JSON projection (identifier redacted)",
        ("Markdown", _) => "unrecognized Markdown projection (identifier redacted)",
        _ => "unrecognized projection (identifier redacted)",
    };
    ObserverError::State {
        path: path.to_path_buf(),
        message: format!(
            "Task Outcome {material} projection ({safe_profile}) differs from its canonical finish bytes; expected {expected_digest}, actual {actual_digest}; {location}. Preserve the original evidence and use a Runtime with an explicit compatible adapter."
        ),
    }
}

fn safe_json_difference_location(pointer: &str) -> String {
    let depth = pointer
        .split('/')
        .skip(1)
        .filter(|segment| !segment.is_empty())
        .count();
    format!("first differing JSON location at nesting depth {depth} (object keys redacted)")
}

fn first_differing_byte(left: &[u8], right: &[u8]) -> usize {
    left.iter()
        .zip(right)
        .position(|(left, right)| left != right)
        .unwrap_or(left.len().min(right.len()))
}

fn first_json_difference(
    expected: &serde_json::Value,
    actual: &serde_json::Value,
    pointer: &str,
) -> Option<String> {
    match (expected, actual) {
        (serde_json::Value::Object(expected), serde_json::Value::Object(actual)) => {
            let keys = expected
                .keys()
                .chain(actual.keys())
                .collect::<BTreeSet<_>>();
            for key in keys {
                let escaped = key.replace('~', "~0").replace('/', "~1");
                let child = format!("{pointer}/{escaped}");
                match (expected.get(key), actual.get(key)) {
                    (Some(left), Some(right)) => {
                        if let Some(pointer) = first_json_difference(left, right, &child) {
                            return Some(pointer);
                        }
                    }
                    _ => return Some(child),
                }
            }
            None
        }
        (serde_json::Value::Array(expected), serde_json::Value::Array(actual)) => {
            for index in 0..expected.len().max(actual.len()) {
                let child = format!("{pointer}/{index}");
                match (expected.get(index), actual.get(index)) {
                    (Some(left), Some(right)) => {
                        if let Some(pointer) = first_json_difference(left, right, &child) {
                            return Some(pointer);
                        }
                    }
                    _ => return Some(child),
                }
            }
            None
        }
        _ if expected == actual => None,
        _ => Some(if pointer.is_empty() {
            "/".into()
        } else {
            pointer.into()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn initialized_git_fixture() -> tempfile::TempDir {
        let checkout = tempfile::tempdir().expect("temporary Git fixture");
        let output = Command::new("git")
            .args(["init", "-q"])
            .current_dir(checkout.path())
            .output()
            .expect("initialize the Git fixture");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        checkout
    }

    #[test]
    fn local_shared_clone_from_spaced_source_preserves_isolation() {
        let directory = tempfile::tempdir().expect("temporary spaced source fixture");
        let root = directory.path();
        let source = root.join("local source with spaces");
        fs::create_dir(&source).expect("create spaced source path");
        let git = |root: &Path, args: &[&str]| {
            let output = Command::new("git")
                .args([
                    "-c",
                    "maintenance.autoDetach=false",
                    "-c",
                    "gc.autoDetach=false",
                ])
                .args(args)
                .current_dir(root)
                .output()
                .expect("fixture Git command");
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        git(&source, &["init", "-q"]);
        git(&source, &["config", "--local", "core.autocrlf", "false"]);
        fs::write(source.join("tracked.txt"), b"retained object bytes\n")
            .expect("tracked source bytes");
        git(&source, &["add", "tracked.txt"]);
        git(
            &source,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "spaced source baseline",
            ],
        );
        let destination = root.join("isolated clone");
        super::task_outcome_projection_diagnostic_tests::clone_shared_no_checkout(
            &source,
            &destination,
        );
        assert!(
            !destination.join("tracked.txt").exists(),
            "--no-checkout must leave tracked files absent"
        );
        let alternates = fs::read_to_string(destination.join(".git/objects/info/alternates"))
            .expect("--shared clone must record the source object directory");
        assert_eq!(
            Path::new(alternates.trim())
                .canonicalize()
                .expect("canonical shared object path"),
            source.join(".git/objects").canonicalize().unwrap()
        );
        assert_eq!(
            git(&destination, &["show", "HEAD:tracked.txt"]),
            b"retained object bytes\n"
        );
        assert_eq!(
            git(&destination, &["rev-parse", "HEAD"]),
            git(&source, &["rev-parse", "HEAD"])
        );
        assert!(
            !destination.join("tracked.txt").exists(),
            "object inspection must not populate the working tree"
        );
    }
}

#[cfg(test)]
mod task_outcome_projection_diagnostic_tests {
    use super::*;

    fn disable_fixture_autocrlf(root: &Path) {
        assert!(
            Command::new("git")
                .args(["config", "--local", "core.autocrlf", "false"])
                .current_dir(root)
                .status()
                .expect("set temporary repository line-ending policy")
                .success(),
            "could not set temporary repository core.autocrlf=false"
        );
    }

    pub(super) fn clone_shared_no_checkout(source: &Path, destination: &Path) {
        let output = Command::new("git")
            .args(["clone", "--quiet", "--shared", "--no-checkout", "--", "."])
            .arg(destination)
            .current_dir(source)
            .output()
            .expect("clone fixed history from its Git working directory");
        assert!(
            output.status.success(),
            "fixed history clone failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn preserve_ai_bytes_in_fixture(root: &Path) {
        fs::write(root.join(".git/info/attributes"), b"/.ai/** -text\n")
            .expect("preserve exact historical evidence bytes");
    }

    fn closed_usage_fixture() -> (tempfile::TempDir, String) {
        let root = tempfile::tempdir().expect("usage race fixture");
        fs::write(root.path().join("README.md"), "fixture\n").expect("README");
        assert!(
            Command::new("git")
                .args(["init", "-q", "--initial-branch=main"])
                .current_dir(root.path())
                .status()
                .expect("git init")
                .success()
        );
        disable_fixture_autocrlf(root.path());
        assert!(
            Command::new("git")
                .args(["add", "."])
                .current_dir(root.path())
                .status()
                .expect("git add")
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=AI Cockpit Test",
                    "-c",
                    "user.email=ai-cockpit-test@example.invalid",
                    "commit",
                    "-qm",
                    "usage race fixture",
                ])
                .current_dir(root.path())
                .status()
                .expect("git commit")
                .success()
        );
        attach(root.path()).expect("attach");
        let source_bytes = b"{\"source\":\"caller-claim\"}\n";
        fs::write(
            root.path().join(".ai/evidence/source-usage.json"),
            source_bytes,
        )
        .expect("usage source evidence");
        let work_item_id = "WI-CLOSE-CAPTURED-REPORT-RACE".to_owned();
        start_work_item_with_options(
            root.path(),
            &work_item_id,
            "close report capture fixture",
            "preserve the validated close projection",
            &[".ai/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start");
        let runtime = RuntimeContext {
            runtime_version: "1.0.1-test".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"close report capture runtime"),
        };
        let request = |event: &str| cockpit_protocol::UsageRecordRequest {
            schema_version: 1,
            repository_id: repository_id(root.path()).to_string(),
            work_item_id: work_item_id.clone(),
            source_event_id: event.into(),
            source_kind: cockpit_protocol::UsageSourceKind::ProviderReported,
            actor: None,
            configured_model: Some("configured-model".into()),
            reported_model: Some("reported-model".into()),
            role: "implementer".into(),
            phase: "implementation".into(),
            unit: cockpit_protocol::UsageUnit::Turn,
            input_tokens: Some(10),
            output_tokens: Some(5),
            cached_input_tokens: Some(3),
            reasoning_tokens: Some(2),
            source_observed_at: None,
            evidence_ref: ".ai/evidence/source-usage.json".into(),
            evidence_digest: Digest::sha256_bytes(source_bytes),
        };
        record_work_item_usage(root.path(), &request("before-finish"), &runtime)
            .expect("initial usage");
        let contract = root.path().join(format!(
            ".ai/work-items/active/{work_item_id}.contract.json"
        ));
        preflight_work_item(root.path(), &contract).expect("preflight");
        checkpoint_work_item(root.path(), &work_item_id).expect("checkpoint");
        record_verification(
            root.path(),
            &work_item_id,
            &serde_json::json!({"passed": true, "nodesPlanned": 1}),
            &runtime.runtime_version,
            &runtime.runtime_digest,
        )
        .expect("verification");
        finish_work_item(root.path(), &work_item_id).expect("finish");
        archive_work_item(root.path(), &work_item_id).expect("archive");
        record_work_item_usage(root.path(), &request("after-archive"), &runtime)
            .expect("late usage");
        close_work_item_with_decision(root.path(), &work_item_id, "approved").expect("close");
        (root, work_item_id)
    }

    fn current_format_archive_fixture() -> (tempfile::TempDir, String) {
        let root = tempfile::tempdir().expect("current-format archive fixture");
        fs::write(root.path().join("README.md"), "fixture\n").expect("README");
        assert!(
            Command::new("git")
                .args(["init", "-q", "--initial-branch=main"])
                .current_dir(root.path())
                .status()
                .expect("git init")
                .success()
        );
        disable_fixture_autocrlf(root.path());
        assert!(
            Command::new("git")
                .args(["add", "."])
                .current_dir(root.path())
                .status()
                .expect("git add")
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=AI Cockpit Test",
                    "-c",
                    "user.email=ai-cockpit-test@example.invalid",
                    "commit",
                    "-qm",
                    "current-format archive fixture",
                ])
                .current_dir(root.path())
                .status()
                .expect("git commit")
                .success()
        );
        attach(root.path()).expect("attach");
        let work_item_id = "WI-CURRENT-ARCHIVE-READ-SNAPSHOT".to_owned();
        start_work_item_with_options(
            root.path(),
            &work_item_id,
            "verify a current Task Outcome archive",
            "preserve its validated report bytes",
            &[".ai/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start");
        let runtime = RuntimeContext {
            runtime_version: "1.0.1-test".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"current archive snapshot runtime"),
        };
        let contract_path = root.path().join(format!(
            ".ai/work-items/active/{work_item_id}.contract.json"
        ));
        preflight_work_item(root.path(), &contract_path).expect("preflight");
        checkpoint_work_item(root.path(), &work_item_id).expect("checkpoint");
        record_verification(
            root.path(),
            &work_item_id,
            &serde_json::json!({"passed": true, "nodesPlanned": 1}),
            &runtime.runtime_version,
            &runtime.runtime_digest,
        )
        .expect("verification");
        finish_work_item(root.path(), &work_item_id).expect("finish");
        archive_work_item(root.path(), &work_item_id).expect("archive");
        (root, work_item_id)
    }

    fn synthetic_legacy_archive_fixture_from_current() -> (
        tempfile::TempDir,
        String,
        serde_json::Value,
        TaskOutcomeReport,
    ) {
        let (fixture, work_item_id) = current_format_archive_fixture();
        let root = fixture.path();
        let archive = root.join(".ai/work-items/archive");
        let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
        let report_path = archive.join(format!("{work_item_id}.task-report.json"));
        let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
        let summary_path = archive.join(format!("{work_item_id}.summary.json"));
        let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
        let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));

        let mut summary = read_json(&summary_path).expect("current archive Summary");
        let mut outcome = read_json(&outcome_path).expect("current archive Outcome");
        let mut manifest = read_json(&manifest_path).expect("current archive manifest");
        let mut report: TaskOutcomeReport =
            serde_json::from_slice(&fs::read(&report_path).expect("current Task Outcome JSON"))
                .expect("current Task Outcome schema");
        let mut evidence =
            read_json(&root.join(&evidence_path)).expect("current verification evidence");

        let source_digest: Digest =
            serde_json::from_value(summary["preflightRepositorySnapshotDigest"].clone())
                .expect("preflight source digest");
        let contract_digest = summary["preflightContractDigest"].clone();
        report.bindings.repository_snapshot_digest = Some(source_digest.clone());
        report.bindings.evidence_refs = vec![evidence_path.clone()];

        let mut receipt = serde_json::json!({
            "passed": true,
            "results": [],
            "receiptCandidates": []
        });
        for field in [
            "nodesPlanned",
            "nodesExecuted",
            "nodesReused",
            "rerunStale",
            "rerunUnknown",
            "protectedNodesExecuted",
            "protectedNodesSkipped",
            "planningElapsedMs",
            "executionElapsedMs",
            "processesSpawned",
            "processSpawnFailures",
            "gitCalls",
            "filesRead",
            "filesHashed",
            "elapsedMs",
        ] {
            receipt[field] = serde_json::json!(0);
        }
        let legacy_runtime_version = "0.2.91";
        evidence["workItemId"] = serde_json::json!(work_item_id);
        evidence["repositoryId"] = serde_json::json!(repository_id(root).to_string());
        evidence["contractDigest"] = contract_digest;
        evidence["repositorySnapshotDigest"] = serde_json::json!(source_digest);
        evidence["runtimeVersion"] = serde_json::json!(legacy_runtime_version);
        evidence["passed"] = serde_json::json!(true);
        for field in [
            "workItemId",
            "repositoryId",
            "runtimeVersion",
            "runtimeDigest",
        ] {
            receipt[field] = evidence[field].clone();
        }
        evidence["receiptDigest"] =
            serde_json::json!(cockpit_protocol::digest_json(&receipt).expect("receipt digest"));
        evidence["receipt"] = receipt;
        evidence["evidenceSchemaVersion"] = serde_json::json!(2);
        evidence["captureMode"] = serde_json::json!("full_capture");
        serde_json::from_value::<VerificationEvidenceEnvelope>(evidence.clone())
            .expect("synthetic legacy evidence envelope");
        serde_json::from_value::<cockpit_verification::VerificationReceipt>(
            evidence["receipt"].clone(),
        )
        .expect("synthetic legacy verification receipt");

        let report_value = serde_json::to_value(&report).expect("legacy report value");
        let report_bytes = serde_json::to_vec_pretty(&report_value).expect("legacy report JSON");
        let markdown_bytes =
            task_outcome_markdown_legacy_for_runtime(&report, legacy_runtime_version)
                .expect("supported synthetic legacy renderer")
                .into_bytes();
        let evidence_digest = cockpit_protocol::digest_json(&evidence).expect("evidence digest");
        let outcome_object = outcome
            .as_object_mut()
            .expect("current Outcome is an object");
        outcome_object.remove("taskOutcomeReport");
        outcome["workItemId"] = serde_json::json!(work_item_id);
        outcome["repositoryId"] = serde_json::json!(repository_id(root).to_string());
        outcome["evidenceRefs"] = serde_json::json!([evidence_path]);
        outcome["evidenceDigest"] = serde_json::json!(evidence_digest);
        outcome["taskReportDigest"] =
            serde_json::json!(Digest::sha256_bytes(&report_bytes).to_string());
        outcome["taskReportMarkdownDigest"] =
            serde_json::json!(Digest::sha256_bytes(&markdown_bytes).to_string());

        let summary_object = summary
            .as_object_mut()
            .expect("current Summary is an object");
        summary_object.remove("taskOutcomeProjectionPolicy");
        if let Some(facts) = summary_object
            .get_mut("lifecycleFacts")
            .and_then(serde_json::Value::as_object_mut)
        {
            facts.remove("taskOutcomeProjectionFinishBinding");
            facts.remove("taskOutcomeProjectionPredecessors");
        }

        let events = fs::read_to_string(&events_path).expect("current archive event stream");
        let mut legacy_events = Vec::new();
        for line in events.lines().filter(|line| !line.trim().is_empty()) {
            let mut event: serde_json::Value =
                serde_json::from_str(line).expect("current event JSON");
            if let Some(object) = event.as_object_mut() {
                object.remove("projectionBinding");
            }
            serde_json::to_writer(&mut legacy_events, &event).expect("legacy event JSON");
            legacy_events.push(b'\n');
        }

        fs::write(&report_path, &report_bytes).expect("write legacy report JSON");
        fs::write(&markdown_path, &markdown_bytes).expect("write legacy Markdown");
        fs::write(
            root.join(&evidence_path),
            serde_json::to_vec_pretty(&evidence).expect("legacy evidence JSON"),
        )
        .expect("write bound legacy evidence");
        fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap())
            .expect("write legacy Summary");
        fs::write(&outcome_path, serde_json::to_vec_pretty(&outcome).unwrap())
            .expect("write legacy Outcome");
        fs::write(&events_path, legacy_events).expect("write legacy events");

        manifest["files"]["summaryDigest"] =
            serde_json::json!(Digest::sha256_bytes(&fs::read(&summary_path).unwrap()).to_string());
        manifest["files"]["outcomeDigest"] =
            serde_json::json!(Digest::sha256_bytes(&fs::read(&outcome_path).unwrap()).to_string());
        manifest["files"]["eventsDigest"] =
            serde_json::json!(Digest::sha256_bytes(&fs::read(&events_path).unwrap()).to_string());
        manifest["files"]["taskReportDigest"] =
            serde_json::json!(Digest::sha256_bytes(&report_bytes).to_string());
        manifest["files"]["taskReportMarkdownDigest"] =
            serde_json::json!(Digest::sha256_bytes(&markdown_bytes).to_string());
        fs::write(
            &manifest_path,
            serde_json::to_vec_pretty(&manifest).expect("legacy archive manifest JSON"),
        )
        .expect("write legacy archive manifest");

        preserve_ai_bytes_in_fixture(root);
        assert!(
            Command::new("git")
                .args(["add", "-f", ".ai"])
                .current_dir(root)
                .status()
                .expect("stage synthetic archive introduction")
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "-qm",
                    "synthetic legacy archive introduction",
                ])
                .current_dir(root)
                .status()
                .expect("commit synthetic archive introduction")
                .success()
        );
        let committed_manifest = read_json(&manifest_path).expect("committed legacy manifest");
        (fixture, work_item_id, committed_manifest, report)
    }

    #[test]
    fn current_archive_projection_does_not_consume_a_coherent_path_swap_after_outer_digest_checks()
    {
        let (root, work_item_id) = current_format_archive_fixture();
        let archive = root.path().join(".ai/work-items/archive");
        let report_path = archive.join(format!("{work_item_id}.task-report.json"));
        let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
        let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
        let expected: TaskOutcomeReport =
            serde_json::from_slice(&fs::read(&report_path).expect("original report bytes"))
                .expect("original report");
        let manifest = read_json(&archive.join(format!("{work_item_id}.archive.json")))
            .expect("original archive manifest");
        let mut expected_delivery = expected.clone();
        resolve_archived_task_report_references(
            root.path(),
            &work_item_id,
            &manifest,
            true,
            &mut expected_delivery,
        )
        .expect("resolve original report references");

        let mut replace_finish_artifacts = || {
            let mut replacement = expected.clone();
            replacement.status = OutcomeState::Partial;
            let replacement_report_value =
                serde_json::to_value(&replacement).expect("replacement report value");
            let replacement_report_bytes = serde_json::to_vec_pretty(&replacement_report_value)
                .expect("replacement report JSON");
            let replacement_markdown = task_outcome_markdown(&replacement);
            let mut outcome: serde_json::Value =
                serde_json::from_slice(&fs::read(&outcome_path).expect("original Outcome bytes"))
                    .expect("original Outcome");
            outcome["taskOutcomeReport"] =
                serde_json::to_value(&replacement).expect("replacement nested report");
            fs::write(&report_path, replacement_report_bytes).expect("replace report JSON");
            fs::write(&markdown_path, replacement_markdown).expect("replace Markdown");
            fs::write(
                &outcome_path,
                serde_json::to_vec_pretty(&outcome).expect("replacement Outcome JSON"),
            )
            .expect("replace Outcome JSON");
        };

        let observed = outcome_v2_internal_with_archive_hook(
            root.path(),
            &work_item_id,
            &mut replace_finish_artifacts,
        )
        .expect("archive Outcome projection");
        assert_eq!(
            observed.task_outcome_report.as_ref(),
            Some(&expected_delivery),
            "projection must use the report bytes that passed the outer digest checks, then resolve delivery references from that captured manifest"
        );
        let replacement: TaskOutcomeReport =
            serde_json::from_slice(&fs::read(&report_path).expect("replacement report bytes"))
                .expect("replacement report parses");
        assert_ne!(observed.task_outcome_report.as_ref(), Some(&replacement));
    }

    #[test]
    fn current_archive_projection_uses_the_captured_snapshot_when_each_file_is_swapped_after_outer_checks()
     {
        for artifact in [
            "archive.json",
            "contract.json",
            "summary.json",
            "outcome.json",
            "events.jsonl",
            "task-report.json",
            "task-report.md",
            "verification.json",
        ] {
            let (root, work_item_id) = current_format_archive_fixture();
            let archive = root.path().join(".ai/work-items/archive");
            let report_path = archive.join(format!("{work_item_id}.task-report.json"));
            let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
            let summary_path = archive.join(format!("{work_item_id}.summary.json"));
            let contract_path = archive.join(format!("{work_item_id}.contract.json"));
            let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
            let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
            let evidence_path = root
                .path()
                .join(".ai/evidence")
                .join(format!("{work_item_id}.verification.json"));
            let expected: TaskOutcomeReport =
                serde_json::from_slice(&fs::read(&report_path).expect("original report bytes"))
                    .expect("original report");
            let manifest = read_json(&archive.join(format!("{work_item_id}.archive.json")))
                .expect("original archive manifest");
            let mut expected_delivery = expected.clone();
            resolve_archived_task_report_references(
                root.path(),
                &work_item_id,
                &manifest,
                true,
                &mut expected_delivery,
            )
            .expect("resolve original report references");

            let mut replace_one_artifact = || match artifact {
                "archive.json" => {
                    fs::write(&manifest_path, b"{\"replaced\":true}\n")
                        .expect("replace only archive manifest");
                }
                "contract.json" => {
                    let mut contract: serde_json::Value = serde_json::from_slice(
                        &fs::read(&contract_path).expect("original Contract bytes"),
                    )
                    .expect("original Contract");
                    contract["goal"] = serde_json::json!("changed after outer checks");
                    fs::write(
                        &contract_path,
                        serde_json::to_vec_pretty(&contract).expect("replacement Contract"),
                    )
                    .expect("replace only Contract");
                }
                "summary.json" => {
                    let mut summary: serde_json::Value = serde_json::from_slice(
                        &fs::read(&summary_path).expect("original Summary bytes"),
                    )
                    .expect("original Summary");
                    summary["activationRecovery"] =
                        serde_json::json!({"historicalTransitionAuthentication":"unknown"});
                    fs::write(
                        &summary_path,
                        serde_json::to_vec_pretty(&summary).expect("replacement Summary"),
                    )
                    .expect("replace only Summary");
                }
                "task-report.json" => {
                    let mut replacement = expected.clone();
                    replacement.status = OutcomeState::Partial;
                    fs::write(
                        &report_path,
                        serde_json::to_vec_pretty(&replacement).expect("replacement report"),
                    )
                    .expect("replace only report JSON");
                }
                "task-report.md" => {
                    fs::write(
                        archive.join(format!("{work_item_id}.task-report.md")),
                        b"changed after outer checks\n",
                    )
                    .expect("replace only report Markdown");
                }
                "events.jsonl" => {
                    fs::write(&events_path, b"not-json\n").expect("replace only event stream");
                }
                "verification.json" => {
                    fs::write(&evidence_path, b"changed after outer checks\n")
                        .expect("replace only verification receipt");
                }
                "outcome.json" => {
                    let mut outcome: serde_json::Value = serde_json::from_slice(
                        &fs::read(&outcome_path).expect("original Outcome bytes"),
                    )
                    .expect("original Outcome");
                    outcome["state"] = serde_json::json!("partial");
                    fs::write(
                        &outcome_path,
                        serde_json::to_vec_pretty(&outcome).expect("replacement Outcome"),
                    )
                    .expect("replace only Outcome JSON");
                }
                _ => unreachable!(),
            };
            let observed = outcome_v2_internal_with_archive_hook(
                root.path(),
                &work_item_id,
                &mut replace_one_artifact,
            )
            .expect("archive Outcome projection");
            assert_eq!(
                observed.task_outcome_report.as_ref(),
                Some(&expected_delivery),
                "swapping {artifact} after outer digest checks must not change consumed projection bytes"
            );
            assert_eq!(observed.state, OutcomeState::Verified, "{artifact}");
            if artifact == "summary.json" {
                assert!(
                    !observed.unknowns.iter().any(|unknown| {
                        unknown == "historical_transition_authentication_unknown"
                    })
                );
            }
        }
    }

    #[test]
    fn current_archive_projection_rejects_each_single_artifact_change_before_digest_checks() {
        for artifact in ["task-report.json", "task-report.md", "outcome.json"] {
            let (root, work_item_id) = current_format_archive_fixture();
            let archive = root.path().join(".ai/work-items/archive");
            match artifact {
                "task-report.json" => {
                    let path = archive.join(format!("{work_item_id}.task-report.json"));
                    let mut report: serde_json::Value =
                        serde_json::from_slice(&fs::read(&path).expect("report bytes"))
                            .expect("report JSON");
                    report["schemaVersion"] = serde_json::json!(7);
                    fs::write(path, serde_json::to_vec_pretty(&report).unwrap())
                        .expect("change report schema");
                }
                "task-report.md" => fs::write(
                    archive.join(format!("{work_item_id}.task-report.md")),
                    b"changed before digest checks\n",
                )
                .expect("change Markdown"),
                "outcome.json" => {
                    let path = archive.join(format!("{work_item_id}.outcome.json"));
                    let mut outcome: serde_json::Value =
                        serde_json::from_slice(&fs::read(&path).expect("Outcome bytes"))
                            .expect("Outcome JSON");
                    outcome["state"] = serde_json::json!("partial");
                    fs::write(path, serde_json::to_vec_pretty(&outcome).unwrap())
                        .expect("change Outcome field");
                }
                _ => unreachable!(),
            }
            let observed = outcome_v2_internal(root.path(), &work_item_id, None)
                .expect("invalid archive is projected as stopped outcome");
            assert_eq!(observed.state, OutcomeState::Unknown, "{artifact}");
            assert!(
                observed
                    .unknowns
                    .iter()
                    .any(|value| value == "outcome_report_invalid"),
                "{artifact} tampering must remain explicit"
            );
        }
    }

    #[test]
    fn synthetic_fixed_outcome_digest_selects_only_the_bound_legacy_receipt() {
        let (fixture, work_item_id) = current_format_archive_fixture();
        let root = fixture.path();
        let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
        let mut evidence = read_json(&root.join(&evidence_path)).unwrap();
        let mut receipt =
            serde_json::json!({"passed": true, "results": [], "receiptCandidates": []});
        for field in [
            "nodesPlanned",
            "nodesExecuted",
            "nodesReused",
            "rerunStale",
            "rerunUnknown",
            "protectedNodesExecuted",
            "protectedNodesSkipped",
            "planningElapsedMs",
            "executionElapsedMs",
            "processesSpawned",
            "processSpawnFailures",
            "gitCalls",
            "filesRead",
            "filesHashed",
            "elapsedMs",
        ] {
            receipt[field] = serde_json::json!(0);
        }
        for field in [
            "workItemId",
            "repositoryId",
            "runtimeVersion",
            "runtimeDigest",
        ] {
            receipt[field] = evidence[field].clone();
        }
        evidence["receiptDigest"] =
            serde_json::json!(cockpit_protocol::digest_json(&receipt).unwrap());
        evidence["receipt"] = receipt;
        evidence["evidenceSchemaVersion"] = serde_json::json!(2);
        evidence["captureMode"] = serde_json::json!("full_capture");
        serde_json::from_value::<VerificationEvidenceEnvelope>(evidence.clone())
            .expect("synthetic envelope schema");
        serde_json::from_value::<cockpit_verification::VerificationReceipt>(
            evidence["receipt"].clone(),
        )
        .expect("synthetic receipt schema");
        let trusted_bytes = serde_json::to_vec_pretty(&evidence).unwrap();
        let mut report: TaskOutcomeReport = serde_json::from_value(
            read_json(&root.join(format!(
                ".ai/work-items/archive/{work_item_id}.task-report.json"
            )))
            .unwrap(),
        )
        .unwrap();
        report.bindings.repository_snapshot_digest =
            Some(serde_json::from_value(evidence["repositorySnapshotDigest"].clone()).unwrap());
        report.bindings.evidence_refs = vec![evidence_path.clone()];
        let outcome = serde_json::json!({"workItemId": work_item_id, "repositoryId": evidence["repositoryId"], "evidenceRefs": [evidence_path], "evidenceDigest": cockpit_protocol::digest_json(&evidence).unwrap()});
        let summary = serde_json::json!({"workItemId": work_item_id, "repositoryId": evidence["repositoryId"], "preflightContractDigest": evidence["contractDigest"], "preflightRepositorySnapshotDigest": evidence["repositorySnapshotDigest"]});
        let binding = read_legacy_archive_verification_binding(
            root,
            &work_item_id,
            &evidence_path,
            &report,
            &outcome,
            &summary,
            &repository_id(root).to_string(),
        )
        .unwrap();
        assert!(
            Command::new("git")
                .args(["add", "-f", ".ai"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "-qm",
                    "synthetic archive introduction"
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let revision = git_text(root, &["rev-parse", "HEAD"]).unwrap();
        assert_fixed_receipt_selection(
            root,
            revision.trim(),
            &work_item_id,
            report,
            binding,
            trusted_bytes,
        );
    }

    #[test]
    fn synthetic_legacy_markdown_versions_keep_exact_byte_shapes() {
        let (fixture, id) = current_format_archive_fixture();
        let report: TaskOutcomeReport = serde_json::from_value(
            read_json(
                &fixture
                    .path()
                    .join(format!(".ai/work-items/archive/{id}.task-report.json")),
            )
            .unwrap(),
        )
        .unwrap();
        let base = task_outcome_markdown_legacy_v1(&report);
        for version in [
            "0.2.85", "0.2.87", "0.2.89", "0.2.90", "0.2.91", "0.2.99", "0.2.100",
        ] {
            assert_eq!(
                task_outcome_markdown_legacy_for_runtime(&report, version).unwrap(),
                format!("{base}\n")
            );
        }
        for version in ["1.0.0", "1.0.1"] {
            assert_eq!(
                task_outcome_markdown_legacy_for_runtime(&report, version).unwrap(),
                base
            );
        }
        for version in ["0.2.84", "unknown", "1.1.4"] {
            assert!(task_outcome_markdown_legacy_for_runtime(&report, version).is_err());
        }
    }

    fn assert_fixed_receipt_selection(
        root: &Path,
        archive_revision: &str,
        work_item_id: &str,
        report: TaskOutcomeReport,
        binding: LegacyArchiveVerificationBinding,
        trusted_bytes: Vec<u8>,
    ) {
        let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
        let expected_repository_id = repository_id(root).to_string();
        let commit_receipt = |root: &Path, bytes: &[u8], message: &str| {
            fs::write(root.join(&evidence_path), bytes).unwrap();
            assert!(
                Command::new("git")
                    .args(["add", "-f", "--", &evidence_path])
                    .current_dir(root)
                    .status()
                    .unwrap()
                    .success()
            );
            assert!(
                Command::new("git")
                    .args([
                        "-c",
                        "user.name=Fixture",
                        "-c",
                        "user.email=fixture@example.invalid",
                        "commit",
                        "-qm",
                        message
                    ])
                    .current_dir(root)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        let baseline = fixed_legacy_verification_receipt(
            root,
            archive_revision,
            work_item_id,
            &evidence_path,
            &report,
            &binding,
            &expected_repository_id,
        )
        .expect_err("archive introduction does not contain the later fixed receipt");
        assert!(
            baseline
                .to_string()
                .contains("0 fixed Git verification receipts")
        );

        let evidence_file = root.join(&evidence_path);
        let mut self_created: serde_json::Value =
            serde_json::from_slice(&fs::read(&evidence_file).expect("archive receipt bytes"))
                .expect("archive receipt JSON");
        self_created["repositorySnapshotDigest"] =
            serde_json::json!(report.bindings.repository_snapshot_digest);
        self_created["contractDigest"] =
            serde_json::json!(Digest::sha256_bytes(b"self-selected Contract context"));
        let self_created_bytes =
            serde_json::to_vec_pretty(&self_created).expect("serialize self-created candidate");
        commit_receipt(
            root,
            &self_created_bytes,
            "append self-created identity-shaped candidate",
        );
        let only_self_created = fixed_legacy_verification_receipt(
            root,
            archive_revision,
            work_item_id,
            &evidence_path,
            &report,
            &binding,
            &expected_repository_id,
        )
        .expect_err("a self-created candidate cannot establish its own fixed digest");
        assert!(
            only_self_created
                .to_string()
                .contains("0 fixed Git verification receipts")
        );

        commit_receipt(root, &trusted_bytes, "append exact fixed receipt bytes");

        let mut same_identity_different_bytes: serde_json::Value =
            serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
        same_identity_different_bytes["createdAt"] = serde_json::json!("2026-10-25T12:34:56Z");
        let same_identity_bytes = serde_json::to_vec_pretty(&same_identity_different_bytes)
            .expect("serialize distinct same-identity receipt");
        let same_identity_digest = cockpit_protocol::digest_json(&same_identity_different_bytes)
            .expect("distinct same-identity receipt digest");
        assert!(legacy_verification_receipt_matches_report(
            &same_identity_bytes,
            work_item_id,
            &repository_id(root).to_string(),
            report
                .bindings
                .repository_snapshot_digest
                .as_ref()
                .expect("fixed report snapshot"),
            &same_identity_digest,
            &binding.contract_digest,
        ));
        commit_receipt(
            root,
            &same_identity_bytes,
            "append distinct same-identity candidate",
        );
        assert_eq!(
            fixed_legacy_verification_receipt(
                root,
                archive_revision,
                work_item_id,
                &evidence_path,
                &report,
                &binding,
                &expected_repository_id,
            )
            .expect("pinned digest disambiguates same-identity candidate"),
            trusted_bytes
        );

        let mut wrong_contract: serde_json::Value =
            serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
        wrong_contract["contractDigest"] =
            serde_json::json!(Digest::sha256_bytes(b"wrong Contract context"));
        let wrong_contract_bytes =
            serde_json::to_vec_pretty(&wrong_contract).expect("serialize wrong Contract receipt");
        let wrong_contract_digest =
            cockpit_protocol::digest_json(&wrong_contract).expect("wrong Contract digest");
        assert!(!legacy_verification_receipt_matches_report(
            &wrong_contract_bytes,
            work_item_id,
            &repository_id(root).to_string(),
            report
                .bindings
                .repository_snapshot_digest
                .as_ref()
                .expect("fixed report snapshot"),
            &wrong_contract_digest,
            &binding.contract_digest,
        ));
        commit_receipt(
            root,
            &wrong_contract_bytes,
            "append wrong Contract candidate",
        );

        let mut wrong_runtime: serde_json::Value =
            serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
        wrong_runtime["runtimeVersion"] = serde_json::json!("0.0.0-counterfeit");
        wrong_runtime["receipt"]["runtimeVersion"] = serde_json::json!("0.0.0-counterfeit");
        wrong_runtime["receiptDigest"] = serde_json::to_value(
            cockpit_protocol::digest_json(&wrong_runtime["receipt"])
                .expect("digest counterfeit nested receipt"),
        )
        .expect("serialize counterfeit receipt digest");
        let wrong_runtime_bytes =
            serde_json::to_vec_pretty(&wrong_runtime).expect("serialize wrong Runtime receipt");
        commit_receipt(root, &wrong_runtime_bytes, "append wrong Runtime candidate");

        let mut wrong_source: serde_json::Value =
            serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
        wrong_source["repositorySnapshotDigest"] =
            serde_json::json!(Digest::sha256_bytes(b"wrong source snapshot"));
        let wrong_source_bytes =
            serde_json::to_vec_pretty(&wrong_source).expect("serialize wrong source candidate");
        let wrong_source_digest =
            cockpit_protocol::digest_json(&wrong_source).expect("wrong source digest");
        assert!(!legacy_verification_receipt_matches_report(
            &wrong_source_bytes,
            work_item_id,
            &repository_id(root).to_string(),
            report
                .bindings
                .repository_snapshot_digest
                .as_ref()
                .expect("fixed report snapshot"),
            &wrong_source_digest,
            &binding.contract_digest,
        ));
        commit_receipt(root, &wrong_source_bytes, "append wrong source candidate");

        let mut foreign_work_item: serde_json::Value =
            serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
        foreign_work_item["workItemId"] = serde_json::json!("WI-754-FOREIGN");
        foreign_work_item["receipt"]["workItemId"] = serde_json::json!("WI-754-FOREIGN");
        foreign_work_item["receiptDigest"] = serde_json::to_value(
            cockpit_protocol::digest_json(&foreign_work_item["receipt"])
                .expect("foreign Work Item receipt digest"),
        )
        .expect("serialize foreign Work Item digest");
        let foreign_work_item_bytes = serde_json::to_vec_pretty(&foreign_work_item)
            .expect("serialize foreign Work Item candidate");
        let foreign_work_item_digest =
            cockpit_protocol::digest_json(&foreign_work_item).expect("foreign Work Item digest");
        assert!(!legacy_verification_receipt_matches_report(
            &foreign_work_item_bytes,
            work_item_id,
            &repository_id(root).to_string(),
            report
                .bindings
                .repository_snapshot_digest
                .as_ref()
                .expect("fixed report snapshot"),
            &foreign_work_item_digest,
            &binding.contract_digest,
        ));
        commit_receipt(
            root,
            &foreign_work_item_bytes,
            "append foreign Work Item candidate",
        );

        let mut foreign_repository: serde_json::Value =
            serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
        let foreign_repository_id = Digest::sha256_bytes(b"foreign repository");
        foreign_repository["repositoryId"] = serde_json::json!(foreign_repository_id);
        foreign_repository["receipt"]["repositoryId"] = serde_json::json!(foreign_repository_id);
        foreign_repository["receiptDigest"] = serde_json::to_value(
            cockpit_protocol::digest_json(&foreign_repository["receipt"])
                .expect("foreign repository receipt digest"),
        )
        .expect("serialize foreign repository digest");
        let foreign_repository_bytes = serde_json::to_vec_pretty(&foreign_repository)
            .expect("serialize foreign repository candidate");
        let foreign_repository_digest =
            cockpit_protocol::digest_json(&foreign_repository).expect("foreign repository digest");
        assert!(!legacy_verification_receipt_matches_report(
            &foreign_repository_bytes,
            work_item_id,
            &repository_id(root).to_string(),
            report
                .bindings
                .repository_snapshot_digest
                .as_ref()
                .expect("fixed report snapshot"),
            &foreign_repository_digest,
            &binding.contract_digest,
        ));
        commit_receipt(
            root,
            &foreign_repository_bytes,
            "append foreign repository candidate",
        );

        commit_receipt(root, &trusted_bytes, "repeat exact fixed receipt bytes");
        let selected = fixed_legacy_verification_receipt(
            root,
            archive_revision,
            work_item_id,
            &evidence_path,
            &report,
            &binding,
            &expected_repository_id,
        )
        .expect("fixed Outcome digest selects the exact historical receipt");
        assert_eq!(selected, trusted_bytes);

        let mut semantically_same_but_differently_encoded = trusted_bytes.clone();
        semantically_same_but_differently_encoded.push(b' ');
        let trusted_value: serde_json::Value =
            serde_json::from_slice(&trusted_bytes).expect("trusted receipt JSON");
        let differently_encoded_value: serde_json::Value =
            serde_json::from_slice(&semantically_same_but_differently_encoded)
                .expect("same receipt with different JSON whitespace");
        assert_ne!(trusted_bytes, semantically_same_but_differently_encoded);
        assert_eq!(trusted_value, differently_encoded_value);
        assert_eq!(
            cockpit_protocol::digest_json(&trusted_value).expect("canonical trusted digest"),
            cockpit_protocol::digest_json(&differently_encoded_value)
                .expect("canonical whitespace-variant digest")
        );
        commit_receipt(
            root,
            &semantically_same_but_differently_encoded,
            "append same canonical receipt with distinct raw bytes",
        );
        let ambiguous = fixed_legacy_verification_receipt(
            root,
            archive_revision,
            work_item_id,
            &evidence_path,
            &report,
            &binding,
            &expected_repository_id,
        )
        .expect_err("same canonical digest with distinct raw bytes is ambiguous");
        assert!(
            ambiguous
                .to_string()
                .contains("2 fixed Git verification receipts"),
            "{ambiguous}"
        );
    }

    #[test]
    fn legacy_archive_outcome_uses_the_same_fixed_report_bytes_after_path_replacement() {
        let (fixture, work_item_id, manifest, expected) =
            synthetic_legacy_archive_fixture_from_current();
        let root = fixture.path();
        let verified =
            verify_archive_manifest_with_report_options(root, &work_item_id, &manifest, None)
                .expect(
                    "synthetic legacy archive verifies through the production Git-anchor branch",
                );
        let report_path = root.join(format!(
            ".ai/work-items/archive/{work_item_id}.task-report.json"
        ));
        let mut replacement = expected.clone();
        replacement.status = OutcomeState::Partial;
        let replacement_bytes =
            serde_json::to_vec_pretty(&replacement).expect("replacement report JSON");
        fs::write(&report_path, replacement_bytes).expect("replace path after validation");

        let consumed = verified
            .task_outcome_report
            .expect("validated legacy report is returned to the caller");
        assert_eq!(consumed, expected);
        let path_after_validation: TaskOutcomeReport =
            serde_json::from_slice(&fs::read(&report_path).expect("replacement bytes"))
                .expect("replacement report parses");
        assert_ne!(consumed, path_after_validation);
    }

    #[test]
    fn close_projection_consumes_the_captured_final_report_after_path_replacement() {
        let (root, work_item_id) = closed_usage_fixture();
        let validation =
            usage::validate_existing_frozen_usage_and_report(root.path(), &work_item_id)
                .expect("close report and usage validate together");
        let expected = validation
            .final_report
            .clone()
            .expect("validated close final report");
        let usage = expected.usage.as_ref().expect("final usage");
        assert_eq!(usage.receipt_refs.len(), 2);
        assert_eq!(usage.totals.input_tokens, Some(20));

        let close_path = root
            .path()
            .join(format!(".ai/decisions/{work_item_id}.close.json"));
        let mut replacement: serde_json::Value =
            serde_json::from_slice(&fs::read(&close_path).expect("close bytes"))
                .expect("close JSON");
        let finish_report: serde_json::Value = serde_json::from_slice(
            &fs::read(root.path().join(format!(
                ".ai/work-items/archive/{work_item_id}.task-report.json"
            )))
            .expect("finish report bytes"),
        )
        .expect("finish report JSON");
        replacement["finalReportDigest"] = serde_json::json!(
            cockpit_protocol::digest_json(&finish_report).expect("finish report digest")
        );
        replacement["finalReport"] = finish_report;
        fs::write(
            &close_path,
            serde_json::to_vec_pretty(&replacement).expect("replacement close JSON"),
        )
        .expect("replace close path after validation");

        let consumed = validated_close_task_report(&Ok(validation))
            .expect("consumer receives the validated captured report");
        assert_eq!(consumed, expected);
        assert_eq!(
            consumed
                .usage
                .as_ref()
                .expect("captured usage")
                .receipt_refs
                .len(),
            2
        );
        let current_close: serde_json::Value =
            serde_json::from_slice(&fs::read(&close_path).expect("replacement bytes"))
                .expect("replacement close");
        assert_ne!(
            consumed,
            serde_json::from_value::<TaskOutcomeReport>(current_close["finalReport"].clone())
                .expect("replacement report parses")
        );
    }

    #[test]
    fn json_projection_mismatch_reports_digests_and_safe_pointer_only() {
        let expected = br#"{"sections":{"usage":{"total":3,"secret":"private"}}}"#;
        let actual = br#"{"sections":{"usage":{"total":4,"secret":"private"}}}"#;
        let diagnostic = task_outcome_projection_mismatch(
            Path::new("report.json"),
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            expected,
            actual,
        )
        .to_string();
        assert!(diagnostic.contains(&Digest::sha256_bytes(expected).to_string()));
        assert!(diagnostic.contains(&Digest::sha256_bytes(actual).to_string()));
        assert!(diagnostic.contains("nesting depth 3"));
        assert!(diagnostic.contains("object keys redacted"));
        assert!(!diagnostic.contains("/sections/usage/total"));
        assert!(!diagnostic.contains("private"));
    }

    #[test]
    fn markdown_projection_mismatch_reports_first_line_and_digest_without_content() {
        let expected = b"# Task Outcome\n\n## Usage\n\n- private details\n";
        let actual = b"# Task Outcome\n\n";
        let diagnostic = task_outcome_projection_mismatch(
            Path::new("report.md"),
            "Markdown",
            "ai-cockpit.task-outcome-markdown/v2",
            expected,
            actual,
        )
        .to_string();
        assert!(diagnostic.contains("first differing Markdown line 3"));
        assert!(diagnostic.contains(&Digest::sha256_bytes(expected).to_string()));
        assert!(diagnostic.contains(&Digest::sha256_bytes(actual).to_string()));
        assert!(!diagnostic.contains("private details"));
    }

    #[test]
    fn projection_policy_rejects_unknown_renderer_and_cross_work_item() {
        let contract = Digest::sha256_bytes(b"contract");
        let source = Digest::sha256_bytes(b"source");
        let runtime = Digest::sha256_bytes(b"runtime");
        let mut policy = new_task_outcome_projection_policy(
            "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "WI-PROJECTION",
            contract.clone(),
            source.clone(),
            "1.0.1-candidate",
            runtime,
        );
        assert!(
            validate_task_outcome_projection_policy(
                &policy,
                &policy.repository_id,
                "WI-PROJECTION",
                &contract,
                &source,
            )
            .is_ok()
        );
        policy.markdown_renderer_version += 1;
        assert!(
            validate_task_outcome_projection_policy(
                &policy,
                &policy.repository_id,
                "WI-PROJECTION",
                &contract,
                &source,
            )
            .unwrap_err()
            .contains("unsupported Task Outcome Markdown renderer")
        );
        policy.markdown_renderer_version = cockpit_protocol::TASK_OUTCOME_MARKDOWN_RENDERER_VERSION;
        assert!(
            validate_task_outcome_projection_policy(
                &policy,
                &policy.repository_id,
                "WI-OTHER",
                &contract,
                &source,
            )
            .unwrap_err()
            .contains("identity or source binding")
        );
    }

    #[test]
    fn unknown_renderer_diagnostic_bounds_and_escapes_untrusted_metadata() {
        let contract = Digest::sha256_bytes(b"contract");
        let source = Digest::sha256_bytes(b"source");
        let mut policy = new_task_outcome_projection_policy(
            "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "WI-PROJECTION",
            contract.clone(),
            source.clone(),
            "1.0.1-candidate",
            Digest::sha256_bytes(b"runtime"),
        );
        policy.markdown_renderer = format!("{}api_key=private\n\u{001b}[31m", "x".repeat(4096));
        let error = validate_task_outcome_projection_policy(
            &policy,
            &policy.repository_id,
            "WI-PROJECTION",
            &contract,
            &source,
        )
        .expect_err("unknown renderer must be refused");
        assert!(
            error.len() <= 512,
            "renderer diagnostic is unbounded: {}",
            error.len()
        );
        assert!(
            !error.chars().any(char::is_control),
            "control character leaked"
        );
        assert!(
            !error.contains("api_key=private"),
            "sensitive metadata leaked"
        );
    }

    #[test]
    fn json_pointer_diagnostic_does_not_echo_untrusted_key_names_or_controls() {
        let expected = br#"{"sections":{"authorization\u001bBearerToken":"old"}}"#;
        let actual = br#"{"sections":{"authorization\u001bBearerToken":"new"}}"#;
        let diagnostic = task_outcome_projection_mismatch(
            Path::new("report.json"),
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            expected,
            actual,
        )
        .to_string();
        assert!(
            diagnostic.len() <= 1024,
            "JSON pointer diagnostic is unbounded"
        );
        assert!(
            !diagnostic.chars().any(char::is_control),
            "control character leaked"
        );
        assert!(
            !diagnostic.contains("authorization"),
            "untrusted sensitive key name leaked in JSON pointer"
        );
        assert!(!diagnostic.contains("old") && !diagnostic.contains("new"));
    }
}

struct TaskOutcomeReportInput<'a> {
    root: &'a Path,
    contract_path: &'a Path,
    contract: &'a Contract,
    summary: Option<&'a serde_json::Value>,
    snapshot_digest: Option<Digest>,
    state: OutcomeState,
    decision_state: DecisionState,
    summary_text: &'a str,
    unknowns: &'a [String],
    evidence_ref: &'a str,
    failed_gate_override: Option<&'a str>,
    recovery_condition_override: Option<&'a str>,
    historical: bool,
    usage_cutoff: Option<&'a str>,
    closed_usage_validation: Option<&'a Result<usage::ValidatedFrozenUsage, ObserverError>>,
}

fn validated_close_task_report(
    validation: &Result<usage::ValidatedFrozenUsage, ObserverError>,
) -> Option<TaskOutcomeReport> {
    validation
        .as_ref()
        .ok()
        .and_then(|validated| validated.final_report.clone())
}

fn task_outcome_report(
    input: TaskOutcomeReportInput<'_>,
) -> Result<TaskOutcomeReport, ObserverError> {
    let TaskOutcomeReportInput {
        root,
        contract_path,
        contract,
        summary,
        snapshot_digest,
        state,
        decision_state,
        summary_text,
        unknowns,
        evidence_ref,
        failed_gate_override,
        recovery_condition_override,
        historical,
        usage_cutoff,
        closed_usage_validation,
    } = input;
    let contract_ref = repository_relative_path(root, contract_path);
    let summary_ref = contract_path
        .parent()
        .map(|parent| {
            repository_relative_path(
                root,
                &parent.join(format!("{}.summary.json", contract.work_item_id)),
            )
        })
        .unwrap_or_else(|| {
            format!(
                ".ai/work-items/active/{}.summary.json",
                contract.work_item_id
            )
        });
    let evidence_refs = if root.join(evidence_ref).is_file() {
        vec![evidence_ref.to_string()]
    } else {
        Vec::new()
    };
    let mut sections = OutcomeReportSections {
        outcome_summary: vec![report_claim(summary_text, &evidence_refs)],
        task_overview: vec![report_claim(
            if contract.goal.trim().is_empty() {
                "Work Item goal is not declared."
            } else {
                contract.goal.as_str()
            },
            std::slice::from_ref(&contract_ref),
        )],
        forbidden_claims: vec![
            "merge_authorized_without_human_decision".into(),
            "release_published_without_release_evidence".into(),
            "provider_or_enterprise_approval_inferred_from_local_records".into(),
            "user_visible_benefit_invented_from_implementation_facts".into(),
        ],
        evidence: vec![report_claim(evidence_ref, &evidence_refs)],
        ..OutcomeReportSections::default()
    };

    if let Some(summary) = summary {
        let source_paths = summary
            .get("verifiedSourceChangedPaths")
            .and_then(serde_json::Value::as_array);
        if let Some(paths) = source_paths.or_else(|| {
            summary
                .get("changedPaths")
                .and_then(serde_json::Value::as_array)
        }) {
            sections
                .delivered_changes
                .extend(paths.iter().filter_map(|path| {
                    path.as_str().map(|path| {
                        report_claim(
                            if source_paths.is_some() {
                                format!("Observed source path: {path}")
                            } else {
                                format!("Changed path: {path}")
                            },
                            std::slice::from_ref(&summary_ref),
                        )
                    })
                }));
        }
        if sections.delivered_changes.is_empty()
            && summary
                .get("changedPaths")
                .and_then(serde_json::Value::as_array)
                .is_some()
        {
            sections.non_risk_explanations.push(report_claim(
                "No repository paths were observed as changed by the current Summary.",
                std::slice::from_ref(&summary_ref),
            ));
        }
    }

    for unknown in unknowns {
        sections.residual_risks.push(report_claim(
            format!("Remaining unknown: {unknown}"),
            &evidence_refs,
        ));
    }
    sections.warnings.push(report_claim(
        "User-visible benefit is not declared by the Work Item owner.",
        std::slice::from_ref(&contract_ref),
    ));
    if historical {
    } else if matches!(decision_state, DecisionState::Red) {
        sections.forced_stops.push(report_claim(
            "A required evidence or identity control failed; remain stopped.",
            &evidence_refs,
        ));
    } else if matches!(decision_state, DecisionState::Yellow) {
        sections.interventions.push(report_claim(
            "Additional evidence or human input is required before progression.",
            &evidence_refs,
        ));
    }
    if matches!(state, OutcomeState::Verified) {
        sections.resolutions.push(report_claim(
            "The current verification evidence is valid for this repository and Work Item.",
            &evidence_refs,
        ));
    }
    let failed_gate = if historical {
        None
    } else {
        failed_gate_override
            .map(str::to_owned)
            .or_else(|| match decision_state {
                DecisionState::Red => Some("evidence_or_identity_control".into()),
                DecisionState::Yellow => Some("verification_or_human_input".into()),
                DecisionState::Green => None,
            })
    };
    let recovery_condition = if historical {
        None
    } else {
        recovery_condition_override
            .map(str::to_owned)
            .or_else(|| match decision_state {
                DecisionState::Red => Some(
                    "Repair the invalid evidence or identity binding, then rerun verification."
                        .into(),
                ),
                DecisionState::Yellow => Some(
                    "Collect the missing evidence or human input, then rerun preflight/verification."
                        .into(),
                ),
                DecisionState::Green => None,
            })
    };

    let release = release_projection_from_summary(root, summary);
    let cutoff = usage_cutoff
        .or_else(|| summary.and_then(|value| value["updatedAt"].as_str()))
        .or(contract.created_at.as_deref())
        .unwrap_or("1970-01-01T00:00:00Z");
    let closed_usage = if usage_cutoff.is_none() {
        let invalid = || {
            Some(cockpit_protocol::UsageSummary::unknown(
                &contract.work_item_id,
                cutoff.to_owned(),
                "frozen_usage_invalid",
            ))
        };
        match closed_usage_validation {
            Some(Ok(validated)) => validated.usage.clone(),
            Some(Err(_)) => invalid(),
            None => {
                match usage::validate_existing_frozen_usage_snapshots(root, &contract.work_item_id)
                {
                    Ok(usage) => usage,
                    Err(_) => invalid(),
                }
            }
        }
    } else {
        None
    };
    let usage = closed_usage.unwrap_or_else(|| {
        read_work_item_usage(root, &contract.work_item_id, Some(cutoff)).unwrap_or_else(|_| {
            cockpit_protocol::UsageSummary::unknown(
                &contract.work_item_id,
                cutoff.to_owned(),
                "usage_receipts_unavailable",
            )
        })
    });
    Ok(TaskOutcomeReport {
        format: "ai-cockpit.task-outcome".into(),
        schema_version: 1,
        work_item_id: contract.work_item_id.clone(),
        status: state,
        human_status_color: decision_state,
        bindings: OutcomeReportBindings {
            repository_id: contract.repository_id.clone(),
            work_item_id: contract.work_item_id.clone(),
            evidence_refs,
            repository_snapshot_digest: snapshot_digest,
        },
        sections,
        usage: Some(usage),
        release,
        failed_gate,
        recovery_condition,
    })
}

fn task_outcome_event_path(root: &Path, work_item_id: &str, archived: bool) -> PathBuf {
    let phase = if archived { "archive" } else { "active" };
    root.join(".ai/work-items")
        .join(phase)
        .join(format!("{work_item_id}.events.jsonl"))
}

fn event_detail_is_safe(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    ![
        "api_key",
        "authorization:",
        "bearer ",
        "password=",
        "secret=",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

fn append_task_outcome_recovery_event(
    root: &Path,
    contract: &Contract,
    failed_gate: &str,
    recovery_condition: &str,
    evidence_refs: Vec<String>,
) -> Result<(), ObserverError> {
    let path = task_outcome_event_path(root, &contract.work_item_id, false);
    let mut events = if fs::symlink_metadata(&path).is_ok() {
        validate_task_outcome_events(root, &path, &contract.repository_id, &contract.work_item_id)?
    } else {
        Vec::new()
    };
    let original_len = events.len();
    let detail = format!("Lifecycle gate blocked: {failed_gate}. {recovery_condition}");
    if events
        .iter()
        .any(|event| event.event_type == "blocked" && event.detail == detail)
    {
        return Ok(());
    }
    let timestamp = now();
    let event_id = format!(
        "{}-{}",
        event_id("blocked", &detail, &timestamp),
        events.len()
    );
    events.push(TaskOutcomeEvent {
        schema_version: 1,
        event_id,
        repository_id: contract.repository_id.clone(),
        work_item_id: contract.work_item_id.clone(),
        event_type: "blocked".into(),
        timestamp,
        detail,
        evidence_refs,
        related_event_ids: events
            .last()
            .map(|event| vec![event.event_id.clone()])
            .unwrap_or_default(),
        correction_of: None,
        finding_fingerprint: None,
        projection_binding: None,
    });
    append_task_outcome_event_lines(&path, &events[original_len..])
}

fn validate_task_outcome_events(
    _root: &Path,
    path: &Path,
    expected_repository_id: &str,
    expected_work_item_id: &str,
) -> Result<Vec<TaskOutcomeEvent>, ObserverError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "Task Outcome event stream must be a regular non-symlink file".into(),
        });
    }
    let bytes = read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    validate_task_outcome_events_bytes(path, &bytes, expected_repository_id, expected_work_item_id)
}

fn validate_task_outcome_events_bytes(
    path: &Path,
    bytes: &[u8],
    expected_repository_id: &str,
    expected_work_item_id: &str,
) -> Result<Vec<TaskOutcomeEvent>, ObserverError> {
    let text = std::str::from_utf8(bytes).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: format!("Task Outcome event stream is not valid UTF-8: {error}"),
    })?;
    let mut events = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut finding_fingerprints = BTreeSet::new();
    for (line_number, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let event: TaskOutcomeEvent =
            serde_json::from_str(line).map_err(|error| ObserverError::State {
                path: path.to_path_buf(),
                message: format!(
                    "invalid Task Outcome event at line {}: {error}",
                    line_number + 1
                ),
            })?;
        let is_finding_or_risk = matches!(event.event_type.as_str(), "finding" | "risk");
        let is_explicit_correction = matches!(
            event.event_type.as_str(),
            "event_corrected" | "event_superseded"
        ) && event.correction_of.is_some();
        let correction_relationship_valid = !matches!(
            event.event_type.as_str(),
            "event_corrected" | "event_superseded"
        ) || event.correction_of.is_some();
        let fingerprint_valid = match event.finding_fingerprint.as_deref() {
            Some(fingerprint) => valid_sha256_digest(fingerprint),
            None => !is_finding_or_risk,
        };
        let fingerprint_is_new = event
            .finding_fingerprint
            .as_ref()
            .is_none_or(|fingerprint| {
                !finding_fingerprints.contains(fingerprint) || is_explicit_correction
            });
        let projection_binding_valid = event.projection_binding.as_ref().is_none_or(|binding| {
            event.event_type == "completed"
                && binding.schema_version == 1
                && valid_sha256_digest(&binding.projection_policy_digest.to_string())
                && valid_sha256_digest(&binding.task_report_json_digest.to_string())
                && valid_sha256_digest(&binding.task_report_markdown_digest.to_string())
        });
        if event.schema_version != 1
            || event.repository_id != expected_repository_id
            || event.work_item_id != expected_work_item_id
            || event.event_id.trim().is_empty()
            || event.event_type.trim().is_empty()
            || event.timestamp.trim().is_empty()
            || event.detail.trim().is_empty()
            || !event_detail_is_safe(&event.detail)
            || ids.contains(&event.event_id)
            || event.related_event_ids.iter().any(|id| !ids.contains(id))
            || event
                .correction_of
                .as_ref()
                .is_some_and(|id| !ids.contains(id))
            || !matches!(
                event.event_type.as_str(),
                "blocked"
                    | "finding"
                    | "risk"
                    | "warning"
                    | "confirmation"
                    | "stop"
                    | "resume"
                    | "resolution"
                    | "risk-accepted"
                    | "check-pass-after-fix"
                    | "prevention"
                    | "completed"
                    | "cancelled"
                    | "recovered"
                    | "event_corrected"
                    | "event_superseded"
            )
            || !fingerprint_valid
            || !fingerprint_is_new
            || !correction_relationship_valid
            || !projection_binding_valid
        {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: format!(
                    "Task Outcome event identity or relationship is invalid at line {}",
                    line_number + 1
                ),
            });
        }
        if event
            .evidence_refs
            .iter()
            .any(|reference| reference.starts_with('/') || reference.contains(".."))
        {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: "Task Outcome event evidence reference must be repository-relative".into(),
            });
        }
        ids.insert(event.event_id.clone());
        if let Some(fingerprint) = &event.finding_fingerprint {
            finding_fingerprints.insert(fingerprint.clone());
        }
        events.push(event);
    }
    if events.is_empty() {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "Task Outcome event stream must contain at least one event".into(),
        });
    }
    Ok(events)
}

fn event_id(event_type: &str, detail: &str, timestamp: &str) -> String {
    let input = format!("{event_type}\n{detail}\n{timestamp}");
    format!("event-{}", Digest::sha256_bytes(input.as_bytes()))
}

fn append_task_outcome_event_lines(
    path: &Path,
    events: &[TaskOutcomeEvent],
) -> Result<(), ObserverError> {
    if events.is_empty() {
        return Ok(());
    }
    let needs_separator = fs::metadata(path)
        .ok()
        .filter(|metadata| metadata.len() > 0)
        .is_some_and(|_| {
            read_governance_bytes(path)
                .ok()
                .is_some_and(|bytes| !bytes.ends_with(b"\n"))
        });
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
    if needs_separator {
        file.write_all(b"\n")
            .map_err(|source| ObserverError::Read {
                path: path.to_path_buf(),
                source,
            })?;
    }
    for event in events {
        let encoded = serde_json::to_vec(event).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
        file.write_all(&encoded)
            .and_then(|_| file.write_all(b"\n"))
            .map_err(|source| ObserverError::Read {
                path: path.to_path_buf(),
                source,
            })?;
    }
    file.flush().map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })
}

fn finding_fingerprint(event_type: &str, detail: &str, evidence_refs: &[String]) -> String {
    let normalized_detail = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut refs = evidence_refs.to_vec();
    refs.sort();
    let input = format!("{event_type}\n{normalized_detail}\n{}", refs.join("\n"));
    Digest::sha256_bytes(input.as_bytes()).to_string()
}

pub(crate) fn append_task_outcome_events_with_binding(
    root: &Path,
    contract: &Contract,
    report: &TaskOutcomeReport,
    allow_recovery_retry: bool,
    projection_binding: Option<cockpit_protocol::TaskOutcomeProjectionFinishBinding>,
) -> Result<(), ObserverError> {
    append_task_outcome_events_at_with_binding(
        root,
        contract,
        report,
        allow_recovery_retry,
        &now(),
        projection_binding,
    )
}

fn append_task_outcome_events_at_with_binding(
    root: &Path,
    contract: &Contract,
    report: &TaskOutcomeReport,
    allow_recovery_retry: bool,
    timestamp: &str,
    projection_binding: Option<cockpit_protocol::TaskOutcomeProjectionFinishBinding>,
) -> Result<(), ObserverError> {
    let path = task_outcome_event_path(root, &contract.work_item_id, false);
    let mut events = if fs::symlink_metadata(&path).is_ok() {
        let existing = validate_task_outcome_events(
            root,
            &path,
            &contract.repository_id,
            &contract.work_item_id,
        )?;
        let last_completed = existing
            .iter()
            .rposition(|event| event.event_type == "completed");
        let completed_then_blocked = last_completed.is_some_and(|index| {
            existing[index + 1..]
                .iter()
                .any(|event| event.event_type == "blocked")
        });
        if existing.iter().any(|event| event.event_type == "completed")
            && !(allow_recovery_retry || completed_then_blocked)
        {
            return Err(ObserverError::State {
                path,
                message: "Task Outcome event stream already contains a completion event".into(),
            });
        }
        existing
    } else {
        Vec::new()
    };
    let original_len = events.len();
    let timestamp = timestamp.to_owned();
    let mut append = |event_type: &str, detail: &str, evidence_refs: Vec<String>| {
        let fingerprint = matches!(event_type, "finding" | "risk")
            .then(|| finding_fingerprint(event_type, detail, &evidence_refs));
        if fingerprint.as_ref().is_some_and(|fingerprint| {
            events
                .iter()
                .any(|event| event.finding_fingerprint.as_ref() == Some(fingerprint))
        }) {
            return;
        }
        let id = format!(
            "{}-{}",
            event_id(event_type, detail, &timestamp),
            events.len()
        );
        events.push(TaskOutcomeEvent {
            schema_version: 1,
            event_id: id,
            repository_id: contract.repository_id.clone(),
            work_item_id: contract.work_item_id.clone(),
            event_type: event_type.into(),
            timestamp: timestamp.clone(),
            detail: detail.into(),
            evidence_refs,
            related_event_ids: events
                .last()
                .map(|event: &TaskOutcomeEvent| vec![event.event_id.clone()])
                .unwrap_or_default(),
            correction_of: None,
            finding_fingerprint: fingerprint,
            projection_binding: (event_type == "completed")
                .then(|| projection_binding.clone())
                .flatten(),
        });
    };
    append(
        "completed",
        report
            .sections
            .outcome_summary
            .first()
            .map(|claim| claim.text.as_str())
            .unwrap_or("Task Outcome report generated."),
        report.bindings.evidence_refs.clone(),
    );
    for claim in &report.sections.findings {
        append("finding", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.risks {
        append("risk", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.warnings {
        append("warning", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.forced_stops {
        append("stop", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.resolutions {
        append("resolution", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.recurrence_prevention {
        append("prevention", &claim.text, claim.evidence_refs.clone());
    }
    for claim in &report.sections.avoided_impact {
        if !claim.inference {
            append(
                "check-pass-after-fix",
                &claim.text,
                claim.evidence_refs.clone(),
            );
        }
    }
    for claim in &report.sections.residual_risks {
        append("risk", &claim.text, claim.evidence_refs.clone());
    }
    append_task_outcome_event_lines(&path, &events[original_len..])
}

fn task_outcome_markdown(report: &TaskOutcomeReport) -> String {
    task_outcome_markdown_with_usage(report, true)
}

pub(crate) fn task_outcome_markdown_legacy_v1(report: &TaskOutcomeReport) -> String {
    task_outcome_markdown_with_usage(report, false)
}

pub(crate) fn task_outcome_markdown_legacy_for_runtime(
    report: &TaskOutcomeReport,
    fixed_runtime_version: &str,
) -> Result<String, String> {
    let mut markdown = task_outcome_markdown_legacy_v1(report);
    match fixed_runtime_version {
        "0.2.85" | "0.2.87" | "0.2.89" | "0.2.90" | "0.2.91" | "0.2.99" | "0.2.100" => {
            markdown.push('\n');
        }
        "1.0.0" | "1.0.1" => {}
        _ => {
            return Err(
                "legacy Task Outcome producer Runtime has no supported Markdown renderer".into(),
            );
        }
    }
    Ok(markdown)
}

fn task_outcome_markdown_with_usage(report: &TaskOutcomeReport, include_usage: bool) -> String {
    let mut output = format!(
        "# Task Outcome Report\n\n- Work Item: `{}`\n- Status: `{}`\n- Human status color: `{}`\n\n",
        report.work_item_id,
        outcome_state_name(&report.status),
        serde_json::to_string(&report.human_status_color)
            .unwrap_or_else(|_| "unknown".into())
            .trim_matches('"')
    );
    let sections = [
        ("Outcome summary", &report.sections.outcome_summary),
        ("Task overview", &report.sections.task_overview),
        ("Delivered changes", &report.sections.delivered_changes),
        ("Findings", &report.sections.findings),
        ("Risks", &report.sections.risks),
        ("Warnings", &report.sections.warnings),
        ("Limitations", &report.sections.limitations),
        ("Interventions", &report.sections.interventions),
        ("Forced stops", &report.sections.forced_stops),
        ("Resolutions", &report.sections.resolutions),
        (
            "Recurrence prevention",
            &report.sections.recurrence_prevention,
        ),
        ("Avoided impact", &report.sections.avoided_impact),
        ("Residual risks", &report.sections.residual_risks),
        ("Human decisions", &report.sections.human_decisions),
        ("Evidence", &report.sections.evidence),
    ];
    for (title, claims) in sections {
        output.push_str(&format!("## {title}\n\n"));
        if claims.is_empty() {
            output.push_str("- None\n\n");
            continue;
        }
        for claim in claims {
            let provenance = if claim.inference { " (inference)" } else { "" };
            output.push_str(&format!("- {}{}\n", claim.text, provenance));
        }
        output.push('\n');
    }
    if include_usage {
        output.push_str("## Usage\n\n");
        for item in outcome_render::localized_report_usage_items(Some(report), "en") {
            output.push_str(&format!("- {item}\n"));
        }
        output.push('\n');
    }
    if let Some(gate) = &report.failed_gate {
        output.push_str(&format!("## Failed gate\n\n- {gate}\n\n"));
    }
    if let Some(recovery) = &report.recovery_condition {
        output.push_str(&format!("## Recovery condition\n\n- {recovery}\n\n"));
    }
    while output.ends_with('\n') {
        output.pop();
    }
    output.push('\n');
    output
}

fn write_task_outcome_artifacts(
    root: &Path,
    work_item_id: &str,
    report: &TaskOutcomeReport,
    replace_existing: bool,
) -> Result<(Digest, Digest), ObserverError> {
    write_task_outcome_artifacts_with(root, work_item_id, report, replace_existing, None)
}

fn write_task_outcome_artifacts_with(
    root: &Path,
    work_item_id: &str,
    report: &TaskOutcomeReport,
    replace_existing: bool,
    generation: Option<&LifecycleLockGuard>,
) -> Result<(Digest, Digest), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let report_value = serde_json::to_value(report).map_err(|error| ObserverError::State {
        path: active.clone(),
        message: error.to_string(),
    })?;
    let report_bytes =
        serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
            path: active.clone(),
            message: error.to_string(),
        })?;
    let markdown = task_outcome_markdown(report);
    let json_digest = Digest::sha256_bytes(&report_bytes);
    let markdown_digest = Digest::sha256_bytes(markdown.as_bytes());
    let json_path = active.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    for path in [&json_path, &markdown_path] {
        if fs::symlink_metadata(path).is_ok()
            && (!replace_existing || !is_regular_non_symlink(path)?)
        {
            return Err(ObserverError::State {
                path: path.clone(),
                message: "Task Outcome report artifact already exists".into(),
            });
        }
    }
    if let Some(generation) = generation {
        generation.project_verification(&json_path, &report_bytes)?;
        generation.project_verification(&markdown_path, markdown.as_bytes())?;
        return Ok((json_digest, markdown_digest));
    }
    atomic_write(&json_path, &report_bytes)?;
    if let Err(error) = atomic_write(&markdown_path, markdown.as_bytes()) {
        let _ = fs::remove_file(&json_path);
        return Err(error);
    }
    Ok((json_digest, markdown_digest))
}

fn outcome_v2_internal(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal_with_snapshot(root, work_item_id, current_runtime, None)
}

fn outcome_v2_internal_with_snapshot(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
) -> Result<OutcomeV2, ObserverError> {
    lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        outcome_v2_in_view(root, work_item_id, current_runtime, snapshot_override)
    })
}

fn outcome_v2_in_view(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal_with_snapshot_and_hook(
        root,
        work_item_id,
        current_runtime,
        snapshot_override,
        &mut || {},
    )
}

#[cfg(test)]
fn outcome_v2_internal_with_archive_hook(
    root: &Path,
    work_item_id: &str,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal_with_snapshot_and_hook(
        root,
        work_item_id,
        None,
        None,
        after_outer_digest_checks,
    )
}

fn outcome_v2_internal_with_snapshot_and_hook(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<OutcomeV2, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let contract_path = [
        active.join(format!("{work_item_id}.contract.json")),
        archive.join(format!("{work_item_id}.contract.json")),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .ok_or_else(|| ObserverError::State {
        path: active.join(format!("{work_item_id}.contract.json")),
        message: "work item contract not found".into(),
    })?;
    let contract = read_contract(&contract_path)?;
    let effective_resource_context = effective_resource_context(&root, work_item_id, &contract)?;
    let mut _owned_snapshot = None;
    let snapshot;
    let provided_snapshot_digest = snapshot_override.map(|(_, digest)| digest.clone());
    if let Some((provided_snapshot, _)) = snapshot_override {
        snapshot = provided_snapshot;
    } else {
        let git =
            cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
        let captured_snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        _owned_snapshot = Some(captured_snapshot);
        snapshot = _owned_snapshot.as_ref().expect("captured snapshot");
    }
    let evidence_ref = format!(".ai/evidence/{work_item_id}.verification.json");
    let archived = contract_path
        .parent()
        .is_some_and(|path| path.ends_with("archive"));
    let retirement_state = if archived {
        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
        read_json(&manifest_path)
            .ok()
            .and_then(|manifest| manifest.get("state").cloned())
            .and_then(|state| state.as_str().map(str::to_owned))
            .filter(|state| matches!(state.as_str(), "retired" | "replaced"))
    } else {
        None
    };
    let legacy = legacy_verification_evidence(&root, work_item_id);
    let historical_runtime = archived
        && current_runtime.is_some()
        && verification_evidence_state_in_view(&root, &contract, snapshot, true, None)?
            == EvidenceState::Complete
        && verification_evidence_state_in_view(&root, &contract, snapshot, true, current_runtime)?
            != EvidenceState::Complete;
    let archived_revalidation = if archived {
        let decision = load_recovery_decision(&root, work_item_id, current_runtime)
            .ok()
            .flatten();
        decision.filter(|decision| {
            decision.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
                && decision
                    .current_contract_digest
                    .as_ref()
                    .is_some_and(|digest| {
                        contract_digest(&contract_path).ok().as_ref() == Some(digest)
                    })
                && decision
                    .current_contract_digest
                    .as_ref()
                    .is_some_and(|digest| digest != &decision.predecessor_contract_digest)
                && decision
                    .predecessor_verification_evidence_digest
                    .as_ref()
                    .is_some_and(|evidence_digest| {
                        validate_archived_revalidation_evidence(
                            &root,
                            work_item_id,
                            &decision.predecessor_contract_digest,
                            evidence_digest,
                        )
                        .is_ok()
                    })
        })
    } else {
        None
    };
    let historical = legacy
        || historical_runtime
        || archived_revalidation.is_some()
        || retirement_state.is_some();
    let evidence_state = if historical {
        None
    } else {
        Some(verification_evidence_state_in_view(
            &root,
            &contract,
            snapshot,
            archived,
            current_runtime,
        )?)
    };
    let (mut state, mut decision_state, mut summary, mut evidence_unknown) = if historical {
        (
            OutcomeState::NotReady,
            DecisionState::Yellow,
            if retirement_state.is_some() {
                "This Work Item was retired or replaced; its original bytes were preserved and were not revalidated as a current result."
            } else if legacy {
                "Historical verification evidence uses a legacy schema and is not revalidated as a current result."
            } else if archived_revalidation.is_some() {
                "The archived Contract was reviewed and amended; historical evidence is preserved while a successor revalidates the current Contract."
            } else {
                "Historical verification evidence was produced by an older Runtime and is not revalidated as a current result."
            },
            Some(if retirement_state.is_some() {
                "retired_or_replaced"
            } else if legacy {
                "legacy_evidence_historical"
            } else if archived_revalidation.is_some() {
                "contract_amendment_revalidation_pending"
            } else {
                "historical_evidence_not_revalidated"
            }),
        )
    } else {
        match evidence_state.expect("non-legacy evidence state exists") {
            EvidenceState::Complete => (
                OutcomeState::Verified,
                DecisionState::Green,
                "Verification evidence is valid; user-visible benefit remains explicitly unknown.",
                None,
            ),
            EvidenceState::Missing => (
                OutcomeState::NotReady,
                DecisionState::Yellow,
                "No verification evidence is present; outcome is not ready.",
                Some("verification_evidence_missing"),
            ),
            EvidenceState::Stale => (
                OutcomeState::NotReady,
                DecisionState::Yellow,
                "Verification evidence is stale for the current repository snapshot; outcome is not ready.",
                Some("evidence_stale"),
            ),
            EvidenceState::Contradictory => (
                OutcomeState::Unknown,
                DecisionState::Red,
                "Verification evidence is contradictory or identity-bound to another context; outcome is stopped.",
                Some("evidence_contradictory"),
            ),
            EvidenceState::Unknown => (
                OutcomeState::Unknown,
                DecisionState::Red,
                "Verification evidence could not be validated; outcome is stopped.",
                Some("evidence_unknown"),
            ),
        }
    };
    let (recovery_decision, recovery_decision_invalid) =
        match load_recovery_decision(&root, work_item_id, current_runtime) {
            Ok(decision) => (decision, false),
            Err(_) => (None, true),
        };
    let mut frozen_archived_task_report: Option<TaskOutcomeReport> = None;
    let mut frozen_archived_summary: Option<serde_json::Value> = None;
    let mut frozen_archive_manifest: Option<(serde_json::Value, bool)> = None;
    if archived {
        let archive_manifest = root
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json"));
        let archived_outcome = root
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.outcome.json"));
        let report_present = read_json(&archived_outcome)
            .ok()
            .and_then(|value| value.get("taskOutcomeReport").cloned())
            .is_some();
        let manifest = read_json(&archive_manifest).ok();
        if report_present {
            let verified_archive = manifest.as_ref().map(|manifest| {
                verify_archive_manifest_with_report_options_and_hook(
                    &root,
                    work_item_id,
                    manifest,
                    None,
                    after_outer_digest_checks,
                )
                .or_else(|_| {
                    recovery_decision
                        .as_ref()
                        .filter(|decision| {
                            decision.decision == "supersede"
                                && decision.predecessor_archive_manifest_digest.is_some()
                        })
                        .ok_or_else(|| ObserverError::State {
                            path: archive_manifest.clone(),
                            message: "historical supersede recovery is unavailable".into(),
                        })
                        .and_then(|decision| {
                            verify_historical_supersede_manifest_with_report(
                                &root,
                                work_item_id,
                                manifest,
                                decision,
                            )
                        })
                })
            });
            let verified_archive = verified_archive.and_then(Result::ok);
            if verified_archive
                .as_ref()
                .is_none_or(|verified| verified.task_outcome_report.is_none())
            {
                state = OutcomeState::Unknown;
                decision_state = DecisionState::Red;
                summary = "Archived Task Outcome evidence is malformed or not bound to the archive manifest; outcome is stopped.";
                evidence_unknown = Some("outcome_report_invalid");
            } else {
                let verified = verified_archive.expect("verified archive result was checked above");
                frozen_archived_summary = Some(verified.archived_summary);
                frozen_archive_manifest = Some((verified.archive_manifest, true));
                frozen_archived_task_report = verified.task_outcome_report;
            }
        } else {
            frozen_archive_manifest = manifest.map(|manifest| (manifest, false));
        }
    }
    let finalization_pending = archived
        && !historical
        && effective_resource_context.is_some()
        && verify_resource_finalization_internal(&root, work_item_id, current_runtime).is_err();
    if finalization_pending && state == OutcomeState::Verified {
        decision_state = DecisionState::Yellow;
        summary = "Archived verification is valid, but provider finalization evidence is missing or invalid; cleanup remains pending.";
        evidence_unknown = Some("resource_finalization_pending");
    }
    let close_decision_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let closed_usage_validation =
        usage::validate_existing_frozen_usage_and_report(&root, work_item_id);
    let frozen_closed_task_report = if archived
        && closed_usage_validation.is_ok()
        && close_decision_is_valid_for_status(&root, work_item_id, &contract.repository_id)
    {
        validated_close_task_report(&closed_usage_validation)
    } else {
        None
    };
    let frozen_usage_invalid = archived && closed_usage_validation.is_err();
    let close_pending = archived
        && (frozen_usage_invalid
            || (!historical
                && !close_decision_is_valid_for_status(
                    &root,
                    work_item_id,
                    &contract.repository_id,
                )));
    if close_pending && (state == OutcomeState::Verified || frozen_usage_invalid) {
        decision_state = DecisionState::Yellow;
        summary = if frozen_usage_invalid {
            "Archived evidence is preserved, but the frozen close usage report is invalid; terminal handoff remains blocked."
        } else {
            "Archived verification is valid, but the required human close decision is missing or invalid; authorization remains pending."
        };
        evidence_unknown = Some(if frozen_usage_invalid {
            "frozen_usage_invalid"
        } else if fs::symlink_metadata(&close_decision_path).is_ok() {
            "close_decision_invalid"
        } else {
            "close_decision_pending"
        });
    }
    let current_summary_path = active.join(format!("{work_item_id}.summary.json"));
    let current_summary = read_json(&current_summary_path).ok();
    let continuity_managed = current_summary.as_ref().is_some_and(|summary| {
        !summary["activationContinuity"].is_null() || !summary["activationRecovery"].is_null()
    }) || ["activation-transition", "activation-recovery"].iter().any(
        |suffix| {
            fs::symlink_metadata(root.join(format!(".ai/evidence/{work_item_id}.{suffix}"))).is_ok()
        },
    );
    if !archived && continuity_managed {
        let history = contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?;
        let digest = contract_digest(&contract_path)?;
        contract_amendment::validate_transition_chain(
            &root,
            work_item_id,
            &history,
            Some(&digest),
        )?;
    }
    let recovery_projection_reconciled = if !archived {
        current_summary
            .as_ref()
            .and_then(|summary| summary["verificationRecoveryReconciled"].as_str())
            .is_some_and(|marker| {
                let evidence_path = root
                    .join(".ai/evidence")
                    .join(format!("{work_item_id}.verification.json"));
                let Some(evidence) = read_json(&evidence_path).ok() else {
                    return false;
                };
                let Ok(digest) = cockpit_protocol::digest_json(&evidence) else {
                    return false;
                };
                marker == digest.to_string()
                    && verification_evidence_state_in_view(
                        &root,
                        &contract,
                        snapshot,
                        false,
                        current_runtime,
                    )
                    .is_ok_and(|state| state == EvidenceState::Complete)
            })
    } else {
        false
    };
    let persisted_failure = if !archived && !recovery_projection_reconciled {
        let path = active.join(format!("{work_item_id}.outcome.json"));
        is_regular_non_symlink(&path)
            .ok()
            .filter(|valid| *valid)
            .and_then(|_| read_json(&path).ok())
            .and_then(|value| {
                if value.get("state").and_then(serde_json::Value::as_str) != Some("blocked")
                    || value.get("workItemId").and_then(serde_json::Value::as_str)
                        != Some(work_item_id)
                    || value
                        .get("repositoryId")
                        .and_then(serde_json::Value::as_str)
                        != Some(contract.repository_id.as_str())
                {
                    return None;
                }
                let gate = value
                    .get("failedGate")
                    .and_then(serde_json::Value::as_str)?;
                let recovery = value
                    .get("recoveryCondition")
                    .and_then(serde_json::Value::as_str)?;
                Some((gate.to_owned(), recovery.to_owned()))
            })
    } else {
        None
    };
    if persisted_failure.is_some() {
        state = OutcomeState::Unknown;
        decision_state = DecisionState::Red;
        summary = "A lifecycle gate failed; completion is not claimed and the Work Item remains recoverable.";
        evidence_unknown = Some("lifecycle_gate_failed");
    }
    if recovery_decision_invalid {
        state = OutcomeState::Unknown;
        decision_state = DecisionState::Red;
        summary = "Recovery decision evidence is malformed, foreign, stale, or not bound to the current predecessor; outcome is stopped.";
        evidence_unknown = Some(RECOVERY_DECISION_INVALID);
    }
    let historical_status = if historical {
        Some(if let Some(state) = retirement_state.as_deref() {
            state.to_owned()
        } else if legacy {
            "legacy".to_owned()
        } else if archived_revalidation.is_some() {
            "contract_amendment_revalidation".to_owned()
        } else {
            "runtime_historical".to_owned()
        })
    } else {
        recovery_decision
            .as_ref()
            .filter(|decision| decision.decision == "supersede")
            .map(|_| "superseded".to_owned())
    };
    if historical_status.as_deref() == Some("superseded") {
        state = OutcomeState::Unknown;
        decision_state = DecisionState::Yellow;
        summary = "This Work Item was superseded as historical evidence; its original bytes were preserved and were not revalidated as a current result.";
        evidence_unknown = Some("historical_evidence_not_current");
    }
    let current_attempt = current_verification_attempt_projection(
        &root,
        work_item_id,
        &contract_path,
        snapshot,
        current_runtime,
    )?;
    let mut unknowns = vec!["user_visible_benefit_not_declared".into()];
    if decision_state == DecisionState::Green
        && read_json(&root.join(&evidence_ref))
            .ok()
            .is_some_and(|evidence| {
                evidence["receipt"]["executionRecords"]
                    .as_array()
                    .is_some_and(|records| {
                        records.iter().any(|record| {
                            record["unmanagedDescendantsUnproved"].as_bool() == Some(true)
                        })
                    })
            })
    {
        summary = "Verification passed for WI-managed processes; unregistered escaped descendants were not proved to exit.";
        unknowns.push("unmanaged_descendant_closure_unproved".into());
    }
    if let Some(code) = evidence_unknown {
        unknowns.push(code.into());
    }
    if let Some(attempt) = current_attempt.as_ref()
        && attempt.state == "formal_receipt_rejected"
    {
        let code = attempt.diagnostic_code.as_deref().unwrap_or("unknown");
        let message = attempt
            .diagnostic_message
            .as_deref()
            .unwrap_or("diagnostic unavailable");
        unknowns.push(format!(
            "verification_attempt_formal_receipt_rejected:{}:{}:{}:snapshot={}:evidence={}",
            attempt.attempt_id, code, message, attempt.snapshot_digest, attempt.path
        ));
    }
    if let Some(attempt) = current_attempt.as_ref()
        && attempt.state == "cleanup_unknown"
    {
        unknowns.push(format!(
            "verification_attempt_cleanup_unknown:{}:{}:snapshot={}:evidence={}",
            attempt.command_result.as_deref().unwrap_or("unknown"),
            attempt.attempt_id,
            attempt.snapshot_digest,
            attempt.path
        ));
    }
    if contract.acceptance_criteria.is_empty() {
        unknowns.push("acceptanceCriteria".into());
    }
    unknowns.sort();
    unknowns.dedup();
    let mut outcome_evidence_refs = vec![evidence_ref.clone()];
    if let Some(attempt) = current_attempt.as_ref() {
        outcome_evidence_refs.push(attempt.path.clone());
    }
    let report = HumanBenefitReport {
        state: OutcomeState::Unknown,
        user_visible_changes: Vec::new(),
        affected_users: Vec::new(),
        unknowns: vec!["user_visible_benefit_not_declared".into()],
        evidence_refs: outcome_evidence_refs.clone(),
    };
    let summary_path = contract_path
        .parent()
        .map(|parent| parent.join(format!("{work_item_id}.summary.json")));
    let summary_value = if archived {
        frozen_archived_summary.or_else(|| {
            summary_path
                .as_deref()
                .and_then(|path| read_json(path).ok())
        })
    } else {
        summary_path
            .as_deref()
            .and_then(|path| read_json(path).ok())
    };
    if let Some(summary) = summary_value.as_ref()
        && let Some(ledger) = summary.get("processCleanup")
    {
        match ledger.get("entries").and_then(serde_json::Value::as_array) {
            Some(entries)
                if entries
                    .iter()
                    .any(|entry| entry["state"] != "direct_child_reaped") =>
            {
                unknowns.push("wi_process_cleanup_unresolved".into());
            }
            None => unknowns.push("wi_process_cleanup_record_invalid".into()),
            _ => {}
        }
        unknowns.sort();
        unknowns.dedup();
    }
    if summary_value.as_ref().is_some_and(|summary| {
        summary["activationRecovery"]["historicalTransitionAuthentication"] == "unknown"
    }) {
        unknowns.push("historical_transition_authentication_unknown".into());
        unknowns.sort();
        unknowns.dedup();
    }
    let current_task_report = task_outcome_report(TaskOutcomeReportInput {
        root: &root,
        contract_path: &contract_path,
        contract: &contract,
        summary: summary_value.as_ref(),
        snapshot_digest: provided_snapshot_digest.or_else(|| snapshot_digest(snapshot).ok()),
        state: state.clone(),
        decision_state: decision_state.clone(),
        summary_text: summary,
        unknowns: &unknowns,
        evidence_ref: &evidence_ref,
        failed_gate_override: persisted_failure.as_ref().map(|(gate, _)| gate.as_str()),
        recovery_condition_override: persisted_failure
            .as_ref()
            .map(|(_, recovery)| recovery.as_str()),
        historical,
        usage_cutoff: None,
        closed_usage_validation: Some(&closed_usage_validation),
    })?;
    let mut task_report = if frozen_usage_invalid {
        current_task_report
    } else {
        frozen_closed_task_report
            .or(frozen_archived_task_report)
            .unwrap_or(current_task_report)
    };
    if archived && let Some((manifest, verified)) = frozen_archive_manifest.as_ref() {
        resolve_archived_task_report_references(
            &root,
            work_item_id,
            manifest,
            !*verified,
            &mut task_report,
        )?;
    }
    let failed_gate = task_report.failed_gate.clone();
    let recovery_condition = task_report.recovery_condition.clone();
    Ok(OutcomeV2 {
        schema_version: 2,
        repository_id: contract.repository_id,
        work_item_id: work_item_id.into(),
        state,
        decision_state: Some(decision_state),
        summary: summary.into(),
        acceptance_results: contract.acceptance_criteria,
        unknowns,
        evidence_refs: outcome_evidence_refs,
        human_benefit_report: report,
        task_outcome_report: Some(task_report),
        failed_gate,
        recovery_condition,
        recovery_decision,
        historical_status,
        governance_reasons: Vec::new(),
        finalization: None,
    })
}

pub fn capability_truth_registry(root: &Path) -> Result<CapabilityTruthRegistry, ObserverError> {
    capability_truth_registry_internal(root, None)
}

pub fn capability_truth_registry_with_runtime(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<CapabilityTruthRegistry, ObserverError> {
    capability_truth_registry_internal(root, Some(runtime))
}

fn capability_truth_registry_internal(
    root: &Path,
    runtime: Option<&RuntimeContext>,
) -> Result<CapabilityTruthRegistry, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let observation = observe(&root, &snapshot)?;
    let profile_path = root.join(".ai/project.json");
    let profile_is_regular = fs::symlink_metadata(&profile_path)
        .ok()
        .is_some_and(|metadata| metadata.file_type().is_file());
    let expected_repository_id = repository_id(&root).to_string();
    let (profile, profile_unknown) = if !profile_is_regular {
        (None, Some("project_profile_missing".to_string()))
    } else {
        match read_json(&profile_path)
            .ok()
            .and_then(|value| serde_json::from_value::<AttachedProfile>(value).ok())
        {
            Some(profile) if profile.repository_id == expected_repository_id => {
                (Some(profile), None)
            }
            Some(_) => (None, Some("project_profile_repository_mismatch".into())),
            None => (None, Some("project_profile_invalid".into())),
        }
    };
    let snapshot_ref = snapshot_digest(&snapshot)?.to_string();
    let mut capabilities = Vec::new();
    for language in &observation.languages {
        let capability = format!("language:{language:?}").to_ascii_lowercase();
        capabilities.push(CapabilityTruth {
            capability,
            state: TruthState::Observed,
            confidence: CapabilityConfidence::High,
            source: FactOrigin::Observed,
            evidence_refs: vec![format!("repository-snapshot:{snapshot_ref}")],
            verification: None,
            unknowns: Vec::new(),
        });
    }
    for build_system in &observation.build_systems {
        let capability = format!("build:{build_system:?}").to_ascii_lowercase();
        capabilities.push(CapabilityTruth {
            capability,
            state: TruthState::Observed,
            confidence: CapabilityConfidence::High,
            source: FactOrigin::Observed,
            evidence_refs: vec![format!("repository-snapshot:{snapshot_ref}")],
            verification: None,
            unknowns: Vec::new(),
        });
    }
    for command in &observation.quality_commands {
        let key = format!(
            "verification:{} {}",
            command.program,
            command.args.join(" ")
        );
        let confirmed = profile
            .as_ref()
            .is_some_and(|profile| profile.tests.iter().any(|test| test == command));
        capabilities.push(CapabilityTruth {
            capability: key,
            state: if confirmed {
                TruthState::Verified
            } else {
                TruthState::Observed
            },
            confidence: if confirmed {
                CapabilityConfidence::High
            } else {
                CapabilityConfidence::Medium
            },
            source: if confirmed {
                FactOrigin::Declared
            } else {
                FactOrigin::Observed
            },
            evidence_refs: vec![
                ".ai/project.json".into(),
                format!("repository-snapshot:{snapshot_ref}"),
            ],
            verification: confirmed.then(|| "project-profile-confirmed".into()),
            unknowns: if confirmed {
                Vec::new()
            } else if let Some(unknown) = &profile_unknown {
                vec![unknown.clone()]
            } else {
                vec!["command_not_profile_confirmed".into()]
            },
        });
    }
    capabilities.sort_by(|left, right| left.capability.cmp(&right.capability));
    capabilities.dedup_by(|left, right| left.capability == right.capability);
    let unknown_runtime_digest = Digest::sha256_bytes(b"runtime_identity_not_supplied");
    let runtime_version = runtime
        .map(|value| value.runtime_version.clone())
        .unwrap_or_else(|| "unknown".into());
    let runtime_digest = runtime
        .map(|value| value.runtime_digest.clone())
        .unwrap_or_else(|| unknown_runtime_digest.clone());
    let interface_path = root.join(".ai/agent-interface.json");
    let interface_is_regular = fs::symlink_metadata(&interface_path)
        .ok()
        .is_some_and(|metadata| metadata.file_type().is_file());
    let (interface_valid, interface_unknown) = if !interface_is_regular {
        (false, Some("agent_interface_missing".to_string()))
    } else {
        match read_json(&interface_path)
            .ok()
            .and_then(|value| serde_json::from_value::<AgentInterfaceManifest>(value).ok())
        {
            Some(manifest) if manifest.repository_id != expected_repository_id => {
                (false, Some("agent_interface_repository_mismatch".into()))
            }
            Some(manifest)
                if manifest.protocol_version != cockpit_protocol::PROTOCOL_VERSION
                    || manifest.root_binding.binding_type != "manifest-parent"
                    || !manifest.interfaces.cli.available =>
            {
                (false, Some("agent_interface_invalid".into()))
            }
            Some(_) => (true, None),
            None => (false, Some("agent_interface_invalid".into())),
        }
    };
    let state = if runtime.is_some() && interface_valid {
        AdopterCapabilityState::RepositoryBound
    } else {
        AdopterCapabilityState::Unknown
    };
    let runtime_ref = format!("runtime:{runtime_digest}");
    let mut adopter_unknowns = if runtime.is_some() {
        Vec::new()
    } else {
        vec!["runtime_identity_not_supplied".into()]
    };
    if let Some(unknown) = interface_unknown {
        adopter_unknowns.push(unknown);
    }
    adopter_unknowns.sort();
    adopter_unknowns.dedup();
    let mut registry_unknowns = adopter_unknowns.clone();
    if let Some(unknown) = profile_unknown {
        registry_unknowns.push(unknown);
    }
    registry_unknowns.sort();
    registry_unknowns.dedup();
    let mut adopter_capabilities = [
        "capability_manifest",
        "governance_cost_metrics",
        "implementation_knowledge_query",
        "implementation_knowledge_reports",
        "repository_observe",
        "repository_status",
        "work_item_status_aggregation",
        "work_item_status_interface",
    ]
    .into_iter()
    .map(|id| AdopterCapabilityTruth {
        id: id.into(),
        state: state.clone(),
        ownership: CapabilityOwnership::Runtime,
        adopter_facing: true,
        evidence_refs: vec![runtime_ref.clone(), ".ai/agent-interface.json".into()],
        unknowns: adopter_unknowns.clone(),
    })
    .collect::<Vec<_>>();
    adopter_capabilities.sort_by(|left, right| left.id.cmp(&right.id));
    let mut exclusions = [
        ("codeql", CapabilityOwnership::ExternalProvider),
        (
            "digital_signing",
            CapabilityOwnership::AdopterOrReleaseDomain,
        ),
        (
            "enterprise_iam",
            CapabilityOwnership::AdopterOrReleaseDomain,
        ),
        ("external_audit", CapabilityOwnership::ExternalProvider),
        ("hosted_ci", CapabilityOwnership::ExternalProvider),
        (
            "production_sandbox",
            CapabilityOwnership::AdopterOrReleaseDomain,
        ),
        ("provenance", CapabilityOwnership::AdopterOrReleaseDomain),
        ("sbom", CapabilityOwnership::AdopterOrReleaseDomain),
    ]
    .into_iter()
    .map(|(id, ownership)| CapabilityExclusion {
        id: id.into(),
        ownership,
        reason: "External evidence is not proven by this repository-local Runtime projection."
            .into(),
    })
    .collect::<Vec<_>>();
    exclusions.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(CapabilityTruthRegistry {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        snapshot_digest: snapshot_digest(&snapshot)?,
        runtime_version,
        runtime_digest,
        capabilities,
        adopter_capabilities,
        exclusions,
        unknowns: registry_unknowns,
        project_governance: Some(project_governance_projection(&root, &snapshot)?),
    })
}

pub fn performance_diagnosis(
    root: &Path,
    work_item_id: Option<&str>,
) -> Result<PerformanceDiagnosis, ObserverError> {
    let total_start = Instant::now();
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let mut phases = Vec::new();
    let identity_start = Instant::now();
    let repository = repository_id(&root);
    phases.push(PerformancePhase {
        name: "identity".into(),
        elapsed_ns: identity_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let git_start = Instant::now();
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    phases.push(PerformancePhase {
        name: "git_snapshot".into(),
        elapsed_ns: git_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let mut cost = GovernanceCost {
        snapshot_git_calls: snapshot.git_calls,
        snapshot_files_read: snapshot.files_read,
        snapshot_files_hashed: snapshot.files_hashed,
        verification_runs: 0,
        verification_nodes_executed: 0,
        verification_nodes_reused: 0,
        elapsed_ms: 0,
    };
    let mut evidence_refs = vec!["repository-snapshot".into()];
    let mut unknowns = Vec::new();
    let mut read_bytes = snapshot.bytes_read;
    let mut hashed_bytes = snapshot.bytes_hashed;
    let read_hash_start = Instant::now();
    let mut evidence_bytes = None;
    if let Some(work_item_id) = work_item_id {
        let path = root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json"));
        match read_governance_bytes(&path) {
            Ok(bytes) => {
                let digest = Digest::sha256_bytes(&bytes);
                read_bytes = read_bytes.saturating_add(bytes.len() as u64);
                hashed_bytes = hashed_bytes.saturating_add(bytes.len() as u64);
                evidence_bytes = Some((bytes, digest));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                unknowns.push("verification_receipt_missing".into())
            }
            Err(_) => unknowns.push("verification_receipt_unreadable".into()),
        }
    } else {
        unknowns.push("work_item_not_selected".into());
    }
    phases.push(PerformancePhase {
        name: "read_hash".into(),
        elapsed_ns: read_hash_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let parse_start = Instant::now();
    if let (Some((bytes, _digest)), Some(work_item_id)) = (evidence_bytes.as_ref(), work_item_id) {
        match serde_json::from_slice::<serde_json::Value>(bytes) {
            Ok(evidence) => {
                cost.verification_runs = 1;
                let receipt = evidence.get("receipt").unwrap_or(&evidence);
                cost.verification_nodes_executed =
                    receipt["nodesExecuted"].as_u64().unwrap_or(0) as usize;
                cost.verification_nodes_reused =
                    receipt["nodesReused"].as_u64().unwrap_or(0) as usize;
                cost.elapsed_ms = receipt["elapsedMs"].as_u64().unwrap_or(0) as u128;
                evidence_refs.push(format!(".ai/evidence/{work_item_id}.verification.json"));
            }
            Err(_) => unknowns.push("verification_receipt_invalid".into()),
        }
    }
    phases.push(PerformancePhase {
        name: "parse".into(),
        elapsed_ns: parse_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let governance_start = Instant::now();
    let mut projected_outcome = None;
    if let Some(work_item_id) = work_item_id {
        if validate_work_item_governance_controls(&root, work_item_id).is_err() {
            unknowns.push("governance_projection_unavailable".into());
        }
        if let Ok(snapshot_digest) = snapshot_digest(&snapshot) {
            match outcome_v2_internal_with_snapshot(
                &root,
                work_item_id,
                None,
                Some((&snapshot, &snapshot_digest)),
            ) {
                Ok(outcome) => projected_outcome = Some(outcome),
                Err(_) => unknowns.push("outcome_projection_unavailable".into()),
            }
        } else {
            unknowns.push("snapshot_digest_unavailable".into());
        }
    }
    phases.push(PerformancePhase {
        name: "governance".into(),
        elapsed_ns: governance_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let projection_start = Instant::now();
    if let Some(outcome) = projected_outcome.as_ref()
        && serde_json::to_vec(outcome).is_err()
    {
        unknowns.push("outcome_serialization_failed".into());
    }
    if serde_json::to_vec(&snapshot).is_err() {
        unknowns.push("snapshot_serialization_failed".into());
    }
    phases.push(PerformancePhase {
        name: "projection_serialization".into(),
        elapsed_ns: projection_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    unknowns.push("child_process_count_unavailable_runtime_internal".into());
    let total_elapsed_ns = total_start.elapsed().as_nanos();
    for phase in &mut phases {
        phase.parent = Some("runtime_total".into());
    }
    phases.push(PerformancePhase {
        name: "runtime_total".into(),
        elapsed_ns: total_elapsed_ns,
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let mut bottlenecks = Vec::new();
    if cost.snapshot_files_hashed > 1000 {
        bottlenecks.push("snapshot_hashing".into());
    }
    if cost.verification_nodes_executed > 0 && cost.verification_nodes_reused == 0 {
        bottlenecks.push("verification_reuse_not_observed".into());
    }
    let state = if unknowns.is_empty() {
        DiagnosisState::Known
    } else {
        DiagnosisState::Unknown
    };
    Ok(PerformanceDiagnosis {
        schema_version: 1,
        repository_id: repository.to_string(),
        work_item_id: work_item_id.map(str::to_owned),
        state,
        cost,
        bottlenecks,
        unknowns,
        evidence_refs,
        phases,
        counters: PerformanceCounters {
            read_bytes: Some(read_bytes),
            hashed_bytes: Some(hashed_bytes),
            git_calls: Some(snapshot.git_calls.saturating_add(1)),
            child_processes: None,
        },
        measurement_scope: format!(
            "runtime_internal; total_elapsed_ms={}",
            total_elapsed_ns / 1_000_000
        ),
    })
}

fn read_work_item_intelligence(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<WorkItemIntelligence>, ObserverError> {
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.intelligence.json"));
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path,
                message: "Work Item intelligence sidecar must not be a symlink".into(),
            });
        }
        Ok(metadata) if !metadata.is_file() => {
            return Err(ObserverError::State {
                path,
                message: "Work Item intelligence sidecar must be a regular file".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    let value = read_json(&path)?;
    let intelligence: WorkItemIntelligence =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if intelligence.repository_id != repository_id(root).to_string()
        || intelligence.work_item_id != work_item_id
    {
        return Err(ObserverError::State {
            path,
            message:
                "Work Item intelligence sidecar identity does not match repository or Work Item"
                    .into(),
        });
    }
    Ok(Some(intelligence))
}

pub fn set_work_item_intelligence(
    root: &Path,
    work_item_id: &str,
    depends_on: Vec<String>,
    conflicts_with: Vec<String>,
    parallelizable: bool,
) -> Result<WorkItemIntelligence, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !contract.is_file() {
        return Err(ObserverError::State {
            path: contract,
            message: "active work item contract not found".into(),
        });
    }
    let intelligence = WorkItemIntelligence {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        depends_on: sorted_unique(depends_on),
        conflicts_with: sorted_unique(conflicts_with),
        parallelizable,
        unknowns: Vec::new(),
    };
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.intelligence.json"));
    atomic_json(
        &path,
        &serde_json::to_value(&intelligence).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?,
    )?;
    Ok(intelligence)
}

pub fn set_work_item_concurrency_boundary(
    root: &Path,
    work_item_id: &str,
    boundary: ConcurrencyBoundary,
) -> Result<ConcurrencyBoundary, ObserverError> {
    validate_work_item_id(work_item_id)?;
    validate_boundary_for_parallel_use(&boundary).map_err(|message| ObserverError::State {
        path: root.join(".ai/work-items/active"),
        message,
    })?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&path)? {
        return Err(ObserverError::State {
            path,
            message: "active work item contract not found or is not a regular file".into(),
        });
    }
    let mut value = read_json(&path)?;
    let object = value.as_object_mut().ok_or_else(|| ObserverError::State {
        path: path.clone(),
        message: "work item contract must be a JSON object".into(),
    })?;
    let stored_repository_id = object
        .get("repositoryId")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if stored_repository_id != repository_id(&root).to_string() {
        return Err(ObserverError::State {
            path,
            message: "work item contract repository identity does not match repository".into(),
        });
    }
    object.insert(
        "concurrencyBoundary".into(),
        serde_json::to_value(&boundary).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?,
    );
    atomic_json(&path, &value)?;
    Ok(boundary)
}

fn read_contract_boundary(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<ConcurrencyBoundary>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&path)? {
        return Err(ObserverError::State {
            path,
            message: "active work item contract not found or is not a regular file".into(),
        });
    }
    let value = read_json(&path)?;
    let Some(boundary) = value
        .get("concurrencyBoundary")
        .filter(|boundary| !boundary.is_null())
    else {
        return Ok(None);
    };
    let boundary: ConcurrencyBoundary =
        serde_json::from_value(boundary.clone()).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("invalid concurrencyBoundary: {error}"),
        })?;
    validate_boundary_for_parallel_use(&boundary)
        .map_err(|message| ObserverError::State { path, message })?;
    Ok(Some(boundary))
}

fn validate_boundary_for_parallel_use(boundary: &ConcurrencyBoundary) -> Result<(), String> {
    boundary.validate()?;
    for (kind, raw_path) in boundary.all_paths() {
        let normalized = normalized_scope_pattern(raw_path);
        if normalized.is_empty() || scope_pattern_is_unsafe(raw_path) {
            return Err(format!(
                "concurrency boundary {kind} contains an unsafe path"
            ));
        }
        if scope_pattern_has_glob(&normalized)
            && normalized != "*"
            && normalized != "**"
            && simple_scope_prefix(&normalized).is_none()
        {
            return Err(format!(
                "concurrency boundary {kind} contains an unsupported glob"
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DocumentationProjectionPolicy {
    schema_version: u32,
    repository_id: String,
    default_projection: String,
    required_modes: Vec<String>,
    required_operations: Vec<String>,
    preserve_existing_registrations: bool,
    #[serde(default)]
    effective_from_contract_created_at: Option<String>,
}

fn documentation_projection_policy(
    root: &Path,
) -> Result<DocumentationProjectionPolicy, ObserverError> {
    let path = root.join(".ai/project/documentation-policy.json");
    let policy = match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            DocumentationProjectionPolicy {
                schema_version: 1,
                repository_id: repository_id(root).to_string(),
                default_projection: "derived".into(),
                required_modes: vec!["docs".into(), "documentation".into(), "release".into()],
                required_operations: vec!["documentation.modify".into(), "release.publish".into()],
                preserve_existing_registrations: true,
                effective_from_contract_created_at: None,
            }
        }
        Err(source) => return Err(ObserverError::Read { path, source }),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(ObserverError::State {
                path,
                message: "documentation projection policy must be a regular non-symlink file"
                    .into(),
            });
        }
        Ok(_) => {
            let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            serde_json::from_slice::<DocumentationProjectionPolicy>(&bytes).map_err(|error| {
                ObserverError::State {
                    path: path.clone(),
                    message: format!("documentation projection policy is invalid: {error}"),
                }
            })?
        }
    };

    validate_documentation_projection_policy(policy, path, &repository_id(root).to_string())
}

fn validate_documentation_projection_policy(
    policy: DocumentationProjectionPolicy,
    path: PathBuf,
    expected_repository_id: &str,
) -> Result<DocumentationProjectionPolicy, ObserverError> {
    if policy.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: path.clone(),
            message: format!(
                "documentation projection policy repository identity mismatch: expected {expected_repository_id}, found {}",
                policy.repository_id
            ),
        });
    }
    if !matches!(policy.schema_version, 1 | 2)
        || (policy.schema_version == 1 && policy.effective_from_contract_created_at.is_some())
        || (policy.schema_version == 2 && policy.effective_from_contract_created_at.is_none())
    {
        return Err(ObserverError::State {
            path: path.clone(),
            message: "documentation projection policy has an unsupported schema or timestamp shape"
                .into(),
        });
    }
    if !matches!(policy.default_projection.as_str(), "derived" | "required") {
        return Err(ObserverError::State {
            path: path.clone(),
            message:
                "documentation projection policy defaultProjection must be derived or required"
                    .into(),
        });
    }
    for (field, values) in [
        ("requiredModes", &policy.required_modes),
        ("requiredOperations", &policy.required_operations),
    ] {
        let mut unique = BTreeSet::new();
        if values
            .iter()
            .any(|value| value.trim().is_empty() || !unique.insert(value))
        {
            return Err(ObserverError::State {
                path: path.clone(),
                message: format!(
                    "documentation projection policy {field} must contain unique non-empty strings"
                ),
            });
        }
    }
    if let Some(effective_from) = &policy.effective_from_contract_created_at
        && DateTime::parse_from_rfc3339(effective_from).is_err()
    {
        return Err(ObserverError::State {
            path,
            message: "documentation projection policy effectiveFromContractCreatedAt must be an RFC 3339 timestamp".into(),
        });
    }
    Ok(policy)
}

fn has_existing_documentation_registration(
    root: &Path,
    work_item_id: &str,
) -> Result<bool, ObserverError> {
    for suffix in PROJECTION_LOCALE_SUFFIXES {
        let page = root.join(projection_page_path(work_item_id, suffix));
        match fs::symlink_metadata(&page) {
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ObserverError::Read { path: page, source }),
        }
        let path = root.join(projection_parity_path(suffix));
        let bytes = match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => {
                return Err(ObserverError::Read {
                    path: path.clone(),
                    source,
                });
            }
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => continue,
            Ok(_) => read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?,
        };
        let Ok(contents) = String::from_utf8(bytes) else {
            continue;
        };
        if contents
            .lines()
            .any(|line| parity_row_matches_work_item(line, work_item_id))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn documentation_projection_is_required(
    root: &Path,
    contract: &Contract,
    policy: &DocumentationProjectionPolicy,
) -> Result<bool, ObserverError> {
    if let Some(effective_from) = &policy.effective_from_contract_created_at {
        let contract_path = [
            root.join(format!(
                ".ai/work-items/active/{}.contract.json",
                contract.work_item_id
            )),
            root.join(format!(
                ".ai/work-items/archive/{}.contract.json",
                contract.work_item_id
            )),
        ]
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| root.join(".ai/work-items"));
        let created_at = contract.created_at.as_deref().ok_or_else(|| {
            ObserverError::State {
                path: contract_path.clone(),
                message: "Contract createdAt is required by the effective documentation projection policy".into(),
            }
        })?;
        let created_at = DateTime::parse_from_rfc3339(created_at).map_err(|_| {
            ObserverError::State {
                path: contract_path.clone(),
                message: "Contract createdAt must be an RFC 3339 timestamp for the documentation projection policy".into(),
            }
        })?;
        let effective_from =
            DateTime::parse_from_rfc3339(effective_from).map_err(|_| ObserverError::State {
                path: root.join(".ai/project/documentation-policy.json"),
                message:
                    "documentation projection policy effectiveFromContractCreatedAt is invalid"
                        .into(),
            })?;
        if created_at.with_timezone(&Utc) < effective_from.with_timezone(&Utc) {
            return Ok(false);
        }
    }

    let operation = contract
        .operation
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    let requested_operation = contract
        .requested_operation
        .as_deref()
        .filter(|value| !value.trim().is_empty());
    if let (Some(operation), Some(requested_operation)) = (operation, requested_operation)
        && operation != requested_operation
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{}.contract.json", contract.work_item_id)),
            message: "Contract operation fields conflict".into(),
        });
    }
    let effective_operation = operation.or(requested_operation);

    if policy.default_projection == "required"
        || contract
            .mode
            .as_ref()
            .is_some_and(|mode| policy.required_modes.contains(mode))
        || effective_operation.is_some_and(|operation| {
            policy
                .required_operations
                .iter()
                .any(|required| required == operation)
        })
    {
        return Ok(true);
    }

    if documentation_scope_requires_projection(&contract.scope, &contract.work_item_id)
        || contract.acceptance_criteria.iter().any(|criterion| {
            let criterion = criterion.to_ascii_lowercase();
            criterion.contains("parity ledger") || criterion.contains("parity registration")
        })
    {
        return Ok(true);
    }

    if policy.preserve_existing_registrations
        && has_existing_documentation_registration(root, &contract.work_item_id)?
    {
        return Ok(true);
    }
    Ok(false)
}

fn scope_requires_documentation_projection(scope: &[String], projection_paths: &[String]) -> bool {
    scope.iter().any(|entry| {
        !scope_pattern_is_unsafe(entry)
            && projection_paths.contains(&normalized_scope_pattern(entry))
    })
}

pub fn documentation_scope_requires_projection(scope: &[String], work_item_id: &str) -> bool {
    let projection_paths = PROJECTION_LOCALE_SUFFIXES
        .into_iter()
        .flat_map(|suffix| {
            [
                projection_page_path(work_item_id, suffix),
                projection_parity_path(suffix),
            ]
        })
        .collect::<Vec<_>>();
    scope_requires_documentation_projection(scope, &projection_paths)
}

const PROJECTION_LOCALE_SUFFIXES: [&str; 3] = ["", ".zh-CN", ".ja"];

fn projection_page_path(id: &str, suffix: &str) -> String {
    format!("docs/work-items/{id}{suffix}.md")
}

fn projection_parity_path(suffix: &str) -> String {
    format!("docs/reference/reference-parity{suffix}.md")
}

fn projection_identity_fields(id: &str) -> [(&str, &str); 3] {
    [
        ("workItemId", id),
        ("lastVerifiedBy", id),
        ("status", "in_progress"),
    ]
}

fn documentation_projection_findings(
    root: &Path,
    contract: &Contract,
) -> Result<Vec<String>, ObserverError> {
    let policy = documentation_projection_policy(root)?;
    if !documentation_projection_is_required(root, contract, &policy)? {
        return Ok(Vec::new());
    }
    let defer = documentation_projection_is_deferred_for_first_checkpoint(root, contract)?;
    documentation_projection_findings_for_phase(root, contract, defer)
}

fn documentation_projection_findings_for_phase(
    root: &Path,
    contract: &Contract,
    defer_unstarted_projection: bool,
) -> Result<Vec<String>, ObserverError> {
    let work_item_docs = root.join("docs/work-items");
    let work_item_docs_is_directory = fs::symlink_metadata(&work_item_docs)
        .map(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
        .unwrap_or(false);

    let parity_paths =
        PROJECTION_LOCALE_SUFFIXES.map(|suffix| root.join(projection_parity_path(suffix)));

    let mut findings = Vec::new();
    for suffix in PROJECTION_LOCALE_SUFFIXES {
        let path = root.join(projection_page_path(&contract.work_item_id, suffix));
        let relative = repository_relative_path(root, &path);
        if !work_item_docs_is_directory {
            findings.push(format!(
                "documentation_projection_missing:{relative}:parent must be a regular non-symlink directory"
            ));
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                findings.push(format!(
                    "documentation_projection_missing:{relative}:must be a regular non-symlink file"
                ));
                continue;
            }
            Err(source) => {
                return Err(ObserverError::Read { path, source });
            }
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:must be a regular non-symlink file"
            ));
            continue;
        }
        if metadata.len() > 1024 * 1024 {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:exceeds the 1 MiB prearchive bound"
            ));
            continue;
        }
        let contents = String::from_utf8(read_governance_bytes(&path).map_err(|source| {
            ObserverError::Read {
                path: path.clone(),
                source,
            }
        })?)
        .map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "prearchive projection must be UTF-8 Markdown".into(),
        })?;
        for (field, expected) in projection_identity_fields(&contract.work_item_id) {
            let values = markdown_frontmatter_values(&contents, field);
            if values.len() != 1 {
                findings.push(format!(
                    "documentation_projection_invalid:{relative}:frontmatter must contain exactly one {field} field"
                ));
            } else if values[0] != expected {
                findings.push(format!(
                    "documentation_projection_invalid:{relative}:frontmatter {field} must equal {expected}"
                ));
            }
        }
        for field in [
            "terminalArchive",
            "terminalVerification",
            "terminalFinalization",
            "terminalDecision",
        ] {
            if !markdown_frontmatter_values(&contents, field).is_empty() {
                findings.push(format!(
                    "documentation_projection_invalid:{relative}:prearchive projection must not contain terminal field {field}"
                ));
            }
        }
    }

    for path in parity_paths {
        let relative = repository_relative_path(root, &path);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                findings.push(format!(
                    "documentation_projection_missing:{relative}:must be a regular non-symlink file"
                ));
                continue;
            }
            Err(source) => {
                return Err(ObserverError::Read { path, source });
            }
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:must be a regular non-symlink file"
            ));
            continue;
        }
        let contents = String::from_utf8(read_governance_bytes(&path).map_err(|source| {
            ObserverError::Read {
                path: path.clone(),
                source,
            }
        })?)
        .map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "parity ledger must be UTF-8 Markdown".into(),
        })?;
        let row_count = contents
            .lines()
            .filter(|line| parity_row_matches_work_item(line, &contract.work_item_id))
            .count();
        if row_count != 1 {
            findings.push(format!(
                "documentation_projection_invalid:{relative}:expected exactly one parity row for {} but found {row_count}",
                contract.work_item_id
            ));
        }
    }
    if defer_unstarted_projection && documentation_projection_is_unstarted(&findings) {
        return Ok(Vec::new());
    }
    Ok(findings)
}

fn documentation_projection_is_deferred_for_first_checkpoint(
    root: &Path,
    contract: &Contract,
) -> Result<bool, ObserverError> {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    let metadata = match fs::symlink_metadata(&summary_path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => metadata,
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(ObserverError::Read {
                path: summary_path,
                source,
            });
        }
    };
    if metadata.len() > 1024 * 1024 {
        return Ok(false);
    }
    let summary = read_json(&summary_path)?;
    Ok(
        summary["state"] == serde_json::json!("implementation_active")
            && summary["checkpointCount"] == serde_json::json!(0),
    )
}

fn documentation_projection_is_unstarted(findings: &[String]) -> bool {
    if findings.len() != 6 {
        return false;
    }
    let missing_pages = findings
        .iter()
        .filter(|finding| finding.starts_with("documentation_projection_missing:docs/work-items/"))
        .count();
    let unregistered_parity_rows = findings
        .iter()
        .filter(|finding| {
            finding.contains("docs/reference/reference-parity")
                && (finding.starts_with("documentation_projection_missing:")
                    || finding.contains("expected exactly one parity row for ")
                        && finding.ends_with("found 0"))
        })
        .count();
    missing_pages == 3 && unregistered_parity_rows == 3
}

fn markdown_frontmatter_values<'a>(contents: &'a str, field: &str) -> Vec<&'a str> {
    let mut lines = contents.lines();
    if lines.next().map(str::trim) != Some("---") {
        return Vec::new();
    }
    let prefix = format!("{field}:");
    let mut values = Vec::new();
    for line in lines {
        let line = line.trim();
        if line == "---" {
            break;
        }
        if let Some(value) = line.strip_prefix(&prefix) {
            values.push(value.trim());
        }
    }
    values
}

fn parity_row_matches_work_item(line: &str, work_item_id: &str) -> bool {
    let mut cells = line.trim().split('|');
    let Some(first) = cells.next() else {
        return false;
    };
    let Some(first_cell) = cells.next().map(str::trim) else {
        return false;
    };
    let _ = first;
    first_cell == work_item_id
        || first_cell.starts_with(&format!("{work_item_id} "))
        || first_cell.starts_with(&format!("{work_item_id} —"))
        || first_cell.starts_with(&format!("{work_item_id}——"))
}

fn is_regular_non_symlink(path: &Path) -> Result<bool, ObserverError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            ObserverError::State {
                path: path.into(),
                message: "path does not exist".into(),
            }
        } else {
            ObserverError::Read {
                path: path.into(),
                source,
            }
        }
    })?;
    Ok(metadata.file_type().is_file())
}

fn optional_regular_artifact(path: &Path, label: &str) -> Result<bool, ObserverError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(ObserverError::State {
            path: path.into(),
            message: format!("{label} must be a regular non-symlink file"),
        }),
        Ok(metadata) if !metadata.is_file() => Err(ObserverError::State {
            path: path.into(),
            message: format!("{label} must be a regular non-symlink file"),
        }),
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(ObserverError::Read {
            path: path.into(),
            source,
        }),
    }
}

fn parallel_state_root(root: &Path) -> PathBuf {
    root.join(".ai/parallel")
}

fn parallel_leases_root(root: &Path) -> PathBuf {
    parallel_state_root(root).join("leases")
}

fn ensure_parallel_directories(root: &Path) -> Result<PathBuf, ObserverError> {
    let state = parallel_state_root(root);
    let leases = parallel_leases_root(root);
    for path in [&state, &leases] {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: path.clone(),
                    message: "parallel state path must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: path.clone(),
                    message: "parallel state path must be a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir_all(path).map_err(|source| ObserverError::Read {
                    path: path.clone(),
                    source,
                })?;
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: path.clone(),
                    source,
                });
            }
        }
    }
    for path in [&state, &leases] {
        let metadata = fs::symlink_metadata(path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(ObserverError::State {
                path: path.clone(),
                message: "parallel state path must be a non-symlink directory".into(),
            });
        }
    }
    Ok(leases)
}

fn slot_lease_path(root: &Path, slot_id: u32) -> PathBuf {
    parallel_leases_root(root).join(format!("slot-{slot_id}.json"))
}

fn parallel_slot_lease_id() -> String {
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{}-{timestamp}-{sequence}", std::process::id())
}

fn publish_parallel_slot_lease(path: &Path, bytes: &[u8]) -> Result<bool, ObserverError> {
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("tmp-{}-{sequence}", std::process::id()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        drop(file);
        match fs::hard_link(&temporary, path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(source) => Err(ObserverError::Read {
                path: path.into(),
                source,
            }),
        }
    })();
    let cleanup = fs::remove_file(&temporary);
    match cleanup {
        Ok(()) => result,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => result,
        Err(source) => match result {
            Ok(_) => Err(ObserverError::Read {
                path: temporary,
                source,
            }),
            Err(error) => Err(error),
        },
    }
}

fn read_parallel_slot_lease(path: &Path) -> Result<ParallelSlotLease, ObserverError> {
    if !is_regular_non_symlink(path)? {
        return Err(ObserverError::State {
            path: path.into(),
            message: "parallel slot lease must be a regular non-symlink file".into(),
        });
    }
    let value = read_json(path)?;
    let lease: ParallelSlotLease =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("invalid parallel slot lease: {error}"),
        })?;
    if lease.schema_version != PARALLEL_SLOT_LEASE_SCHEMA_VERSION
        || lease.work_item_id.trim().is_empty()
        || lease.lease_id.trim().is_empty()
        || lease.max_workers == 0
        || lease.slot_id >= lease.max_workers
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "invalid parallel slot lease identity or capacity".into(),
        });
    }
    Ok(lease)
}

pub fn acquire_parallel_slot(
    root: &Path,
    work_item_id: &str,
) -> Result<ParallelSlotLease, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let boundary =
        read_contract_boundary(&root, work_item_id)?.ok_or_else(|| ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.contract.json")),
            message:
                "concurrency boundary is not declared; parallel slot acquisition is serialized"
                    .into(),
        })?;
    let intelligence =
        read_work_item_intelligence(&root, work_item_id)?.ok_or_else(|| ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.intelligence.json")),
            message: "parallel compatibility declaration is missing".into(),
        })?;
    if !intelligence.parallelizable {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "Work Item is not declared parallelizable".into(),
        });
    }
    let leases = ensure_parallel_directories(&root)?;
    let reservation_path = parallel_state_root(&root).join(format!(".{work_item_id}.slot.reserve"));
    let mut reservation = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&reservation_path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ObserverError::State {
                path: reservation_path,
                message: "parallel slot reservation is already active".into(),
            });
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: reservation_path,
                source,
            });
        }
    };
    let reservation_result = reservation
        .write_all(b"ai-cockpit parallel slot reservation\n")
        .and_then(|()| reservation.sync_all());
    if let Err(source) = reservation_result {
        drop(reservation);
        let _ = fs::remove_file(&reservation_path);
        return Err(ObserverError::Read {
            path: reservation_path,
            source,
        });
    }
    drop(reservation);

    let result = (|| {
        for slot_id in 0..boundary.max_workers {
            let path = slot_lease_path(&root, slot_id);
            if path.exists() {
                let existing = read_parallel_slot_lease(&path)?;
                if existing.repository_id != repository_id(&root).to_string() {
                    return Err(ObserverError::State {
                        path,
                        message: "parallel slot lease repository identity mismatch".into(),
                    });
                }
                if existing.max_workers != boundary.max_workers {
                    return Err(ObserverError::State {
                        path,
                        message: "parallel slot lease capacity conflicts with Contract".into(),
                    });
                }
                if existing.work_item_id == work_item_id {
                    return Err(ObserverError::State {
                        path,
                        message: "Work Item already owns a parallel slot".into(),
                    });
                }
                continue;
            }
            let lease = ParallelSlotLease {
                schema_version: PARALLEL_SLOT_LEASE_SCHEMA_VERSION,
                repository_id: repository_id(&root).to_string(),
                work_item_id: work_item_id.into(),
                slot_id,
                lease_id: parallel_slot_lease_id(),
                max_workers: boundary.max_workers,
                acquired_at: now(),
            };
            let bytes =
                serde_json::to_vec_pretty(&lease).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            if publish_parallel_slot_lease(&path, &bytes)? {
                return Ok(lease);
            }
        }
        Err(ObserverError::State {
            path: leases,
            message: "no parallel slots available".into(),
        })
    })();
    let _ = fs::remove_file(&reservation_path);
    result
}

pub fn release_parallel_slot(
    root: &Path,
    work_item_id: &str,
    lease_id: &str,
) -> Result<ParallelSlotLease, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if lease_id.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/parallel/leases"),
            message: "lease id must not be empty".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let leases = ensure_parallel_directories(&root)?;
    let entries = fs::read_dir(&leases).map_err(|source| ObserverError::Read {
        path: leases.clone(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: leases.clone(),
            source,
        })?;
        let path = entry.path();
        if !path.file_name().is_some_and(|name| {
            name.to_string_lossy().starts_with("slot-") && name.to_string_lossy().ends_with(".json")
        }) {
            continue;
        }
        let lease = read_parallel_slot_lease(&path)?;
        if lease.repository_id != repository_id(&root).to_string() {
            return Err(ObserverError::State {
                path,
                message: "parallel slot lease repository identity mismatch".into(),
            });
        }
        if lease.work_item_id == work_item_id && lease.lease_id == lease_id {
            fs::remove_file(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            return Ok(lease);
        }
    }
    Err(ObserverError::State {
        path: leases,
        message: "matching parallel slot lease not found".into(),
    })
}

pub fn list_parallel_slots(root: &Path) -> Result<Vec<ParallelSlotLease>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let state = parallel_state_root(&root);
    match fs::symlink_metadata(&state) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: state,
                message: "parallel state path must not be a symlink".into(),
            });
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(ObserverError::State {
                path: state,
                message: "parallel state path must be a directory".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: state,
                source,
            });
        }
    }
    let leases = parallel_leases_root(&root);
    match fs::symlink_metadata(&leases) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: leases,
                message: "parallel leases path must not be a symlink".into(),
            });
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(ObserverError::State {
                path: leases,
                message: "parallel leases path must be a directory".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: leases,
                source,
            });
        }
    }
    let entries = fs::read_dir(&leases).map_err(|source| ObserverError::Read {
        path: leases.clone(),
        source,
    })?;
    let mut result = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: leases.clone(),
            source,
        })?;
        let path = entry.path();
        if !path.file_name().is_some_and(|name| {
            name.to_string_lossy().starts_with("slot-") && name.to_string_lossy().ends_with(".json")
        }) {
            continue;
        }
        let lease = read_parallel_slot_lease(&path)?;
        if lease.repository_id != repository_id(&root).to_string() {
            return Err(ObserverError::State {
                path,
                message: "parallel slot lease repository identity mismatch".into(),
            });
        }
        result.push(lease);
    }
    result.sort_by_key(|lease| lease.slot_id);
    Ok(result)
}

fn sorted_unique(mut values: Vec<String>) -> Vec<String> {
    values.retain(|value| !value.trim().is_empty());
    values.sort();
    values.dedup();
    values
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeRelation {
    Overlap,
    Disjoint,
    Unknown,
}

fn normalized_scope_pattern(value: &str) -> String {
    value
        .trim()
        .replace('\\', "/")
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect::<Vec<_>>()
        .join("/")
}

fn scope_pattern_has_glob(value: &str) -> bool {
    value
        .chars()
        .any(|character| matches!(character, '*' | '?' | '[' | ']' | '{' | '}'))
}

fn scope_pattern_is_unsafe(value: &str) -> bool {
    value.starts_with('/')
        || (value.len() >= 2 && value.as_bytes()[1] == b':')
        || value.split('/').any(|part| part == "..")
}

fn simple_scope_prefix(value: &str) -> Option<&str> {
    if value == "**" {
        return Some("");
    }
    let prefix = value.strip_suffix("/**")?;
    (!prefix.is_empty() && !scope_pattern_has_glob(prefix)).then_some(prefix)
}

fn static_scope_prefix(value: &str) -> Option<String> {
    let mut components = Vec::new();
    for component in value.split('/') {
        if scope_pattern_has_glob(component) {
            break;
        }
        components.push(component);
    }
    (!components.is_empty()).then(|| components.join("/"))
}

fn static_prefixes_are_disjoint(left: &str, right: &str) -> bool {
    !exact_path_is_under_prefix(left, right) && !exact_path_is_under_prefix(right, left)
}

fn exact_path_is_under_prefix(path: &str, prefix: &str) -> bool {
    path == prefix || path.starts_with(&format!("{prefix}/"))
}

fn scope_pattern_matches_path(pattern: &str, path: &str) -> Option<bool> {
    let pattern_raw = pattern.trim().replace('\\', "/");
    let path_raw = path.trim().replace('\\', "/");
    if scope_pattern_is_unsafe(&pattern_raw) || scope_pattern_is_unsafe(&path_raw) {
        return None;
    }

    let pattern = normalized_scope_pattern(pattern);
    let path = normalized_scope_pattern(path);
    if pattern.is_empty() || path.is_empty() || scope_pattern_has_glob(&path) {
        return None;
    }
    if pattern == path || pattern == "**" {
        return Some(true);
    }
    if let Some(prefix) = simple_scope_prefix(&pattern) {
        return Some(exact_path_is_under_prefix(&path, prefix));
    }
    if !scope_pattern_has_glob(&pattern) {
        return Some(false);
    }
    if let Some(matches) = single_component_file_pattern_matches_path(&pattern, &path) {
        return Some(matches);
    }
    static_scope_prefix(&pattern)
        .filter(|prefix| static_prefixes_are_disjoint(prefix, &path))
        .map(|_| false)
}

fn declared_scope_allows_path(scope: &[String], out_of_scope: &[String], path: &str) -> bool {
    scope
        .iter()
        .any(|pattern| scope_pattern_matches_path(pattern, path) == Some(true))
        && out_of_scope
            .iter()
            .all(|pattern| scope_pattern_matches_path(pattern, path) == Some(false))
}

fn single_component_file_pattern_matches_path(pattern: &str, path: &str) -> Option<bool> {
    if simple_scope_prefix(pattern).is_some() {
        return None;
    }
    let (pattern_directory, pattern_name) = pattern
        .rsplit_once('/')
        .map_or(("", pattern), |(directory, name)| (directory, name));
    if pattern_name.is_empty()
        || !pattern_name.contains('*')
        || pattern_name
            .chars()
            .any(|character| matches!(character, '?' | '[' | ']' | '{' | '}'))
        || pattern_directory.split('/').any(scope_pattern_has_glob)
    {
        return None;
    }

    let (path_directory, path_name) = path
        .rsplit_once('/')
        .map_or(("", path), |(directory, name)| (directory, name));
    if pattern_directory != path_directory {
        return Some(false);
    }
    Some(filename_component_glob_matches(pattern_name, path_name))
}

fn filename_component_glob_matches(pattern: &str, value: &str) -> bool {
    let pattern = pattern.chars().collect::<Vec<_>>();
    let value = value.chars().collect::<Vec<_>>();
    let (mut pattern_index, mut value_index) = (0, 0);
    let mut last_star = None;
    let mut last_star_value_index = 0;

    while value_index < value.len() {
        if pattern_index < pattern.len()
            && pattern[pattern_index] != '*'
            && pattern[pattern_index] == value[value_index]
        {
            pattern_index += 1;
            value_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            last_star = Some(pattern_index);
            pattern_index += 1;
            last_star_value_index = value_index;
        } else if let Some(star_index) = last_star {
            pattern_index = star_index + 1;
            last_star_value_index += 1;
            value_index = last_star_value_index;
        } else {
            return false;
        }
    }

    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

fn scope_pattern_relation(left: &str, right: &str) -> ScopeRelation {
    let left_raw = left.trim().replace('\\', "/");
    let right_raw = right.trim().replace('\\', "/");
    if scope_pattern_is_unsafe(&left_raw) || scope_pattern_is_unsafe(&right_raw) {
        return ScopeRelation::Unknown;
    }
    let left = normalized_scope_pattern(left);
    let right = normalized_scope_pattern(right);
    if left.is_empty() || right.is_empty() {
        return ScopeRelation::Unknown;
    }
    if left == right {
        return ScopeRelation::Overlap;
    }
    if left == "**" || right == "**" {
        return ScopeRelation::Overlap;
    }

    let left_exact = !scope_pattern_has_glob(&left);
    let right_exact = !scope_pattern_has_glob(&right);
    if left_exact && right_exact {
        return ScopeRelation::Disjoint;
    }
    if let (Some(left_prefix), Some(right_prefix)) =
        (static_scope_prefix(&left), static_scope_prefix(&right))
        && left_prefix != right_prefix
        && static_prefixes_are_disjoint(&left_prefix, &right_prefix)
    {
        return ScopeRelation::Disjoint;
    }

    let left_prefix = simple_scope_prefix(&left);
    let right_prefix = simple_scope_prefix(&right);
    match (left_prefix, right_prefix, left_exact, right_exact) {
        (Some(left), Some(right), _, _) => {
            if left.is_empty()
                || right.is_empty()
                || left == right
                || left.starts_with(&format!("{right}/"))
                || right.starts_with(&format!("{left}/"))
            {
                ScopeRelation::Overlap
            } else {
                ScopeRelation::Disjoint
            }
        }
        (Some(prefix), _, _, true) => {
            if exact_path_is_under_prefix(&right, prefix) {
                ScopeRelation::Overlap
            } else {
                ScopeRelation::Disjoint
            }
        }
        (_, Some(prefix), true, _) => {
            if exact_path_is_under_prefix(&left, prefix) {
                ScopeRelation::Overlap
            } else {
                ScopeRelation::Disjoint
            }
        }
        _ => ScopeRelation::Unknown,
    }
}

fn scope_pattern_relation_for_recovery(left: &str, right: &str) -> ScopeRelation {
    let relation = scope_pattern_relation(left, right);
    if relation != ScopeRelation::Unknown {
        return relation;
    }
    let left_pattern = normalized_scope_pattern(left);
    let left_name = left_pattern.rsplit('/').next().unwrap_or_default();
    let right_pattern = normalized_scope_pattern(right);
    let right_name = right_pattern.rsplit('/').next().unwrap_or_default();
    let literal_suffix = |name: &str| {
        let dot = name.rfind('.')?;
        let suffix = &name[dot..];
        (!suffix.is_empty() && !scope_pattern_has_glob(suffix)).then_some(suffix.to_owned())
    };
    match (literal_suffix(left_name), literal_suffix(right_name)) {
        (Some(left_suffix), Some(right_suffix)) if left_suffix != right_suffix => {
            ScopeRelation::Disjoint
        }
        _ => ScopeRelation::Unknown,
    }
}

fn scope_list_relation(left: &[String], right: &[String]) -> ScopeRelation {
    if left.is_empty() || right.is_empty() {
        return ScopeRelation::Unknown;
    }
    let mut unknown = false;
    for left_pattern in left {
        for right_pattern in right {
            match scope_pattern_relation(left_pattern, right_pattern) {
                ScopeRelation::Overlap => return ScopeRelation::Overlap,
                ScopeRelation::Unknown => unknown = true,
                ScopeRelation::Disjoint => {}
            }
        }
    }
    if unknown {
        ScopeRelation::Unknown
    } else {
        ScopeRelation::Disjoint
    }
}

fn concurrency_boundary_relation(
    left: &ConcurrencyBoundary,
    right: &ConcurrencyBoundary,
) -> (ScopeRelation, Option<String>) {
    let mut unknown = false;
    for (left_kind, left_path) in left.all_paths() {
        for (right_kind, right_path) in right.all_paths() {
            match scope_pattern_relation(left_path, right_path) {
                ScopeRelation::Overlap => {
                    return (
                        ScopeRelation::Overlap,
                        Some(format!("{left_kind}/{left_path}↔{right_kind}/{right_path}")),
                    );
                }
                ScopeRelation::Unknown => unknown = true,
                ScopeRelation::Disjoint => {}
            }
        }
    }
    if unknown {
        (ScopeRelation::Unknown, None)
    } else {
        (ScopeRelation::Disjoint, None)
    }
}

pub fn work_item_compatibility(
    root: &Path,
    work_item_id: &str,
) -> Result<WorkItemCompatibility, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    if !is_regular_non_symlink(&contract_path)? {
        return Err(ObserverError::State {
            path: contract_path,
            message: "active work item contract not found".into(),
        });
    }
    let target: serde_json::Value = read_json(&contract_path)?;
    let target_scope = target["scope"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let target_boundary = read_contract_boundary(&root, work_item_id)?;
    let intelligence = read_work_item_intelligence(&root, work_item_id)?;
    let mut reasons = Vec::new();
    let mut conflicts = Vec::new();
    let mut dependencies_satisfied = true;
    let mut unknowns = Vec::new();
    if target_scope.is_empty() && target_boundary.is_none() {
        reasons.push("scope_overlap_unknown:empty_target_scope".into());
    }
    let Some(intelligence) = intelligence else {
        return Ok(WorkItemCompatibility {
            repository_id: repository_id(&root).to_string(),
            work_item_id: work_item_id.into(),
            compatible: false,
            dependencies_satisfied: false,
            conflicts,
            reasons: vec!["parallel_compatibility_not_declared".into()],
        });
    };
    for dependency in &intelligence.depends_on {
        let path = active.join(format!("{dependency}.contract.json"));
        if path.is_file() {
            dependencies_satisfied = false;
            reasons.push(format!("dependency_active:{dependency}"));
        } else {
            unknowns.push(format!("dependency_not_observed:{dependency}"));
        }
    }
    let entries = fs::read_dir(&active).map_err(|source| ObserverError::Read {
        path: active.clone(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: active.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(other_id) = name.strip_suffix(".contract.json") else {
            continue;
        };
        if other_id == work_item_id {
            continue;
        }
        if !is_regular_non_symlink(&entry.path())? {
            return Err(ObserverError::State {
                path: entry.path(),
                message: "active Work Item contract must be a regular non-symlink file".into(),
            });
        }
        let other: serde_json::Value = read_json(&entry.path())?;
        let other_scope = other["scope"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let other_intelligence = read_work_item_intelligence(&root, other_id)?;
        let other_boundary = read_contract_boundary(&root, other_id)?;
        let declared_conflict = intelligence.conflicts_with.iter().any(|id| id == other_id);
        let reciprocal_conflict = other_intelligence
            .as_ref()
            .is_some_and(|item| item.conflicts_with.iter().any(|id| id == work_item_id));
        if declared_conflict {
            conflicts.push(other_id.to_string());
            reasons.push(format!("explicit_conflict:{other_id}"));
            continue;
        }
        if reciprocal_conflict {
            conflicts.push(other_id.to_string());
            reasons.push(format!("explicit_conflict:{other_id}"));
            continue;
        }
        match (&target_boundary, &other_boundary) {
            (Some(left), Some(right)) => match concurrency_boundary_relation(left, right) {
                (ScopeRelation::Overlap, Some(detail)) => {
                    conflicts.push(other_id.to_string());
                    reasons.push(format!("concurrency_boundary_overlap:{other_id}:{detail}"));
                }
                (ScopeRelation::Unknown, _) => {
                    reasons.push(format!("concurrency_boundary_unknown:{other_id}"));
                }
                (ScopeRelation::Disjoint, _) | (ScopeRelation::Overlap, None) => {}
            },
            (Some(_), None) | (None, Some(_)) => {
                reasons.push(format!("concurrency_boundary_unknown:{other_id}"));
            }
            (None, None) => match scope_list_relation(&target_scope, &other_scope) {
                ScopeRelation::Overlap => {
                    conflicts.push(other_id.to_string());
                    reasons.push(format!("scope_overlap:{other_id}"));
                }
                ScopeRelation::Unknown => {
                    reasons.push(format!("scope_overlap_unknown:{other_id}"));
                }
                ScopeRelation::Disjoint => {}
            },
        }
        if (target_boundary.is_some() || other_boundary.is_some())
            && other_intelligence
                .as_ref()
                .is_none_or(|item| !item.parallelizable)
        {
            reasons.push(format!("parallel_compatibility_not_declared:{other_id}"));
        }
    }
    conflicts.sort();
    conflicts.dedup();
    if !unknowns.is_empty() {
        reasons.extend(unknowns);
    }
    let compatible = intelligence.parallelizable
        && dependencies_satisfied
        && conflicts.is_empty()
        && reasons.iter().all(|reason| {
            !reason.starts_with("dependency_not_observed")
                && !reason.starts_with("scope_overlap_unknown")
                && !reason.starts_with("concurrency_boundary_unknown")
                && !reason.starts_with("parallel_compatibility_not_declared")
        });
    Ok(WorkItemCompatibility {
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        compatible,
        dependencies_satisfied,
        conflicts,
        reasons,
    })
}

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

fn validate_work_item_id(id: &str) -> Result<(), ObserverError> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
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

mod lifecycle_lock_guard {
    mod verification_generation;
    use super::*;
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};
    use verification_generation::RecordStore;

    std::thread_local! {
        static HELD_SUBJECTS: RefCell<Vec<Weak<LockedSubject>>> = const { RefCell::new(Vec::new()) };
    }
    pub(crate) struct LifecycleLockGuard(Rc<LockedSubject>);

    #[derive(Clone, Copy)]
    pub(super) enum VerificationFile {
        Summary,
        Evidence,
    }

    const PRIVATE_RECORDS: &str = ".cockpit-transactions";

    #[cfg(not(windows))]
    fn open_private_stage(holding: &Dir, name: &str, stage: &Path) -> Result<Dir, ObserverError> {
        open_cap_directory_nofollow_strict(holding, name, stage)
    }

    #[cfg(windows)]
    fn open_private_stage(holding: &Dir, name: &str, stage: &Path) -> Result<Dir, ObserverError> {
        use cap_fs_ext::OpenOptionsMaybeDirExt;
        use cap_std::fs::OpenOptionsExt;
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::{
            Foundation::GENERIC_READ,
            Storage::FileSystem::{
                DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ,
                FILE_SHARE_WRITE,
            },
        };

        let io = |source| ObserverError::Read {
            path: stage.into(),
            source,
        };
        let mut options = CapOpenOptions::new();
        options
            .read(true)
            .follow(FollowSymlinks::No)
            .maybe_dir(true)
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        let file = holding.open_with(name, &options).map_err(io)?.into_std();
        let metadata = file.metadata().map_err(io)?;
        if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(ObserverError::State {
                path: stage.into(),
                message: "invalid lifecycle transaction staging directory".into(),
            });
        }
        Ok(Dir::from_std_file(file))
    }

    #[cfg(not(windows))]
    fn install_private_stage(
        holding: &Dir,
        name: &str,
        _staged: &Dir,
        parent: &Dir,
    ) -> std::io::Result<()> {
        holding.rename(name, parent, PRIVATE_RECORDS)
    }

    #[cfg(windows)]
    fn install_private_stage(
        _holding: &Dir,
        _name: &str,
        staged: &Dir,
        parent: &Dir,
    ) -> std::io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::{
            Wdk::Storage::FileSystem::{
                FILE_RENAME_INFORMATION, FileRenameInformation, NtSetInformationFile,
            },
            Win32::{Foundation::RtlNtStatusToDosError, System::IO::IO_STATUS_BLOCK},
        };

        let leaf = PRIVATE_RECORDS.encode_utf16().collect::<Vec<_>>();
        let bytes = size_of::<FILE_RENAME_INFORMATION>() + leaf.len() * size_of::<u16>();
        let mut buffer = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        let mut io_status = IO_STATUS_BLOCK::default();
        let status = unsafe {
            (*info).Anonymous.ReplaceIfExists = false;
            (*info).RootDirectory = parent.as_raw_handle().cast();
            (*info).FileNameLength = (leaf.len() * size_of::<u16>()) as u32;
            std::ptr::copy_nonoverlapping(leaf.as_ptr(), (*info).FileName.as_mut_ptr(), leaf.len());
            NtSetInformationFile(
                staged.as_raw_handle().cast(),
                &mut io_status,
                info.cast(),
                bytes as u32,
                FileRenameInformation,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(
                unsafe { RtlNtStatusToDosError(status) } as i32,
            ))
        }
    }

    fn private_records(
        root: &Path,
        parent: &Dir,
        owner: &Path,
    ) -> Result<(Dir, PathBuf), ObserverError> {
        let path = owner.join(PRIVATE_RECORDS);
        let io = |source| ObserverError::Read {
            path: path.clone(),
            source,
        };
        let invalid = || ObserverError::State {
            path: path.clone(),
            message: "invalid lifecycle transaction directory".into(),
        };
        let owner_device = legacy_closeout_source::directory_identity(owner, parent)?[0];
        if matches!(parent.symlink_metadata(PRIVATE_RECORDS), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
        {
            let temporary = std::env::temp_dir().canonicalize().ok();
            let admin = root.join(".git");
            let mut holding = None;
            for base in std::iter::once(admin.as_path()).chain(temporary.as_deref()) {
                if base != admin && base.starts_with(root) {
                    continue;
                }
                if let Ok(pinned) = legacy_closeout_source::PinnedRoot::open(base) {
                    let dir = pinned.directory()?;
                    if legacy_closeout_source::directory_identity(base, &dir)?[0] == owner_device {
                        holding = Some((base, pinned, dir));
                        break;
                    }
                }
            }
            let (base, pinned, holding) = holding.ok_or_else(invalid)?;
            let name = loop {
                let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
                let name = format!("cockpit-private-init-{}-{sequence}", std::process::id());
                match holding.create_dir(&name) {
                    Ok(()) => break name,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(io(e)),
                }
            };
            let stage = base.join(&name);
            let staged = open_private_stage(&holding, &name, &stage)?;
            let install = (|| {
                evidence_store::write_cap_immutable(
                    &staged,
                    ".gitignore",
                    &stage.join(".gitignore"),
                    b"*\n",
                )?;
                pinned.require_current()?;
                match install_private_stage(&holding, &name, &staged, parent) {
                    Ok(()) => Ok(true),
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::AlreadyExists
                                | std::io::ErrorKind::DirectoryNotEmpty
                        ) =>
                    {
                        Ok(false)
                    }
                    Err(e) => Err(io(e)),
                }
            })();
            let installed = matches!(install, Ok(true));
            if !installed {
                let _ = staged.remove_file(".gitignore");
            }
            drop(staged);
            if !installed {
                let _ = holding.remove_dir(&name);
            }
            install?;
        }
        let dir = open_cap_directory_nofollow_strict(parent, PRIVATE_RECORDS, &path)?;
        if legacy_closeout_source::directory_identity(&path, &dir)?[0] != owner_device
            || legacy_closeout_source::read_regular_cap_bounded(
                &dir,
                ".gitignore",
                &path.join(".gitignore"),
                2,
            )? != b"*\n"
        {
            return Err(invalid());
        }
        Ok((dir, path))
    }

    #[test]
    fn private_transaction_directory_installs_and_reopens_without_replacing_records() {
        let checkout = tempfile::tempdir().unwrap();
        let root = checkout.path().canonicalize().unwrap();
        fs::create_dir(root.join(".git")).unwrap();
        let owner = root.join("active");
        fs::create_dir(&owner).unwrap();
        let pinned = legacy_closeout_source::PinnedRoot::open(&owner).unwrap();
        let parent = pinned.directory().unwrap();

        let (installed, path) = private_records(&root, &parent, &owner).unwrap();
        let identity = legacy_closeout_source::directory_identity(&path, &installed).unwrap();
        assert_eq!(installed.read(".gitignore").unwrap(), b"*\n");
        installed.write("receipt", b"first").unwrap();
        let (reopened, same_path) = private_records(&root, &parent, &owner).unwrap();
        assert_eq!(path, same_path);
        assert_eq!(
            legacy_closeout_source::directory_identity(&same_path, &reopened).unwrap(),
            identity
        );
        let admin = legacy_closeout_source::PinnedRoot::open(&root.join(".git")).unwrap();
        let holding = admin.directory().unwrap();
        let contender = "different-stage";
        holding.create_dir(contender).unwrap();
        let staged =
            open_private_stage(&holding, contender, &root.join(".git").join(contender)).unwrap();
        staged.write("receipt", b"second").unwrap();
        assert!(install_private_stage(&holding, contender, &staged, &parent).is_err());
        assert_eq!(reopened.read("receipt").unwrap(), b"first");
    }

    fn protect_compatibility_fence(subject: &LockedSubject) -> Result<(), ObserverError> {
        let boundary = &subject.verification;
        let locks_path = subject.root.join(".ai/locks");
        let io = |source| ObserverError::Read {
            path: locks_path.join(".gitignore"),
            source,
        };
        match boundary.directory.symlink_metadata(".gitignore") {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io(error)),
        }
        let (private, path) = private_records(&subject.root, &boundary.directory, &locks_path)?;
        let rule = "fence-ignore";
        evidence_store::write_cap_immutable(
            &private,
            rule,
            &path.join(rule),
            b"/.gitignore\n/*.verification-pending\n",
        )?;
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        match private.hard_link(rule, &boundary.directory, ".gitignore") {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(io(error)),
        }
    }

    impl LifecycleLockGuard {
        pub(crate) fn require_subject(
            &self,
            root: &Path,
            work_item_id: &str,
        ) -> Result<(), ObserverError> {
            self.0.require_subject(root, work_item_id)
        }

        fn verification_file(
            &self,
            destination: VerificationFile,
        ) -> Result<(Dir, PathBuf, String), ObserverError> {
            let subject = &self.0;
            let mut parent = subject.pinned_root.directory()?;
            let mut path = subject.root.clone();
            let (components, suffix) = match destination {
                VerificationFile::Summary => {
                    ([".ai", "work-items", "active"].as_slice(), "summary")
                }
                VerificationFile::Evidence => ([".ai", "evidence"].as_slice(), "verification"),
            };
            for component in components {
                path.push(component);
                parent = open_cap_directory_nofollow_strict(&parent, component, &path)?;
            }
            let name = format!("{}.{suffix}.json", subject.work_item_id);
            path.push(&name);
            Ok((parent, path, name))
        }

        pub(super) fn discard_verification_stages(&self) -> Result<(), ObserverError> {
            for destination in [VerificationFile::Summary, VerificationFile::Evidence] {
                let (parent, path, name) = self.verification_file(destination)?;
                let stage = format!(".{name}.stage");
                let (private, _) = private_records(
                    &self.0.root,
                    &parent,
                    path.parent().ok_or_else(|| ObserverError::State {
                        path: path.clone(),
                        message: "verification path has no parent".into(),
                    })?,
                )?;
                for directory in [&private, &parent] {
                    match directory.remove_file(&stage) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(source) => Err(ObserverError::Read {
                            path: path.with_file_name(&stage),
                            source,
                        }),
                    }?;
                }
            }
            Ok(())
        }

        pub(super) fn publish_single_verification_file(
            &self,
            destination: VerificationFile,
            bytes: &[u8],
        ) -> Result<(), ObserverError> {
            let subject = &self.0;
            subject.require_subject(&subject.root, &subject.work_item_id)?;
            let (parent, path, name) = self.verification_file(destination)?;
            let stage = format!(".{name}.stage");
            let (private, stage_path) = private_records(
                &subject.root,
                &parent,
                path.parent().ok_or_else(|| ObserverError::State {
                    path: path.clone(),
                    message: "verification path has no parent".into(),
                })?,
            )?;
            evidence_store::replace_cap_staged(
                &parent,
                &name,
                &path,
                bytes,
                (&private, &stage),
                |file| {
                    #[cfg(test)]
                    lifecycle::verification_file_staged();
                    subject.require_subject(&subject.root, &subject.work_item_id)?;
                    let (current, _, _) = self.verification_file(destination)?;
                    let (current_stage, _) = private_records(
                        &subject.root,
                        &current,
                        path.parent().ok_or_else(|| ObserverError::State {
                            path: path.clone(),
                            message: "verification path has no parent".into(),
                        })?,
                    )?;
                    let staged = read_lock_file(&current_stage, &stage, &stage_path.join(&stage))?;
                    if legacy_closeout_source::directory_identity(&path, &current)?
                        != legacy_closeout_source::directory_identity(&path, &parent)?
                        || file_identity(&path, &staged)? != file_identity(&path, file)?
                    {
                        return Err(ObserverError::State {
                            path: path.clone(),
                            message: "verification staging identity changed before commit".into(),
                        });
                    }
                    Ok(())
                },
            )
        }

        fn decisions(&self) -> Result<(Dir, PathBuf), ObserverError> {
            let subject = &self.0;
            subject.require_subject(&subject.root, &subject.work_item_id)?;
            let ai_path = subject.root.join(".ai");
            let ai = open_cap_directory_nofollow_strict(
                &subject.pinned_root.directory()?,
                ".ai",
                &ai_path,
            )?;
            let path = ai_path.join("decisions");
            Ok((
                open_cap_directory_nofollow_strict(&ai, "decisions", &path)?,
                path,
            ))
        }

        fn retry_predecessor_file(
            &self,
            selection: &Digest,
        ) -> Result<(Dir, String, PathBuf), ObserverError> {
            let (owner, path) = self.decisions()?;
            let (directory, path) = private_records(&self.0.root, &owner, &path)?;
            let digest = selection.to_string();
            let name = format!(
                ".retry-predecessor-{}",
                digest.trim_start_matches("sha256:")
            );
            let path = path.join(&name);
            Ok((directory, name, path))
        }

        pub(super) fn retain_retry_predecessor(
            &self,
            selection: &Digest,
            bytes: &[u8],
        ) -> Result<(), ObserverError> {
            let (directory, name, path) = self.retry_predecessor_file(selection)?;
            evidence_store::write_cap_immutable(&directory, &name, &path, bytes)?;
            Ok(())
        }

        pub(super) fn read_retry_predecessor(
            &self,
            selection: &Digest,
            size: u64,
        ) -> Result<serde_json::Value, ObserverError> {
            let (directory, name, path) = self.retry_predecessor_file(selection)?;
            let bytes = match legacy_closeout_source::read_regular_cap_bounded(
                &directory, &name, &path, size,
            ) {
                Err(ObserverError::Read { source, .. })
                    if source.kind() == std::io::ErrorKind::NotFound =>
                {
                    let (owner, legacy) = self.decisions()?;
                    legacy_closeout_source::read_regular_cap_bounded(
                        &owner,
                        &name,
                        &legacy.join(&name),
                        size,
                    )?
                }
                other => other?,
            };
            if bytes.len() as u64 != size {
                return Err(ObserverError::State {
                    path,
                    message: "committed retry predecessor length mismatch".into(),
                });
            }
            reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
                path: path.clone(),
                message,
            })?;
            serde_json::from_slice(&bytes).map_err(|e| ObserverError::State {
                path,
                message: e.to_string(),
            })
        }

        pub(super) fn project_retry_receipt(
            &self,
            path: &Path,
            decision: &serde_json::Value,
        ) -> Result<(), ObserverError> {
            let (directory, decisions_path) = self.decisions()?;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|_| path.parent() == Some(&decisions_path))
                .ok_or_else(|| ObserverError::State {
                    path: path.into(),
                    message: "invalid retry receipt path".into(),
                })?;
            let bytes = serde_json::to_vec_pretty(decision).map_err(|e| ObserverError::State {
                path: path.into(),
                message: e.to_string(),
            })?;
            let stage = format!(".{}.retry-write.stage", self.0.work_item_id);
            let (private, stage_path) = private_records(&self.0.root, &directory, &decisions_path)?;
            match private.remove_file(&stage) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(source) => {
                    return Err(ObserverError::Read {
                        path: decisions_path.join(&stage),
                        source,
                    });
                }
            }
            evidence_store::replace_cap_staged(
                &directory,
                name,
                path,
                &bytes,
                (&private, &stage),
                |file| {
                    let (current, _) = self.decisions()?;
                    let (current_private, _) =
                        private_records(&self.0.root, &current, &decisions_path)?;
                    let staged =
                        read_lock_file(&current_private, &stage, &stage_path.join(&stage))?;
                    if legacy_closeout_source::directory_identity(&decisions_path, &directory)?
                        != legacy_closeout_source::directory_identity(&decisions_path, &current)?
                        || file_identity(path, file)? != file_identity(path, &staged)?
                    {
                        return Err(ObserverError::State {
                            path: path.into(),
                            message: "retry receipt staging identity changed before publication"
                                .into(),
                        });
                    }
                    match current.symlink_metadata(name) {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(source) => Err(ObserverError::Read {
                            path: path.into(),
                            source,
                        }),
                        Ok(_) => Err(ObserverError::State {
                            path: path.into(),
                            message: "retry receipt destination already exists".into(),
                        }),
                    }
                },
            )
        }

        pub(super) fn begin_generation(&self) -> Result<(), ObserverError> {
            RecordStore::open(&self.0)?.begin()
        }

        pub(super) fn project_verification(
            &self,
            path: &Path,
            bytes: &[u8],
        ) -> Result<(), ObserverError> {
            RecordStore::open(&self.0)?.project(path, bytes)
        }

        pub(super) fn commit_generation(&self) -> Result<(), ObserverError> {
            RecordStore::open(&self.0)?.commit()
        }

        pub(super) fn recover_generation(&self) -> Result<(), ObserverError> {
            if !self.0.verification.pending()? {
                return Ok(());
            }
            RecordStore::open(&self.0)?.recover()
        }

        pub(super) fn begin_verification(&self) -> Result<(), ObserverError> {
            self.0.require_subject(&self.0.root, &self.0.work_item_id)?;
            self.0.verification.begin()
        }

        pub(super) fn finish_verification(&self) -> Result<(), ObserverError> {
            self.0.require_subject(&self.0.root, &self.0.work_item_id)?;
            self.0.verification.finish()
        }
    }

    #[cfg(unix)]
    #[test]
    fn final_lifecycle_owner_releases_the_lock_with_a_duplicate_descriptor_still_open() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let outer = root.join("outer");
        let isolated = root.join("isolated");
        fs::create_dir_all(outer.join(".ai")).unwrap();
        fs::create_dir_all(isolated.join(".ai")).unwrap();
        let id = "WI-1-lock-release";
        let _outer_guard = acquire(&outer, id).unwrap();
        let writer = acquire(&isolated, id).unwrap();
        let descriptor = writer.0._file.try_clone().unwrap();
        let independent =
            fs::File::open(isolated.join(".ai/locks/WI-1-lock-release.lifecycle.lock")).unwrap();
        assert!(matches!(
            independent.try_lock_shared(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(writer);
        read_committed(&isolated, id, |_| Ok(())).unwrap();
        drop(descriptor);
    }

    struct LockedSubject {
        _file: fs::File,
        verification: PublicationBoundary,
        pinned_root: legacy_closeout_source::PinnedRoot,
        lock_identity: [u64; 2],
        root: PathBuf,
        repository_id: String,
        work_item_id: String,
    }
    #[cfg(unix)]
    impl Drop for LockedSubject {
        fn drop(&mut self) {
            let _ = self._file.unlock();
        }
    }

    impl LockedSubject {
        fn new(
            root: &Path,
            work_item_id: &str,
            pinned_root: legacy_closeout_source::PinnedRoot,
            ai: &Dir,
            verification: PublicationBoundary,
            file: fs::File,
        ) -> Result<Rc<Self>, ObserverError> {
            let subject = Rc::new(Self {
                repository_id: pinned_repository_id(root, ai)?,
                lock_identity: file_identity(root, &file)?,
                _file: file,
                verification,
                pinned_root,
                root: root.into(),
                work_item_id: work_item_id.into(),
            });
            subject.require_subject(root, work_item_id)?;
            if subject.verification.pending()? {
                RecordStore::open(&subject)?.recover()?;
            }
            HELD_SUBJECTS.with_borrow_mut(|held| {
                held.retain(|entry| entry.strong_count() > 0);
                held.push(Rc::downgrade(&subject));
            });
            Ok(subject)
        }

        fn require_subject(&self, root: &Path, work_item_id: &str) -> Result<(), ObserverError> {
            if root != self.root || work_item_id != self.work_item_id {
                return Err(ObserverError::State {
                    path: root.into(),
                    message: "lifecycle_lock_subject_mismatch".into(),
                });
            }
            self.pinned_root.require_current()?;
            let root_dir = self.pinned_root.directory()?;
            let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai"))?;
            if pinned_repository_id(root, &ai)? != self.repository_id {
                return Err(ObserverError::State {
                    path: root.into(),
                    message: "lifecycle_lock_subject_mismatch".into(),
                });
            }
            let locks = open_cap_directory_nofollow_strict(&ai, "locks", &root.join(".ai/locks"))?;
            let lock_name = format!("{work_item_id}.lifecycle.lock");
            let file =
                read_lock_file(&locks, &lock_name, &root.join(".ai/locks").join(&lock_name))?;
            if file_identity(root, &file)? != self.lock_identity
                || legacy_closeout_source::directory_identity(root, &locks)?
                    != legacy_closeout_source::directory_identity(
                        root,
                        &self.verification.directory,
                    )?
            {
                return Err(ObserverError::State {
                    path: root.into(),
                    message: "lifecycle_lock_identity_changed".into(),
                });
            }
            Ok(())
        }
    }
    fn read_lock_file(directory: &Dir, name: &str, path: &Path) -> Result<fs::File, ObserverError> {
        let mut options = cap_std::fs::OpenOptions::new();
        use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
        options.read(true).follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_fs_ext::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = directory
            .open_with(name, &options)
            .map_err(|source| ObserverError::Read {
                path: path.into(),
                source,
            })?
            .into_std();
        if !file
            .metadata()
            .map_err(|source| ObserverError::Read {
                path: path.into(),
                source,
            })?
            .is_file()
        {
            return Err(ObserverError::State {
                path: path.into(),
                message: "lifecycle lock must be a regular file".into(),
            });
        }
        Ok(file)
    }

    struct PublicationBoundary {
        directory: Dir,
        name: String,
        path: PathBuf,
    }

    impl PublicationBoundary {
        fn new(directory: Dir, root: &Path, work_item_id: &str) -> Self {
            let name = format!("{work_item_id}.verification-pending");
            let path = root.join(".ai/locks").join(&name);
            Self {
                directory,
                name,
                path,
            }
        }

        fn io(&self, source: std::io::Error) -> ObserverError {
            ObserverError::Read {
                path: self.path.clone(),
                source,
            }
        }

        fn pending(&self) -> Result<bool, ObserverError> {
            match self.directory.symlink_metadata(&self.name) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(self.io(error)),
                Ok(_) => Ok(true),
            }
        }

        fn require_committed(&self) -> Result<(), ObserverError> {
            if self.pending()? {
                return Err(ObserverError::State {
                    path: self.path.clone(),
                    message: "verification_publication_incomplete".into(),
                });
            }
            Ok(())
        }

        fn begin(&self) -> Result<(), ObserverError> {
            let mut options = CapOpenOptions::new();
            options
                .write(true)
                .create_new(true)
                .follow(FollowSymlinks::No);
            self.directory
                .open_with(&self.name, &options)
                .map(drop)
                .map_err(|error| self.io(error))
        }

        fn finish(&self) -> Result<(), ObserverError> {
            self.directory
                .remove_file(&self.name)
                .map_err(|error| self.io(error))
        }
    }

    #[cfg(test)]
    std::thread_local! {
        pub(super) static ON_COMMITTED_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ReadMode {
        Ordinary,
        Provider,
        Publishing,
    }

    fn inherited_subject(root: &Path, work_item_id: &str) -> (Option<Rc<LockedSubject>>, bool) {
        HELD_SUBJECTS.with_borrow(|held| {
            let mut live = held.iter().filter_map(Weak::upgrade);
            let existing = live
                .clone()
                .find(|s| s.root == root && s.work_item_id == work_item_id);
            (existing, live.next().is_some())
        })
    }

    fn shared_subject(
        root: &Path,
        work_item_id: &str,
        mode: ReadMode,
    ) -> Result<Option<Rc<LockedSubject>>, ObserverError> {
        let (existing, nested) = inherited_subject(root, work_item_id);
        if let Some(subject) = existing {
            subject.require_subject(root, work_item_id)?;
            subject.verification.require_committed()?;
            return Ok(Some(subject));
        }
        let pinned_root = legacy_closeout_source::PinnedRoot::open(root)?;
        let ai_path = root.join(".ai");
        let Some(ai) = evidence_store::open_optional_cap_directory_nofollow(
            &pinned_root.directory()?,
            ".ai",
            &ai_path,
        )?
        else {
            return Ok(None);
        };
        let locks_path = ai_path.join("locks");
        let locks = if mode == ReadMode::Publishing {
            create_and_open_cap_directory(&ai, "locks", &locks_path)?
        } else {
            let Some(locks) =
                evidence_store::open_optional_cap_directory_nofollow(&ai, "locks", &locks_path)?
            else {
                return Ok(None);
            };
            locks
        };
        let name = format!("{work_item_id}.lifecycle.lock");
        let path = locks_path.join(&name);
        let boundary = PublicationBoundary::new(locks, root, work_item_id);
        let file = match read_lock_file(&boundary.directory, &name, &path) {
            Ok(file) => file,
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                boundary.require_committed()?;
                if mode != ReadMode::Publishing {
                    return Ok(None);
                }
                open_or_create_cap_nofollow(&boundary.directory, &name, &path)?
            }
            Err(error) => return Err(error),
        };
        if nested || mode != ReadMode::Ordinary {
            file.try_lock_shared().map_err(|error| match error {
                std::fs::TryLockError::WouldBlock => ObserverError::State {
                    path: path.clone(),
                    message: "verification_publication_busy".into(),
                },
                std::fs::TryLockError::Error(source) => ObserverError::Read {
                    path: path.clone(),
                    source,
                },
            })?;
        } else {
            file.lock_shared().map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
        }
        if boundary.pending()? {
            file.unlock().map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            if nested || mode != ReadMode::Ordinary {
                file.try_lock().map_err(|e| match e {
                    std::fs::TryLockError::WouldBlock => ObserverError::State {
                        path: path.clone(),
                        message: "verification_publication_busy".into(),
                    },
                    std::fs::TryLockError::Error(source) => ObserverError::Read {
                        path: path.clone(),
                        source,
                    },
                })?;
            } else {
                file.lock()
                    .map_err(|source| ObserverError::Read { path, source })?;
            }
        }
        LockedSubject::new(root, work_item_id, pinned_root, &ai, boundary, file).map(Some)
    }

    pub(super) struct PublicationRead(Rc<LockedSubject>);

    impl PublicationRead {
        pub(super) fn hold(root: &Path, work_item_id: &str) -> Result<Self, ObserverError> {
            validate_work_item_id(work_item_id)?;
            shared_subject(root, work_item_id, ReadMode::Publishing)?
                .map(Self)
                .ok_or_else(|| ObserverError::State {
                    path: root.into(),
                    message: "registered provider has no protocol directory".into(),
                })
        }

        pub(super) fn require_current(&self) -> Result<(), ObserverError> {
            self.0.require_subject(&self.0.root, &self.0.work_item_id)?;
            self.0.verification.require_committed()
        }
    }

    pub(super) fn read_committed_for_contract<T>(
        root: &Path,
        contract: &Contract,
        read: impl Fn(&Path) -> Result<T, ObserverError>,
    ) -> Result<T, ObserverError> {
        if contract.work_item_id.trim().is_empty() {
            return read(root);
        }
        read_committed(root, &contract.work_item_id, read)
    }

    pub(super) fn read_committed<T>(
        root: &Path,
        work_item_id: &str,
        read: impl Fn(&Path) -> Result<T, ObserverError>,
    ) -> Result<T, ObserverError> {
        read_view(root, work_item_id, ReadMode::Ordinary, read)
    }

    pub(super) fn read_provider<T>(
        root: &Path,
        work_item_id: &str,
        read: impl Fn(&Path) -> Result<T, ObserverError>,
    ) -> Result<T, ObserverError> {
        read_view(root, work_item_id, ReadMode::Provider, read)
    }

    fn read_view<T>(
        root: &Path,
        work_item_id: &str,
        mode: ReadMode,
        read: impl Fn(&Path) -> Result<T, ObserverError>,
    ) -> Result<T, ObserverError> {
        validate_work_item_id(work_item_id)?;
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let open = || shared_subject(&root, work_item_id, mode);
        let guard = match open()? {
            Some(guard) => guard,
            None => {
                let legacy = read(&root);
                let Some(guard) = open()? else {
                    return legacy;
                };
                guard
            }
        };
        #[cfg(test)]
        if let Some(hook) = ON_COMMITTED_READ.take() {
            hook();
        }
        let value = read(&root)?;
        guard.require_subject(&root, work_item_id)?;
        Ok(value)
    }

    pub(super) fn acquire(
        root: &Path,
        work_item_id: &str,
    ) -> Result<LifecycleLockGuard, ObserverError> {
        if inherited_subject(root, work_item_id).0.is_some() {
            return Err(ObserverError::State {
                path: root.into(),
                message: "lifecycle_lock_reentrant_write".into(),
            });
        }
        let pinned_root = legacy_closeout_source::PinnedRoot::open(root)?;
        let root_dir = pinned_root.directory()?;
        let ai_path = root.join(".ai");
        let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &ai_path)?;
        let locks_path = ai_path.join("locks");
        let locks = create_and_open_cap_directory(&ai, "locks", &locks_path)?;
        let lock_name = format!("{work_item_id}.lifecycle.lock");
        let lock_path = locks_path.join(&lock_name);
        let lock = open_or_create_cap_nofollow(&locks, &lock_name, &lock_path)?;
        lock.lock().map_err(|source| ObserverError::Read {
            path: lock_path,
            source,
        })?;
        let boundary = PublicationBoundary::new(locks, root, work_item_id);
        LockedSubject::new(root, work_item_id, pinned_root, &ai, boundary, lock)
            .map(LifecycleLockGuard)
    }
    fn pinned_repository_id(root: &Path, ai: &Dir) -> Result<String, ObserverError> {
        let bytes = legacy_closeout_source::read_regular_cap_bounded(
            ai,
            "cockpit.toml",
            &root.join(".ai/cockpit.toml"),
            4 * 1024 * 1024,
        );
        let id = bytes
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| toml::from_str::<RepositoryConfig>(&text).ok())
            .and_then(|config| config.repository_id.parse::<Digest>().ok())
            .unwrap_or_else(|| path_derived_repository_id(root));
        Ok(id.to_string())
    }
    fn file_identity(path: &Path, file: &fs::File) -> Result<[u64; 2], ObserverError> {
        use cap_fs_ext::MetadataExt;
        let clone = file.try_clone().map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?;
        let metadata = cap_std::fs::File::from_std(clone)
            .metadata()
            .map_err(|source| ObserverError::Read {
                path: path.into(),
                source,
            })?;
        Ok([metadata.dev(), metadata.ino()])
    }
}
pub(crate) use lifecycle_lock_guard::LifecycleLockGuard;
fn acquire_lifecycle_lock(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleLockGuard, ObserverError> {
    validate_work_item_id(work_item_id)?;
    lifecycle_lock_guard::acquire(root, work_item_id)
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

pub fn observe(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<RepositoryObservation, ObserverError> {
    let canonical_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let canonical_snapshot_root =
        fs::canonicalize(&snapshot.root).map_err(|source| ObserverError::Read {
            path: snapshot.root.clone(),
            source,
        })?;
    if canonical_root != canonical_snapshot_root {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let mut files = Vec::new();
    collect_files(&canonical_root, &canonical_root, &mut files)?;
    files.sort_unstable();
    let mut languages = Vec::new();
    let mut build_systems = Vec::new();
    let mut test_roots = Vec::new();
    let mut quality_commands = Vec::new();
    let mut ci_surfaces = Vec::new();
    let mut critical_domains = Vec::new();
    for relative in &files {
        match relative
            .extension()
            .and_then(|extension| extension.to_str())
        {
            Some("rs") => languages.push(LanguageSignal::Rust),
            Some("py") => languages.push(LanguageSignal::Python),
            Some("js") | Some("jsx") => languages.push(LanguageSignal::JavaScript),
            Some("ts") | Some("tsx") => languages.push(LanguageSignal::TypeScript),
            Some("go") => languages.push(LanguageSignal::Go),
            _ => {}
        }
        let path = relative.to_string_lossy();
        let path_string = path.to_string();
        if path.starts_with("tests/") || path == "tests" {
            test_roots.push("tests/**".into());
        }
        if path.starts_with(".github/workflows/") {
            ci_surfaces.push(path_string.clone());
        }
        for (needle, domain) in [
            ("security", "security"),
            ("payment", "payment"),
            ("auth", "identity"),
            ("production", "production"),
            ("release", "release"),
        ] {
            if path.contains(needle) {
                critical_domains.push(domain.into());
            }
        }
        if path == "Cargo.toml" {
            build_systems.push(BuildSystem::Cargo);
            quality_commands.push(QualityCommand {
                program: "cargo".into(),
                args: vec!["test".into(), "--workspace".into()],
                state: "detected".into(),
            });
        } else if path == "package.json" {
            build_systems.push(BuildSystem::Npm);
        } else if path == "pyproject.toml" {
            build_systems.push(BuildSystem::Poetry);
        } else if path == "go.mod" {
            build_systems.push(BuildSystem::Go);
        } else if path == "Makefile" {
            build_systems.push(BuildSystem::Make);
        }
    }
    languages.sort_by_key(|value| format!("{value:?}"));
    languages.dedup();
    build_systems.sort_by_key(|value| format!("{value:?}"));
    build_systems.dedup();
    test_roots.sort();
    test_roots.dedup();
    ci_surfaces.sort();
    ci_surfaces.dedup();
    critical_domains.sort();
    critical_domains.dedup();
    let mut hasher = Sha256::new();
    for path in &files {
        hasher.update(path.to_string_lossy().as_bytes());
        hasher.update([0]);
    }
    let snapshot_digest = Digest::sha256_bytes(&hasher.finalize());
    Ok(RepositoryObservation {
        snapshot_digest,
        languages,
        build_systems,
        test_roots,
        quality_commands,
        ci_surfaces,
        critical_domains,
        dependency_fingerprint: snapshot
            .dependency_fingerprint
            .parse()
            .unwrap_or_else(|_| Digest::sha256_bytes(b"invalid-dependency-fingerprint")),
        files_read: files.len() + snapshot.files_read,
        cache_hit: false,
    })
}

pub fn observe_cached(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<RepositoryObservation, ObserverError> {
    let canonical_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if !canonical_root.join(".ai/cockpit.toml").is_file() {
        return observe(&canonical_root, snapshot);
    }
    let cache_path = canonical_root.join(".ai/decisions/observer-snapshot.json");
    if let Ok(cache) = read_json(&cache_path) {
        let matches = cache["treeDigest"] == snapshot.tree_digest
            && cache["diffDigest"] == snapshot.diff_digest
            && cache["dependencyFingerprint"] == snapshot.dependency_fingerprint;
        if matches
            && let Ok(mut observation) =
                serde_json::from_value::<RepositoryObservation>(cache["observation"].clone())
        {
            observation.cache_hit = true;
            return Ok(observation);
        }
    }
    let observation = observe(&canonical_root, snapshot)?;
    let cache = serde_json::json!({
        "treeDigest": snapshot.tree_digest,
        "diffDigest": snapshot.diff_digest,
        "dependencyFingerprint": snapshot.dependency_fingerprint,
        "observation": observation,
    });
    if let Some(parent) = cache_path.parent() {
        fs::create_dir_all(parent).map_err(|source| ObserverError::Read {
            path: parent.into(),
            source,
        })?;
    }
    atomic_json(&cache_path, &cache)?;
    Ok(observation)
}

pub fn classify_evolution(
    _profile: &cockpit_protocol::ProjectProfile,
    observation: &RepositoryObservation,
    snapshot: &RepositorySnapshot,
) -> Vec<EvolutionEvent> {
    snapshot
        .changed_paths
        .iter()
        .map(|path| {
            let normalized = path.replace('\\', "/");
            let is_governance = normalized.starts_with(".github/")
                || normalized.contains("security")
                || normalized.contains("release")
                || normalized.contains("branch-protection")
                || normalized.contains("production");
            let is_known_test = observation.test_roots.iter().any(|root| {
                root.strip_suffix("/**")
                    .is_some_and(|prefix| normalized.starts_with(&format!("{prefix}/")))
            });
            let is_new_capability = normalized.contains("playwright")
                || normalized.contains("cypress")
                || normalized.contains("nextest")
                || normalized.ends_with("playwright.config.ts")
                || normalized.ends_with("playwright.config.js");
            if is_governance {
                EvolutionEvent {
                    class: EvolutionClass::L3,
                    event_type: "governance_change".into(),
                    path: normalized,
                    action: "needs_human_decision".into(),
                }
            } else if is_new_capability {
                EvolutionEvent {
                    class: EvolutionClass::L2,
                    event_type: "new_test_framework".into(),
                    path: normalized,
                    action: "needs_confirmation".into(),
                }
            } else if is_known_test {
                EvolutionEvent {
                    class: EvolutionClass::L1,
                    event_type: "new_test".into(),
                    path: normalized,
                    action: "auto_absorb".into(),
                }
            } else {
                EvolutionEvent {
                    class: EvolutionClass::L0,
                    event_type: "content_change".into(),
                    path: normalized,
                    action: "auto_absorb".into(),
                }
            }
        })
        .collect()
}

pub fn profile_update_proposal(
    profile: &cockpit_protocol::ProjectProfile,
    events: &[EvolutionEvent],
) -> Option<ProfileUpdateProposal> {
    let candidate = events
        .iter()
        .find(|event| matches!(&event.class, EvolutionClass::L2 | EvolutionClass::L3))?;
    Some(ProfileUpdateProposal {
        from_profile_version: profile.profile_version,
        candidate: candidate.path.clone(),
        reason: candidate.event_type.clone(),
        requires_human_confirmation: true,
    })
}

pub fn confirm_profile_update(
    root: &Path,
    program: &str,
    args: &[String],
) -> Result<AttachedProfile, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let project_path = root.join(".ai/project.json");
    let current: AttachedProfile = read_json(&project_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: project_path.clone(),
            message: error.to_string(),
        })
    })?;
    let mut tests = current.tests.clone();
    let candidate = QualityCommand {
        program: program.into(),
        args: args.to_vec(),
        state: "verified".into(),
    };
    if !tests.contains(&candidate) {
        tests.push(candidate);
    }
    tests.sort_by(|left, right| {
        (left.program.as_str(), &left.args).cmp(&(right.program.as_str(), &right.args))
    });
    let profile_version = current.profile_version + 1;
    let profile = cockpit_protocol::ProjectProfile {
        profile_version,
        repository_id: current.repository_id.clone(),
        tests: tests.clone(),
        build_systems: current.build_systems.clone(),
    };
    let profile_digest =
        cockpit_protocol::digest_json(&profile).map_err(|error| ObserverError::State {
            path: project_path.clone(),
            message: error.to_string(),
        })?;
    let updated = AttachedProfile {
        profile_version,
        repository_id: current.repository_id,
        repository_schema_version: current.repository_schema_version,
        state: "calibrated".into(),
        profile_digest: Some(profile_digest.clone()),
        tests,
        build_systems: current.build_systems,
    };
    let value = serde_json::to_value(&updated).map_err(|error| ObserverError::State {
        path: project_path.clone(),
        message: error.to_string(),
    })?;
    atomic_json(&project_path, &value)?;
    let decision = serde_json::json!({
        "kind": "project_profile_confirmation",
        "profileVersion": profile_version,
        "profileDigest": profile_digest,
        "candidate": {"program": program, "args": args},
        "state": "confirmed",
        "createdAt": now(),
    });
    atomic_json(
        &root
            .join(".ai/decisions")
            .join(format!("profile-v{profile_version}.json")),
        &decision,
    )?;
    Ok(updated)
}

fn collect_files(
    root: &Path,
    current: &Path,
    output: &mut Vec<PathBuf>,
) -> Result<(), ObserverError> {
    let entries = fs::read_dir(current).map_err(|source| ObserverError::Read {
        path: current.into(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: current.into(),
            source,
        })?;
        let path = entry.path();
        if path
            .file_name()
            .is_some_and(|name| name == ".git" || name == "target")
        {
            continue;
        }
        if path.is_dir() {
            collect_files(root, &path, output)?;
        } else if path.is_file() {
            output.push(path.strip_prefix(root).unwrap_or(&path).to_path_buf());
        }
    }
    Ok(())
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod post_prepare_identity_tests {
    use super::{
        RepositoryVerificationPolicy, RepositoryVerificationRequest, attach,
        confirm_profile_update, run_repository_verification,
        run_repository_verification_with_post_prepare,
    };
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        process::Command,
        sync::mpsc,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    fn fixture(label: &str) -> (PathBuf, PathBuf, RepositoryVerificationRequest) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let parent = std::env::temp_dir().join(format!(
            "cockpit-post-prepare-{label}-{}-{nonce}",
            std::process::id()
        ));
        let root = parent.join("repo");
        fs::create_dir_all(&root).expect("fixture repository");
        fs::write(root.join("tracked.txt"), "before\n").expect("tracked file");
        fs::write(root.join(".gitignore"), ".counter\n").expect("counter ignore");
        for args in [
            vec!["init", "-q"],
            vec!["add", "."],
            vec![
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ],
        ] {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(args)
                    .status()
                    .expect("git")
                    .success()
            );
        }
        let tool = parent.join("count.sh");
        fs::write(
            &tool,
            b"#!/bin/sh\ncount=.counter; n=0; test -f $count && n=$(cat $count); echo $((n+1)) > $count\n",
        )
        .expect("script");
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).expect("executable");
        attach(&root).expect("attach");
        let program = tool.to_string_lossy().into_owned();
        confirm_profile_update(&root, &program, &[]).expect("confirm");
        let request = RepositoryVerificationRequest {
            node_id: "project-command-0".into(),
            program,
            args: vec![],
            scope: vec!["**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: format!("sha256:{}", "a".repeat(64)),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::ProfileAuthorized,
        };
        (root, parent, request)
    }

    #[test]
    fn revoked_task_cannot_spawn_the_cache_drift_fallback() {
        let (root, parent, mut request) = fixture("task-revoked-fallback");
        let wi = "WI-TASK-FALLBACK";
        let runtime = cockpit_protocol::RuntimeContext {
            runtime_version: "1.0.1".into(),
            protocol_version: 1,
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"isolated-fallback-runtime"),
        };
        let caller = cockpit_protocol::TaskAuthorizationCaller {
            schema_version: 1,
            actor: "agent:fallback-test".into(),
            authority_source: "fixture:local-owner".into(),
            assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
        };
        super::start_work_item_with_options_and_runtime(
            &root,
            wi,
            "bound fallback",
            "preserve withdrawal",
            &["tracked.txt".into()],
            &super::WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["never spawn a revoked fallback".into()],
                verification_commands: vec![request.program.clone()],
                task_authorization: Some(cockpit_protocol::TaskAuthorizationPolicy {
                    schema_version: 1,
                    agent_actor: caller.actor.clone(),
                    authority_source: caller.authority_source.clone(),
                    allowed_actions: vec![
                        "run_preflight".into(),
                        "checkpoint".into(),
                        "run_verification".into(),
                    ],
                    closeout_actions: vec![],
                    expires_at: Some("2099-01-01T00:00:00Z".into()),
                    public_target: None,
                }),
                ..Default::default()
            },
            &runtime,
        )
        .unwrap();
        let contract_path = root.join(format!(".ai/work-items/active/{wi}.contract.json"));
        super::preflight_work_item_with_runtime_report(&root, &contract_path, &runtime).unwrap();
        let contract = super::read_json(&contract_path).unwrap();
        let summary =
            super::read_json(&root.join(format!(".ai/work-items/active/{wi}.summary.json")))
                .unwrap();
        super::record_work_item_governance_controls_with_runtime(&root, wi, &::serde_json::json!({"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":wi,"repositoryId":super::repository_id(&root),
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(),"recordedBy":"agent:test-recorder",
            "reason":"Synthetic local fixture, not external human authentication."
        }}), &runtime).unwrap();
        super::checkpoint_work_item_with_caller(&root, wi, &runtime, Some(&caller)).unwrap();
        request.work_item_id = Some(wi.into());
        request.runtime_digest = runtime.runtime_digest.to_string();
        let first = super::run_repository_verification_with_task_authorization(
            &root,
            &request,
            &runtime,
            Some(&caller),
            |_node, _pid, _started| Ok(()),
        )
        .unwrap();
        assert!(first.receipt.passed);
        assert_eq!(first.receipt.processes_spawned, 1);
        let second = super::run_repository_verification_inner(
            &root,
            &request,
            |_node, _pid, _started| Ok(()),
            |prepared| {
                assert!(
                    prepared.candidate_loaded,
                    "must exercise a real reuse candidate"
                );
                let task = super::work_item_status_snapshot_with_runtime(&root, wi, &runtime)
                    .unwrap()
                    .task_authorization
                    .unwrap();
                super::record_work_item_governance_controls_with_runtime(
                    &root,
                    wi,
                    &::serde_json::json!({"taskAuthorizationTermination":{
                        "schemaVersion":1,"grantId":task.grant_id,"decision":"withdrawn",
                        "caller":caller,"reason":"withdraw between reuse and fallback"
                    }}),
                    &runtime,
                )
                .unwrap();
                let path = root.join(".ai/project.json");
                let mut bytes = fs::read(&path).unwrap();
                bytes.push(b'\n');
                fs::write(path, bytes).unwrap();
            },
            Some((&runtime, Some(&caller))),
            None,
            None,
        );
        let second = second.unwrap();
        assert!(!second.receipt.passed);
        assert_eq!(
            second.receipt.processes_spawned, 0,
            "fallback must stop at the actual child boundary"
        );
        assert!(
            second
                .receipt
                .execution_records
                .iter()
                .all(|record| !record.spawned)
        );
        assert_eq!(
            fs::read_to_string(root.join(".counter")).unwrap().trim(),
            "1"
        );
        fs::remove_dir_all(parent).unwrap();
    }

    fn assert_second_run_at_exact_boundary(identity_file: Option<&str>) {
        let label = identity_file.unwrap_or("unchanged");
        let (root, parent, request) = fixture(label);
        let first = run_repository_verification(&root, &request).expect("first execution");
        assert_eq!(first.receipt.processes_spawned, 1);
        assert_eq!(
            fs::read_to_string(root.join(".counter"))
                .expect("counter")
                .trim(),
            "1"
        );

        let (ready_tx, ready_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let worker_root = root.clone();
        let worker_request = request.clone();
        let worker = std::thread::spawn(move || {
            run_repository_verification_with_post_prepare(
                &worker_root,
                &worker_request,
                move |prepared| {
                    assert!(
                        prepared.candidate_loaded,
                        "barrier requires a loaded reusable candidate"
                    );
                    ready_tx.send(()).expect("ready signal");
                    release_rx
                        .recv_timeout(Duration::from_secs(10))
                        .expect("release after prepare");
                },
            )
        });
        let ready = ready_rx.recv_timeout(Duration::from_secs(10));
        let mutation = if ready.is_ok() {
            identity_file.map_or(Ok(()), |name| {
                let path = root.join(".ai").join(name);
                let mut bytes = fs::read(&path)?;
                bytes.push(b'\n');
                fs::write(path, bytes)
            })
        } else {
            Ok(())
        };
        let _ = release_tx.send(());
        let joined = worker.join();
        ready.expect("worker reached post-prepare barrier");
        mutation.expect("mutate identity bytes");
        let second = joined
            .expect("verification worker")
            .expect("second verification");
        let expected_count = if identity_file.is_some() { "2" } else { "1" };
        assert_eq!(
            second.receipt.nodes_reused,
            usize::from(identity_file.is_none())
        );
        assert_eq!(
            second.receipt.processes_spawned,
            usize::from(identity_file.is_some())
        );
        if identity_file.is_some() {
            assert_eq!(
                second.receipt.results[0].reason,
                "post_planning_binding_drift"
            );
        }
        assert_eq!(
            fs::read_to_string(root.join(".counter"))
                .expect("counter")
                .trim(),
            expected_count
        );
        fs::remove_dir_all(parent).expect("fixture cleanup");
    }

    #[test]
    fn unchanged_identity_reuses_candidate_after_post_prepare_barrier() {
        assert_second_run_at_exact_boundary(None);
    }

    #[test]
    fn cockpit_config_byte_drift_after_prepare_forces_execution() {
        assert_second_run_at_exact_boundary(Some("cockpit.toml"));
    }

    #[test]
    fn project_config_byte_drift_after_prepare_forces_execution() {
        assert_second_run_at_exact_boundary(Some("project.json"));
    }
}

#[cfg(test)]
mod environment_identity_tests {
    use super::{
        RepositoryVerificationPolicy, RepositoryVerificationRequest,
        effective_verification_environment, effective_verification_timeout_seconds,
        execution_environment_digest_from_values,
    };
    use crate::execution_context::merge_execution_environment;
    use std::{
        ffi::OsString,
        path::{Path, PathBuf},
    };

    fn digest(values: &[(&str, &str)]) -> String {
        execution_environment_digest_from_values(
            values
                .iter()
                .map(|(name, value)| (OsString::from(name), OsString::from(value))),
            Path::new("/tmp/ai-cockpit-environment-test"),
        )
        .expect("environment digest")
        .to_string()
    }

    #[test]
    fn mise_session_metadata_does_not_invalidate_exact_reuse() {
        let first = digest(&[
            ("PATH", "/usr/bin"),
            ("PWD", "/repo"),
            ("_", "/usr/bin/time"),
            ("OLDPWD", "/repo-a"),
            ("SHLVL", "2"),
            ("__MISE_SESSION", "session-a"),
            ("__MISE_ORIG_PATH", "/usr/bin"),
            ("CODEX_SESSION_ID", "turn-a"),
            ("CODEX_THREAD_ID", "thread-a"),
        ]);
        let second = digest(&[
            ("PATH", "/usr/bin"),
            ("PWD", "/repo"),
            ("_", "/usr/bin/env"),
            ("OLDPWD", "/repo-b"),
            ("SHLVL", "3"),
            ("__MISE_SESSION", "session-b"),
            ("__MISE_ORIG_PATH", "/opt/bin"),
            ("CODEX_SESSION_ID", "turn-b"),
            ("CODEX_THREAD_ID", "thread-b"),
        ]);
        assert_eq!(first, second);
    }

    #[test]
    fn command_environment_changes_still_invalidate_exact_reuse() {
        let first = digest(&[("PATH", "/usr/bin"), ("PWD", "/repo")]);
        let second = digest(&[("PATH", "/opt/toolchain"), ("PWD", "/repo")]);
        assert_ne!(first, second);
    }

    #[test]
    fn cargo_verification_preserves_explicit_non_incremental_target() {
        let environment = effective_verification_environment(
            Path::new("/repo"),
            "cargo",
            vec![
                (OsString::from("HOME"), OsString::from("/Users/tester")),
                (
                    OsString::from("CARGO_TARGET_DIR"),
                    OsString::from("/repo/target"),
                ),
                (OsString::from("CARGO_INCREMENTAL"), OsString::from("1")),
            ],
        );
        let target = environment
            .iter()
            .find(|(name, _)| name == "CARGO_TARGET_DIR")
            .map(|(_, value)| value.to_string_lossy());
        assert_eq!(target.as_deref(), Some("/repo/target"));
        assert!(
            environment
                .iter()
                .any(|(name, value)| { name == "CARGO_INCREMENTAL" && value == "0" })
        );
    }

    #[test]
    fn pinned_cargo_execution_preserves_inherited_target_directory() {
        let merged = merge_execution_environment(
            vec![
                (OsString::from("HOME"), OsString::from("/isolated/home")),
                (
                    OsString::from("CARGO_TARGET_DIR"),
                    OsString::from("/isolated/cargo/target"),
                ),
            ],
            vec![(
                OsString::from("DYLD_LIBRARY_PATH"),
                OsString::from("/staged/lib"),
            )],
        );
        let environment = effective_verification_environment(Path::new("/repo"), "cargo", merged);
        let target = environment
            .iter()
            .find(|(name, _)| name == "CARGO_TARGET_DIR")
            .map(|(_, value)| value.to_string_lossy());
        assert_eq!(target.as_deref(), Some("/isolated/cargo/target"));
        assert!(
            environment
                .iter()
                .any(|(name, value)| { name == "DYLD_LIBRARY_PATH" && value == "/staged/lib" })
        );
    }

    #[test]
    fn non_cargo_verification_keeps_declared_environment() {
        let environment = effective_verification_environment(
            Path::new("/repo"),
            "python3",
            vec![
                (
                    OsString::from("CARGO_TARGET_DIR"),
                    OsString::from("/repo/target"),
                ),
                (OsString::from("CARGO_INCREMENTAL"), OsString::from("1")),
            ],
        );
        assert_eq!(environment[0].1, "/repo/target");
        assert_eq!(environment[1].1, "1");
    }

    #[test]
    fn cargo_verification_defaults_to_checkout_specific_home_target_when_not_declared() {
        let root = tempfile::tempdir().expect("checkout");
        let other_root = tempfile::tempdir().expect("other checkout");
        let home = tempfile::tempdir().expect("absolute home");
        let home_path = home.path().to_path_buf();
        let environment = effective_verification_environment(
            root.path(),
            "cargo",
            vec![(OsString::from("HOME"), home_path.as_os_str().to_owned())],
        );
        let target = environment
            .iter()
            .find(|(name, _)| name == "CARGO_TARGET_DIR")
            .map(|(_, value)| PathBuf::from(value.to_owned()));
        let expected_target = home_path.join(".cache/ai-cockpit-verify-target");
        assert!(
            target
                .as_deref()
                .is_some_and(|path| path.starts_with(&expected_target))
        );
        assert_ne!(target.as_deref(), Some(expected_target.as_path()));
        let other_environment = effective_verification_environment(
            other_root.path(),
            "cargo",
            vec![(OsString::from("HOME"), home_path.as_os_str().to_owned())],
        );
        let other_target = other_environment
            .iter()
            .find(|(name, _)| name == "CARGO_TARGET_DIR")
            .map(|(_, value)| PathBuf::from(value.to_owned()));
        assert_ne!(target, other_target);
        assert!(
            environment
                .iter()
                .any(|(name, value)| { name == "CARGO_INCREMENTAL" && value == "0" })
        );
    }

    #[test]
    fn empty_home_still_gets_an_absolute_checkout_specific_cargo_target() {
        let root = tempfile::tempdir().expect("checkout");
        let other_root = tempfile::tempdir().expect("other checkout");
        let target_for = |checkout: &Path| {
            effective_verification_environment(
                checkout,
                "cargo",
                vec![(OsString::from("HOME"), OsString::new())],
            )
            .into_iter()
            .find(|(name, _)| name == "CARGO_TARGET_DIR")
            .map(|(_, value)| PathBuf::from(value))
            .expect("derived target")
        };
        let target = target_for(root.path());
        assert!(
            target.is_absolute(),
            "target must not depend on process cwd: {target:?}"
        );
        assert_ne!(target, target_for(other_root.path()));
    }

    #[test]
    fn cargo_executable_case_variant_keeps_package_deadline_and_target_isolation() {
        let root = tempfile::tempdir().expect("checkout");
        let request = RepositoryVerificationRequest {
            node_id: "package-test".into(),
            program: "Cargo.exe".into(),
            args: vec!["test".into(), "--package".into(), "cockpit-cli".into()],
            scope: Vec::new(),
            stage: "test".into(),
            runner: "local".into(),
            runtime_digest: "runtime".into(),
            base_commit: None,
            workers: 1,
            work_item_id: None,
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        };
        assert_eq!(effective_verification_timeout_seconds(&request), 600);
        assert!(
            effective_verification_environment(root.path(), &request.program, Vec::new())
                .iter()
                .any(|(name, _)| name == "CARGO_TARGET_DIR")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_mixed_case_explicit_cargo_target_takes_precedence() {
        let root = tempfile::tempdir().expect("checkout");
        let caller_target = root.path().join("caller-target");
        let environment = effective_verification_environment(
            root.path(),
            "cargo.exe",
            vec![
                (OsString::from("HOME"), root.path().as_os_str().to_owned()),
                (
                    OsString::from("Cargo_Target_Dir"),
                    caller_target.as_os_str().to_owned(),
                ),
            ],
        );
        let targets = environment
            .iter()
            .filter(|(name, _)| {
                name.to_string_lossy()
                    .eq_ignore_ascii_case("CARGO_TARGET_DIR")
            })
            .collect::<Vec<_>>();
        assert_eq!(
            targets.len(),
            1,
            "Windows child env must have one target key"
        );
        assert_eq!(PathBuf::from(&targets[0].1), caller_target);
    }
}

#[cfg(test)]
mod canonical_clean_comparison_tests {
    use super::*;
    use crate::material_review::{
        MaterialReviewEntry, MaterialReviewRequest, MaterialScannerAssessment,
    };
    use crate::rust_material::MaterialUnknownCause;
    use cockpit_git::{ChangeContentState, ChangeEvidence, ChangeKind};
    const SCANNER_SEMANTIC_VERSION: &str = "isolated-fixture";
    const ANALYSIS_TARGET_SEMANTIC_PROFILE: &str = "isolated-fixture";
    #[test]
    fn canonical_clean_comparison_discharge_keeps_exact_proof_boundaries() {
        let change = ChangeEvidence {
            path: "crates/material.rs".into(),
            kind: ChangeKind::Modified,
            added_lines: Vec::from(["    let token_count = 2;".into()]),
            added_line_origins: vec![cockpit_git::AddedLineOrigin {
                after_line: 2,
                hunk_index: 0,
            }],
            removed_lines: vec!["    let count = 1;".into()],
            after_text: None,
            content_state: ChangeContentState::Text,
        };
        assert_eq!(
            rust_material::diagnose_rust_material(&change).unknown_cause,
            Some(MaterialUnknownCause::MissingCompleteSource)
        );
        let digest = Digest::sha256_bytes(b"isolated canonical inspection fixture");
        let request = MaterialReviewRequest {
            schema_version: 1,
            repository_id: "fixture-repository".into(),
            work_item_id: "WI-CLEAN-COMPARISON-FIXTURE".into(),
            contract_digest: digest.clone(),
            immutable_contract_base_revision: "base".into(),
            source_snapshot_digest: digest.clone(),
            material_manifest_digest: digest.clone(),
            scanner_semantic_version: SCANNER_SEMANTIC_VERSION.into(),
            analysis_implementation_digest: digest.clone(),
            analysis_target_semantic_profile: ANALYSIS_TARGET_SEMANTIC_PROFILE.into(),
            material_inspection_review_profile_digest: None,
            effective_policy_digest: digest.clone(),
            entries: vec![MaterialReviewEntry {
                path: change.path.clone(),
                kind: "modified".into(),
                content_state: "text".into(),
                scanner_assessment: MaterialScannerAssessment::Clean,
                unknown_cause: None,
                reviewable: false,
                changed_hunk_digest: cockpit_protocol::digest_json(&(
                    &change.added_lines,
                    change
                        .added_line_origins
                        .iter()
                        .map(|origin| (origin.after_line, origin.hunk_index))
                        .collect::<Vec<_>>(),
                    &change.removed_lines,
                ))
                .unwrap(),
                after_blob_digest: Some(digest.clone()),
            }],
            raw_unknown_codes: Vec::new(),
            finding_codes: Vec::new(),
            test_finding_review_receipt: None,
            test_finding_review_plan: None,
            blocked_by_finding: false,
            review_enabled: false,
            review_diagnostic: None,
            request_digest: digest.clone(),
            reviewed_source_head: "a".repeat(40),
        };
        let snapshot = RepositorySnapshot {
            root: ".".into(),
            git_root: ".".into(),
            head: Some(request.reviewed_source_head.clone()),
            changed_paths: vec![change.path.clone()],
            change_evidence: vec![change],
            git_calls: 0,
            tree_digest: digest.to_string(),
            diff_digest: digest.to_string(),
            dependency_fingerprint: digest.to_string(),
            files_read: 0,
            files_hashed: 0,
            bytes_read: 0,
            bytes_hashed: 0,
            source_tree_digest: None,
        };
        assert!(comparison_material_is_completely_inspected(
            &snapshot, &request
        ));
        let mut foreign = snapshot.clone();
        foreign.head = Some("b".repeat(40));
        assert!(!comparison_material_is_completely_inspected(
            &foreign, &request
        ));
        for field in ["missing", "path", "kind", "hunk", "cause", "blob"] {
            let mut invalid = request.clone();
            match field {
                "missing" => invalid.entries.clear(),
                "path" => invalid.entries[0].path = "crates/other.rs".into(),
                "kind" => invalid.entries[0].kind = "added".into(),
                "hunk" => {
                    invalid.entries[0].changed_hunk_digest = Digest::sha256_bytes(b"other hunk")
                }
                "cause" => {
                    invalid.entries[0].unknown_cause = Some(MaterialUnknownCause::ParseUnavailable)
                }
                "blob" => invalid.entries[0].after_blob_digest = None,
                _ => unreachable!(),
            }
            assert!(
                !comparison_material_is_completely_inspected(&snapshot, &invalid),
                "{field}"
            );
        }
        for assessment in [
            MaterialScannerAssessment::Finding,
            MaterialScannerAssessment::Unknown,
        ] {
            let mut invalid = request.clone();
            invalid.entries[0].scanner_assessment = assessment;
            assert!(!comparison_material_is_completely_inspected(
                &snapshot, &invalid
            ));
        }
        for state in [
            ChangeContentState::Binary,
            ChangeContentState::TooLarge,
            ChangeContentState::Unavailable,
        ] {
            let mut invalid = snapshot.clone();
            invalid.change_evidence[0].content_state = state;
            assert!(!comparison_material_is_completely_inspected(
                &invalid, &request
            ));
        }
        let mut wrong_origin = snapshot.clone();
        wrong_origin.change_evidence[0].added_line_origins[0].after_line += 1;
        assert!(!comparison_material_is_completely_inspected(
            &wrong_origin,
            &request
        ));
        let mut extra = snapshot.clone();
        let mut extra_change = extra.change_evidence[0].clone();
        extra_change.path = "crates/uninspected.rs".into();
        extra.change_evidence.push(extra_change);
        assert!(!comparison_material_is_completely_inspected(
            &extra, &request
        ));
        let mut unknown = request.clone();
        unknown
            .raw_unknown_codes
            .push("repository_material_inspection_unavailable".into());
        assert!(!comparison_material_is_completely_inspected(
            &snapshot, &unknown
        ));
        let mut finding = request.clone();
        finding.blocked_by_finding = true;
        assert!(!comparison_material_is_completely_inspected(
            &snapshot, &finding
        ));
    }
}

#[cfg(test)]
mod scope_pattern_relation_tests {
    use super::{
        ScopeRelation, declared_scope_allows_path, scope_pattern_matches_path,
        scope_pattern_relation, scope_requires_documentation_projection,
    };

    const RECEIPT_PATTERN: &str = ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.*.json";

    #[test]
    fn single_component_filename_pattern_matches_exact_digest_receipts() {
        for digest in ["a".repeat(64), "b".repeat(64)] {
            let receipt =
                format!(".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.{digest}.json");
            assert_eq!(
                scope_pattern_matches_path(RECEIPT_PATTERN, &receipt),
                Some(true),
                "receipt path: {receipt}"
            );
        }
    }

    #[test]
    fn single_component_filename_pattern_rejects_foreign_or_mismatched_paths() {
        for path in [
            ".ai/decisions/WI-OTHER.preflight-review.aaaaaaaa.json",
            ".ai/decisions/WI-TASK-AUTHORIZATION.xpreflight-review.aaaaaaaa.json",
            ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.toml",
            ".ai/other/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json",
            ".ai/decisions/nested/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json",
        ] {
            assert_eq!(
                scope_pattern_matches_path(RECEIPT_PATTERN, path),
                Some(false),
                "out-of-pattern path: {path}"
            );
        }
    }

    #[test]
    fn star_is_limited_to_one_path_component() {
        assert_eq!(
            scope_pattern_matches_path("*", "directory/file.json"),
            Some(false)
        );
        assert_eq!(scope_pattern_matches_path("*", "file.json"), Some(true));
        assert_eq!(
            scope_pattern_matches_path("directory/*.json", "directory/nested/file.json"),
            Some(false)
        );
        assert_eq!(
            scope_pattern_matches_path("directory/*.json", "directory/file.json"),
            Some(true)
        );
        assert_eq!(
            scope_pattern_matches_path("**", "directory/nested/file.json"),
            Some(true)
        );
        assert_eq!(
            scope_pattern_relation("*", "directory/file.json"),
            ScopeRelation::Unknown,
            "pattern overlap stays separate from path membership"
        );
    }

    #[test]
    fn unsafe_or_unsupported_patterns_remain_unknown() {
        for (pattern, path) in [
            (
                RECEIPT_PATTERN,
                "../.ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json",
            ),
            (
                RECEIPT_PATTERN,
                "/.ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json",
            ),
            (
                ".ai/**/preflight-review.*.json",
                ".ai/decisions/preflight-review.a.json",
            ),
            (
                ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.?.json",
                ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json",
            ),
            (
                ".ai/decisions/WI-*/preflight-review.*.json",
                ".ai/decisions/WI-TASK-AUTHORIZATION/preflight-review.a.json",
            ),
        ] {
            assert_eq!(
                scope_pattern_matches_path(pattern, path),
                None,
                "unsupported or unsafe membership: {pattern:?} ↔ {path:?}"
            );
        }
    }

    #[test]
    fn an_out_of_scope_match_or_unknown_still_denies_membership() {
        let scope = vec![RECEIPT_PATTERN.to_owned()];
        let receipt = ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json";
        assert!(declared_scope_allows_path(&scope, &[], receipt));
        assert!(!declared_scope_allows_path(
            &scope,
            &[receipt.to_owned()],
            receipt
        ));
        assert!(!declared_scope_allows_path(
            &scope,
            &[".ai/**/preflight-review.*.json".to_owned()],
            receipt
        ));
    }

    #[test]
    fn unrelated_code_scope_does_not_require_documentation_projection() {
        let scope = vec!["src/**/*.rs".to_owned()];
        let projections = vec!["docs/reference/commands.md".to_owned()];
        assert!(!scope_requires_documentation_projection(
            &scope,
            &projections
        ));
    }

    #[test]
    fn unrelated_out_of_scope_prefix_does_not_block_receipt_membership() {
        let scope = vec![RECEIPT_PATTERN.to_owned()];
        let out_of_scope = vec!["other/**/*.rs".to_owned()];
        let receipt = ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json";
        assert!(declared_scope_allows_path(&scope, &out_of_scope, receipt));
    }

    #[test]
    fn exact_paths_and_directory_prefix_patterns_keep_their_existing_meaning() {
        assert_eq!(
            scope_pattern_relation(
                "crates/cockpit-repository/**",
                "crates/cockpit-repository/src/lib.rs"
            ),
            ScopeRelation::Overlap
        );
        assert_eq!(
            scope_pattern_relation("docs/work-items/**", "crates/cockpit-repository/src/lib.rs"),
            ScopeRelation::Disjoint
        );
        assert_eq!(
            scope_pattern_relation("README.md", "src/lib.rs"),
            ScopeRelation::Disjoint
        );
        assert_eq!(
            scope_pattern_relation(
                "**",
                ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json"
            ),
            ScopeRelation::Overlap
        );
        assert_eq!(
            scope_pattern_matches_path(
                "crates/cockpit-repository/**",
                "crates/cockpit-repository/src/lib.rs"
            ),
            Some(true)
        );
        assert_eq!(
            scope_pattern_matches_path(
                "docs/work-items/**",
                "crates/cockpit-repository/src/lib.rs"
            ),
            Some(false)
        );
        assert_eq!(
            scope_pattern_matches_path("README.md", "README.md"),
            Some(true)
        );
        assert_eq!(
            scope_pattern_matches_path("README.md", "docs/reference.md"),
            Some(false)
        );
    }
}

#[cfg(test)]
mod evidence_class_stage_projection_tests {
    use super::*;
    use cockpit_protocol::EvidenceClassStage;
    use serde_json::{Value, json};

    fn persist_contract(root: &Path, contract: &Contract) -> Digest {
        for phase in ["active", "archive"] {
            let path = root.join(format!(".ai/work-items/{phase}/WI-STAGES.contract.json"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, serde_json::to_vec(contract).unwrap()).unwrap();
        }
        contract_digest(&root.join(".ai/work-items/active/WI-STAGES.contract.json")).unwrap()
    }

    fn fixture() -> (tempfile::TempDir, Contract, Value) {
        let directory = tempfile::tempdir().unwrap();
        let contract: Contract = serde_json::from_value(json!({
            "protocolVersion":1,"repositoryId":"stage-fixture","workItemId":"WI-STAGES",
            "intent":{"businessGoal":"bounded verification","userGoal":"finish honestly",
                "problem":"final evidence is produced later","constraints":[],"nonGoals":[],"rationale":"staged evidence"},
            "goal":"preserve completion evidence","scope":["**"],"outOfScope":[],
            "risk":"low","authority":"authorized","acceptanceCriteria":["all final classes required"],
            "requiredEvidenceClasses":["inputs","adopter"],"baseRevision":"base",
            "projectProfileDigest":Digest::sha256_bytes(b"profile"),
            "repositorySnapshotDigest":Digest::sha256_bytes(b"snapshot"),
            "governanceProfile":{"evidenceClassStages":{"schemaVersion":1,"classes":[
                {"class":"adopter","requiredFrom":"finish"}]}},
            "requiredRuntimeCapabilities":[cockpit_protocol::EVIDENCE_CLASS_STAGES_CAPABILITY]
        })).unwrap();
        contract.validate().unwrap();
        let digest = persist_contract(directory.path(), &contract);
        fs::create_dir_all(directory.path().join(".ai/evidence")).unwrap();
        fs::write(
            directory.path().join(".ai/evidence/input.txt"),
            b"input checked\n",
        )
        .unwrap();
        let summary = json!({"evidenceClasses":{
            "schemaVersion":1,
            "contractDigest":digest,
            "items":[{"class":"inputs","evidence":[{
                "type":"fixture","path":".ai/evidence/input.txt","locator":"all",
                "verification":"passed","digest":Digest::sha256_bytes(b"input checked\n")
            }]}]
        }});
        (directory, contract, summary)
    }

    #[test]
    fn evidence_stages_execution_projection_does_not_satisfy_completion() {
        let (directory, contract, mut summary) = fixture();
        let root = directory.path();
        require_verification_custom_evidence(root, &contract, &summary).unwrap();
        for archived in [false, true] {
            assert_eq!(
                evidence_class_projection_state(root, &contract, &summary, archived).unwrap(),
                EvidenceState::Missing
            );
        }
        let mut adopter = summary["evidenceClasses"]["items"][0].clone();
        adopter["class"] = json!("adopter");
        summary["evidenceClasses"]["items"]
            .as_array_mut()
            .unwrap()
            .push(adopter);
        for archived in [false, true] {
            assert_eq!(
                evidence_class_projection_state(root, &contract, &summary, archived).unwrap(),
                EvidenceState::Complete
            );
        }
        fs::write(root.join(".ai/evidence/input.txt"), b"changed\n").unwrap();
        assert_eq!(
            evidence_class_projection_state_at(
                root,
                &contract,
                &summary,
                false,
                EvidenceClassStage::Verification
            )
            .unwrap(),
            EvidenceState::Stale
        );
        assert_eq!(
            evidence_class_projection_state(root, &contract, &summary, false).unwrap(),
            EvidenceState::Stale
        );
    }

    #[test]
    fn evidence_stages_prerequisite_faults_remain_fail_closed() {
        for (case, expected) in [
            ("absent", EvidenceState::Missing),
            ("missing_file", EvidenceState::Missing),
            ("stale_file", EvidenceState::Stale),
            ("foreign_contract", EvidenceState::Stale),
            ("foreign_class", EvidenceState::Contradictory),
            ("duplicate", EvidenceState::Contradictory),
            ("malformed", EvidenceState::Contradictory),
            ("not_passed", EvidenceState::Missing),
            ("escape", EvidenceState::Contradictory),
            ("directory", EvidenceState::Contradictory),
        ] {
            let (directory, contract, mut summary) = fixture();
            let path = directory.path().join(".ai/evidence/input.txt");
            match case {
                "absent" => summary = json!({}),
                "missing_file" => fs::remove_file(&path).unwrap(),
                "stale_file" => fs::write(&path, b"wrong").unwrap(),
                "foreign_contract" => {
                    summary["evidenceClasses"]["contractDigest"] =
                        json!(Digest::sha256_bytes(b"foreign"))
                }
                "foreign_class" => {
                    summary["evidenceClasses"]["items"][0]["class"] = json!("foreign")
                }
                "duplicate" => {
                    let item = summary["evidenceClasses"]["items"][0].clone();
                    summary["evidenceClasses"]["items"]
                        .as_array_mut()
                        .unwrap()
                        .push(item);
                }
                "malformed" => summary["evidenceClasses"]["schemaVersion"] = json!(2),
                "not_passed" => {
                    summary["evidenceClasses"]["items"][0]["evidence"][0]["verification"] =
                        json!("unverified")
                }
                "escape" => {
                    summary["evidenceClasses"]["items"][0]["evidence"][0]["path"] =
                        json!("../foreign")
                }
                "directory" => {
                    fs::remove_file(&path).unwrap();
                    fs::create_dir(&path).unwrap();
                }
                _ => unreachable!(),
            }
            assert_eq!(
                evidence_class_projection_state_at(
                    directory.path(),
                    &contract,
                    &summary,
                    false,
                    EvidenceClassStage::Verification
                )
                .unwrap(),
                expected,
                "{case}"
            );
            assert!(
                require_verification_custom_evidence(directory.path(), &contract, &summary)
                    .is_err(),
                "{case}"
            );
        }
    }

    #[test]
    fn evidence_stages_missing_final_is_allowed_but_supplied_corruption_is_not() {
        let (directory, mut contract, mut summary) = fixture();
        contract.governance_profile.as_mut().unwrap()["evidenceClassStages"]["classes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"class":"inputs","requiredFrom":"finish"}));
        summary["evidenceClasses"]["contractDigest"] =
            json!(persist_contract(directory.path(), &contract));
        assert_eq!(
            evidence_class_projection_state_at(
                directory.path(),
                &contract,
                &json!({}),
                false,
                EvidenceClassStage::Verification
            )
            .unwrap(),
            EvidenceState::Complete
        );
        summary["evidenceClasses"]["items"][0]["evidence"][0]["digest"] =
            json!(Digest::sha256_bytes(b"tampered"));
        assert_eq!(
            evidence_class_projection_state_at(
                directory.path(),
                &contract,
                &summary,
                false,
                EvidenceClassStage::Verification
            )
            .unwrap(),
            EvidenceState::Stale
        );
        contract.governance_profile = None;
        contract.required_runtime_capabilities.clear();
        persist_contract(directory.path(), &contract);
        assert_eq!(
            evidence_class_projection_state_at(
                directory.path(),
                &contract,
                &json!({}),
                false,
                EvidenceClassStage::Verification
            )
            .unwrap(),
            EvidenceState::Missing,
            "undeclared legacy classes remain execution prerequisites"
        );
    }

    #[test]
    fn evidence_stages_supplied_pending_final_is_not_an_integrity_claim() {
        for evidence in [
            json!([]),
            json!([{
                "type":"fixture","path":".ai/evidence/input.txt","locator":"all",
                "verification":"unverified","digest":Digest::sha256_bytes(b"input checked\n")
            }]),
        ] {
            let (directory, contract, mut summary) = fixture();
            require_verification_custom_evidence(directory.path(), &contract, &summary).unwrap();
            summary["evidenceClasses"]["items"]
                .as_array_mut()
                .unwrap()
                .push(json!({"class":"adopter","evidence":evidence}));
            for boundary in [EvidenceClassStage::Verification, EvidenceClassStage::Finish] {
                assert_eq!(
                    evidence_class_projection_state_at(
                        directory.path(),
                        &contract,
                        &summary,
                        false,
                        boundary,
                    )
                    .unwrap(),
                    EvidenceState::Missing
                );
            }
            assert!(
                require_verification_custom_evidence(directory.path(), &contract, &summary)
                    .is_err()
            );
        }
    }

    #[test]
    fn evidence_stages_legacy_duplicate_requirement_is_not_silently_satisfied() {
        let (directory, mut contract, mut summary) = fixture();
        contract.governance_profile = None;
        contract.required_runtime_capabilities.clear();
        contract.required_evidence_classes = vec!["inputs".into(), "inputs".into()];
        summary["evidenceClasses"]["contractDigest"] =
            json!(persist_contract(directory.path(), &contract));
        assert_eq!(
            evidence_class_projection_state_at(
                directory.path(),
                &contract,
                &summary,
                false,
                EvidenceClassStage::Verification
            )
            .unwrap(),
            EvidenceState::Missing
        );
    }

    #[cfg(unix)]
    #[test]
    fn evidence_stages_symlink_prerequisite_remains_rejected() {
        let (directory, contract, summary) = fixture();
        let path = directory.path().join(".ai/evidence/input.txt");
        fs::rename(&path, path.with_extension("original")).unwrap();
        std::os::unix::fs::symlink("input.original", &path).unwrap();
        assert_eq!(
            evidence_class_projection_state_at(
                directory.path(),
                &contract,
                &summary,
                false,
                EvidenceClassStage::Verification
            )
            .unwrap(),
            EvidenceState::Contradictory
        );
    }
}

#[cfg(test)]
mod same_green_material_gate_tests {
    use super::*;
    use serde_json::json;
    use std::process::Command;

    const WORK_ITEM_ID: &str = "WI-SAME-GREEN-MATERIAL-GATE";

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .expect("run fixture Git command");
        assert!(
            output.status.success(),
            "Git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .expect("fixture Git output is UTF-8")
            .trim()
            .to_owned()
    }

    fn commit(root: &Path, message: &str) {
        git(
            root,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                message,
            ],
        );
    }

    fn fixture() -> (tempfile::TempDir, Contract, PathBuf, PathBuf, PathBuf) {
        let directory = tempfile::tempdir().expect("isolated repository");
        let fixture_root = directory.path().join("..").join(
            directory
                .path()
                .file_name()
                .expect("fixture directory name"),
        );
        let root = fs::canonicalize(fixture_root).expect("canonical fixture root");
        git(&root, &["init", "-q"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        fs::create_dir(root.join("src")).expect("source directory");

        let padding = "// bounded comparison padding\n".repeat(12_000);
        fs::write(
            root.join("src/clean.rs"),
            format!("{padding}fn material() {{ let count = 1; }}\n"),
        )
        .expect("baseline source");
        git(&root, &["add", "."]);
        commit(&root, "base");
        let base = git(&root, &["rev-parse", "HEAD"]);
        attach(&root).expect("attach isolated repository");
        let project: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join(".ai/project.json")).unwrap()).unwrap();

        fs::write(
            root.join("src/clean.rs"),
            format!("{padding}fn material() {{ let token_count = 2; }}\n"),
        )
        .expect("candidate clean source");
        fs::write(
            root.join("src/reviewed.rs"),
            "fn material() -> String { let mut label = String::from(\"token\"); label.push_str(\"ization\"); label }\n",
        )
        .expect("candidate reviewable source");
        git(&root, &["add", "src"]);
        commit(&root, "candidate");

        let contract: Contract = serde_json::from_value(json!({
            "protocolVersion": 1,
            "repositoryId": repository_id(&root).to_string(),
            "workItemId": WORK_ITEM_ID,
            "intent": "review exact committed syntax",
            "goal": "require current material evidence despite unchanged green Summary fields",
            "scope": ["src/**"],
            "outOfScope": [],
            "risk": "high",
            "authority": "authorized",
            "acceptanceCriteria": ["reject stale, missing, and tampered material receipts"],
            "requiredEvidenceClasses": [],
            "baseRevision": base,
            "projectProfileDigest": project["profileDigest"],
            "repositorySnapshotDigest": Digest::sha256_bytes(b"same-green fixture snapshot"),
            "requiredRuntimeCapabilities": [cockpit_protocol::MATERIAL_INSPECTION_REVIEW_CAPABILITY],
            "governanceProfile": {"materialInspectionReview": {
                "schemaVersion": 1,
                "permittedUnknown": "repository_material_inspection_unavailable",
                "permittedCause": "readable_committed_rust_syntax_unknown",
                "assurance": "self_declared",
                "reviewerActor": "agent:fixture",
                "authoritySource": "isolated-same-green-test",
                "acceptResidualRisk": true
            }}
        }))
        .expect("fixture Contract");

        let active = root.join(".ai/work-items/active");
        fs::create_dir_all(&active).expect("active Work Item directory");
        let contract_path = active.join(format!("{WORK_ITEM_ID}.contract.json"));
        let summary_path = active.join(format!("{WORK_ITEM_ID}.summary.json"));
        fs::write(
            &contract_path,
            serde_json::to_vec_pretty(&contract).unwrap(),
        )
        .expect("write fixture Contract");
        fs::write(
            &summary_path,
            serde_json::to_vec_pretty(&json!({
                "workItemId": WORK_ITEM_ID,
                "state": "implementation_active",
                "checkpointCount": 0,
                "createdAt": "2026-10-07T00:00:00Z"
            }))
            .unwrap(),
        )
        .expect("write fixture Summary");
        let runtime = RuntimeContext {
            runtime_version: "isolated-same-green-test".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"isolated same-green test Runtime"),
        };
        let request = plan_work_item_material_review(&root, WORK_ITEM_ID)
            .expect("plan material review through production API");
        let reviewed = request
            .entries
            .iter()
            .find(|entry| entry.path == "src/reviewed.rs")
            .expect("reviewed source entry");
        assert!(reviewed.reviewable, "expected a real reviewable unknown");
        let preflight = preflight_work_item_with_runtime_report(&root, &contract_path, &runtime)
            .expect("preflight fixture through production API");
        assert!(matches!(preflight.decision.state, DecisionState::Yellow));
        assert!(
            preflight
                .decision
                .unknowns
                .iter()
                .any(|unknown| unknown == "scenario_coverage_required_for_high_risk"),
            "the isolated high-risk fixture intentionally does not claim full Work Item readiness"
        );
        let input = serde_json::from_value(json!({
            "schemaVersion": 1,
            "decision": "accept_permitted_unknowns",
            "requestDigest": request.request_digest,
            "reviewerActor": "agent:fixture",
            "authoritySource": "isolated-same-green-test",
            "assurance": "self_declared",
            "evidenceRefs": [{
                "path": "src/reviewed.rs",
                "digest": reviewed.after_blob_digest
            }],
            "rationale": "Review exact committed syntax in this isolated fixture.",
            "residualRisk": "Machine syntax inspection remains incomplete."
        }))
        .expect("typed review decision");
        record_work_item_material_review(&root, WORK_ITEM_ID, &input, &runtime)
            .expect("record real material receipt through production API");
        let summary: serde_json::Value = serde_json::from_slice(&fs::read(&summary_path).unwrap())
            .expect("read Summary after current receipt");
        assert!(summary["materialReviewReceipt"].is_object());
        (directory, contract, contract_path, summary_path, root)
    }

    fn green_cache_fields(summary_path: &Path) -> serde_json::Value {
        let summary: serde_json::Value =
            serde_json::from_slice(&fs::read(summary_path).unwrap()).unwrap();
        json!({
            "preflightState": summary["preflightState"],
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "preflightAt": summary["preflightAt"]
        })
    }

    fn set_synthetic_cached_green(summary_path: &Path) -> serde_json::Value {
        let mut summary: serde_json::Value =
            serde_json::from_slice(&fs::read(summary_path).unwrap()).unwrap();
        summary["preflightState"] = "green".into();
        summary["preflightDecisionDigest"] =
            Digest::sha256_bytes(b"synthetic cached green preflight fixture")
                .to_string()
                .into();
        summary["preflightAt"] = "2026-11-12T00:00:00Z".into();
        fs::write(summary_path, serde_json::to_vec_pretty(&summary).unwrap())
            .expect("write synthetic cached-green Summary input");
        let fields = green_cache_fields(summary_path);
        assert_eq!(fields["preflightState"], "green");
        fields
    }

    fn assert_same_green_summary(summary_path: &Path, expected: &serde_json::Value) {
        let fields = green_cache_fields(summary_path);
        assert_eq!(
            &fields, expected,
            "cached-green Summary fields must be unchanged"
        );
        assert_eq!(fields["preflightState"], "green");
    }

    #[test]
    fn same_green_summary_does_not_bypass_current_material_review_gate() {
        let (_directory, contract, _contract_path, summary_path, root) = fixture();
        let green_fields = set_synthetic_cached_green(&summary_path);

        let accepted = material_review::require_material_review_gate(
            &root,
            &contract,
            &summary_path,
            "archive",
        )
        .expect("valid current receipt must pass the material gate");
        assert!(accepted.review_receipt_digest.is_some());
        assert!(accepted.effective_unknowns.is_empty());
        assert_same_green_summary(&summary_path, &green_fields);

        let summary_bytes = fs::read(&summary_path).expect("read Summary");
        let mut summary: serde_json::Value = serde_json::from_slice(&summary_bytes).unwrap();
        summary
            .as_object_mut()
            .unwrap()
            .remove("materialReviewReceipt");
        fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap())
            .expect("remove receipt pointer");
        let missing = material_review::require_material_review_gate(
            &root,
            &contract,
            &summary_path,
            "archive",
        )
        .expect_err("missing receipt must not pass on unchanged green preflight");
        assert!(
            missing
                .to_string()
                .contains("repository_material_inspection_unavailable")
        );
        assert_same_green_summary(&summary_path, &green_fields);
        fs::write(&summary_path, summary_bytes).expect("restore Summary");

        let summary: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        let receipt_relative = summary["materialReviewReceipt"]["path"]
            .as_str()
            .expect("receipt path");
        let receipt_path = root.join(receipt_relative);
        let receipt_bytes = fs::read(&receipt_path).expect("real receipt sidecar");
        let mut receipt: serde_json::Value = serde_json::from_slice(&receipt_bytes).unwrap();
        receipt["rationale"] = "tampered receipt".into();
        fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap())
            .expect("tamper receipt sidecar");
        let tampered = material_review::require_material_review_gate(
            &root,
            &contract,
            &summary_path,
            "archive",
        )
        .expect_err("tampered receipt must not pass on unchanged green preflight");
        assert!(
            tampered
                .to_string()
                .contains("material_review_receipt_invalid")
        );
        assert_same_green_summary(&summary_path, &green_fields);
        fs::write(&receipt_path, receipt_bytes).expect("restore receipt sidecar");

        fs::write(
            root.join("src/reviewed.rs"),
            "fn material() -> String { let mut label = String::from(\"tokens\"); label.push_str(\"ization\"); label }\n",
        )
        .expect("change reviewed source");
        git(&root, &["add", "src/reviewed.rs"]);
        commit(&root, "change reviewed source after receipt");
        let changed_source = material_review::require_material_review_gate(
            &root,
            &contract,
            &summary_path,
            "archive",
        )
        .expect_err("receipt for old source must not pass on unchanged green preflight");
        assert!(
            changed_source
                .to_string()
                .contains("material_review_receipt_stale")
        );
        assert_same_green_summary(&summary_path, &green_fields);
    }
}

#[cfg(test)]
mod verification_input_inventory_tests {
    use super::*;

    fn snapshot() -> RepositorySnapshot {
        RepositorySnapshot {
            root: PathBuf::from("/isolated-inventory-fixture"),
            git_root: PathBuf::from("/isolated-inventory-fixture"),
            head: Some("a".repeat(40)),
            changed_paths: vec![".ai/project.json".into()],
            change_evidence: vec![],
            git_calls: 2,
            tree_digest: Digest::sha256_bytes(b"tree").to_string(),
            diff_digest: Digest::sha256_bytes(b"diff").to_string(),
            dependency_fingerprint: Digest::sha256_bytes(b"dependencies").to_string(),
            files_read: 3,
            files_hashed: 4,
            bytes_read: 5,
            bytes_hashed: 6,
            source_tree_digest: Some(Digest::sha256_bytes(b"source").to_string()),
        }
    }

    #[test]
    fn recording_inventory_excludes_own_later_writes_without_changing_final_identity() {
        let input = snapshot();
        let mut final_snapshot = input.clone();
        final_snapshot
            .changed_paths
            .push(".ai/evidence/fixture.verification-attempt.json".into());
        final_snapshot.git_calls = 9;
        final_snapshot.files_read = 10;
        let mut expected = final_snapshot.clone();
        expected.changed_paths = input.changed_paths.clone();
        assert_eq!(
            verification_recording_snapshot(&input, &final_snapshot),
            expected
        );
        assert_eq!(
            final_snapshot.changed_paths.len(),
            2,
            "actual final snapshot is untouched"
        );
        assert_eq!(
            snapshot_digest(&input).unwrap(),
            snapshot_digest(&final_snapshot).unwrap()
        );
    }

    #[test]
    fn recording_inventory_never_masks_source_drift_or_unknown_identity() {
        let input = snapshot();
        let mut final_snapshot = input.clone();
        final_snapshot
            .changed_paths
            .push(".ai/evidence/fixture.verification-attempt.json".into());
        final_snapshot.source_tree_digest =
            Some(Digest::sha256_bytes(b"changed source").to_string());
        assert_ne!(
            snapshot_digest(&input).unwrap(),
            snapshot_digest(&final_snapshot).unwrap()
        );
        assert_eq!(
            verification_recording_snapshot(&input, &final_snapshot),
            final_snapshot
        );
        let mut unknown = input;
        unknown.source_tree_digest = Some("invalid".into());
        assert!(snapshot_digest(&unknown).is_err());
        assert_eq!(
            verification_recording_snapshot(&unknown, &final_snapshot),
            final_snapshot
        );
        let mut dirty_input = snapshot();
        dirty_input.changed_paths.push("src/before.rs".into());
        let mut dirty_final = dirty_input.clone();
        dirty_final.changed_paths.push("src/after.rs".into());
        assert_eq!(
            verification_recording_snapshot(&dirty_input, &dirty_final),
            dirty_final
        );
        let clean = snapshot();
        let mut unknown_final = clean.clone();
        unknown_final.source_tree_digest = None;
        unknown_final
            .changed_paths
            .push(".ai/evidence/new.json".into());
        assert_eq!(
            verification_recording_snapshot(&clean, &unknown_final),
            unknown_final
        );
    }
}

#[cfg(test)]
mod clean_attachment_capability_tests {
    #[test]
    fn production_attachment_advertises_coordination_and_parallel() {
        let directory = tempfile::tempdir().expect("temporary repository");
        let root = directory.path().canonicalize().expect("canonical root");
        for arguments in [
            vec!["init", "-q"],
            vec![
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "base",
            ],
        ] {
            assert!(
                std::process::Command::new("git")
                    .args(arguments)
                    .current_dir(&root)
                    .status()
                    .expect("git fixture")
                    .success()
            );
        }
        super::attach(&root).expect("production attachment");
        let manifest: cockpit_protocol::AgentInterfaceManifest = serde_json::from_slice(
            &std::fs::read(root.join(".ai/agent-interface.json")).expect("generated manifest"),
        )
        .expect("strict manifest");
        for capability in ["work-item-coordination", "work-item-parallel"] {
            assert!(
                manifest
                    .capabilities
                    .iter()
                    .any(|value| value == capability),
                "missing {capability}"
            );
        }
    }
}

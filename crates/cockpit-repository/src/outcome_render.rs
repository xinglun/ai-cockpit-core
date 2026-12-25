mod presentation;
pub(super) use presentation::localized_report_usage_items;
use presentation::*;
mod file_size;
mod probe_summary;
mod source_coverage;

use cockpit_core::{DecisionState, Digest};
use cockpit_protocol::{
    FinalizationActionId, FinalizationActionProjection, FinalizationAuthorization,
    FinalizationError, FinalizationErrorCode, FinalizationObservationState, FinalizationSafety,
    HumanDecision, MaterialInspectionReviewAssurance, MaterialInspectionReviewDecision,
    MaterialInspectionReviewDecisionReceipt, OutcomeClaim, OutcomeDelivery, OutcomeDeliverySegment,
    OutcomeFinalizationCleanupProjection, OutcomeFinalizationProjection,
    OutcomeFinalizationResource, OutcomeFinalizationResourceDisposition, OutcomeReleaseProjection,
    OutcomeState, OutcomeV2, ResourceFinalizationBranchState, ResourceFinalizationPullRequestState,
    ResourceFinalizationReceipt, ResourceFinalizationWorktreeState, RuntimeContext,
    TaskOutcomeReport, UsageAssurance, UsageCoverage, UsageSourceKind, UsageTokenCounts,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::observation_ledger::{CandidateMatcher, ObservationLedger};
use super::retirement_archive::{RetirementDisposition, validated_retirement_manifest_digest};
use crate::{
    ObservationPhase, ObserverError, RepositoryExecutionContext,
    close_decision_is_valid_for_status, effective_resource_context,
    ordinary_cleanup_binding_from_decision, ordinary_cleanup_receipt_head, read_json,
    repository_id,
};

const MAX_OUTCOME_ASSEMBLY_ATTEMPTS: usize = 2;
pub const OUTCOME_DELIVERY_MAX_SEGMENT_CHARS: usize = 12_000;
pub const OUTCOME_DELIVERY_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutcomeAssemblyMetadata {
    pub snapshot_digest: Digest,
    pub facts_digest: Digest,
    pub attempts: usize,
}

pub type FinalizationProjection = OutcomeFinalizationProjection;

#[derive(Clone, Debug)]
pub struct OutcomeRenderInput {
    pub outcome: OutcomeV2,
    pub delivery_continuity: Option<DeliveryContinuityProjection>,
    pub legacy_outcome: Option<Value>,
    pub human_decision: HumanDecisionProjection,
    pub archived_unclosed: bool,
    pub lifecycle_status: String,
    pub finalization: FinalizationProjection,
    pub reason_keys: Vec<String>,
    pub assembly: Option<OutcomeAssemblyMetadata>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryContinuityProjection {
    pub schema_version: u32,
    pub state: String,
    pub predecessor_work_item_id: Option<String>,
    pub predecessor_archive_state: String,
    pub predecessor_archive_manifest_digest: Option<Digest>,
    pub external_validation_state: String,
    pub external_binding_state: String,
    pub successor_lifecycle_state: String,
    pub runtime_admitted_next_action: Option<String>,
    pub material_review_reference: Option<MaterialReviewReferenceProjection>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialReviewReferenceProjection {
    pub schema_version: u32,
    pub state: String,
    pub predecessor_work_item_id: String,
    pub predecessor_contract_digest: Digest,
    pub predecessor_request_digest: Option<Digest>,
    pub reference_only: bool,
    pub satisfies_current_review: bool,
    pub same_content_blobs: Vec<MaterialReviewBlobReference>,
    pub context_differences: Vec<String>,
    pub prior_hunk_identity: String,
    pub prior_scanner_identity: String,
    pub prior_policy_identity: String,
    pub current_unknown_codes: Vec<String>,
    pub current_finding_codes: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialReviewBlobReference {
    pub path: String,
    pub digest: Digest,
}

pub fn outcome_render_input(
    root: &Path,
    work_item_id: &str,
) -> Result<OutcomeRenderInput, ObserverError> {
    assemble_outcome_render_input(root, work_item_id, None)
}

pub fn outcome_render_input_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OutcomeRenderInput, ObserverError> {
    assemble_outcome_render_input(root, work_item_id, Some(runtime))
}

#[derive(Debug)]
pub struct WorkItemOutcomeSnapshot {
    pub input: OutcomeRenderInput,
    pub collaboration: crate::CollaborationOutcomeProjection,
    pub human_handoff: String,
}

pub fn read_work_item_outcome(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    language: &str,
    view: OutcomeRenderView,
    display_timezone: Option<&str>,
) -> Result<WorkItemOutcomeSnapshot, ObserverError> {
    super::lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        work_item_outcome_in_view(
            root,
            work_item_id,
            runtime,
            language,
            view,
            display_timezone,
        )
    })
}

pub fn observe_work_item_outcome(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    language: &str,
    view: OutcomeRenderView,
    display_timezone: Option<&str>,
) -> Result<WorkItemOutcomeSnapshot, ObserverError> {
    super::lifecycle_lock_guard::observe_committed_outcome(root, work_item_id, |root| {
        work_item_outcome_in_view(
            root,
            work_item_id,
            runtime,
            language,
            view,
            display_timezone,
        )
    })
}

fn work_item_outcome_in_view(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    language: &str,
    view: OutcomeRenderView,
    display_timezone: Option<&str>,
) -> Result<WorkItemOutcomeSnapshot, ObserverError> {
    let input = assemble_outcome_render_input_with_hook(root, work_item_id, Some(runtime), None)?;
    let collaboration = crate::collaboration_outcome_projection(root, work_item_id, runtime);
    let human_handoff = match display_timezone {
        Some(zone) => {
            render_human_outcome_with_timezone(root, &input, runtime, language, view, zone)?
        }
        None => render_with_finish_usage_reference(
            &input,
            language,
            view,
            finish_usage_reference_for_human_view(root, work_item_id),
        ),
    };
    Ok(WorkItemOutcomeSnapshot {
        input,
        collaboration,
        human_handoff,
    })
}

pub fn outcome_render_input_from_outcome(root: &Path, outcome: OutcomeV2) -> OutcomeRenderInput {
    let canonical_root = fs::canonicalize(root);
    build_outcome_render_input(canonical_root.as_deref().unwrap_or(root), outcome)
}

fn finish_usage_reference_for_human_view(root: &Path, work_item_id: &str) -> bool {
    outcome_contract_path(root, work_item_id)
        .and_then(|path| super::read_contract(&path))
        .is_ok_and(|contract| super::finish_bound_usage_requested(&contract))
}

fn build_outcome_render_input(root: &Path, outcome: OutcomeV2) -> OutcomeRenderInput {
    let historical = outcome.historical_status.is_some();
    let superseded = outcome.historical_status.as_deref() == Some("superseded");
    let archived_contract = root
        .join(".ai/work-items/archive")
        .join(format!("{}.contract.json", outcome.work_item_id));
    let archived_unclosed = !historical
        && archived_contract.is_file()
        && (outcome_has_invalid_frozen_usage(&outcome)
            || !close_decision_is_valid_for_status(
                root,
                &outcome.work_item_id,
                &outcome.repository_id,
            ));
    let human_decision = load_human_decision(root, &outcome.work_item_id);
    let lifecycle_status = lifecycle_status(root, &outcome, historical, superseded);
    let delivery_continuity = delivery_continuity_projection(root, &outcome, None);
    OutcomeRenderInput {
        legacy_outcome: committed_legacy_outcome(root, &outcome),
        finalization: finalization_projection_from_outcome(root, &outcome),
        reason_keys: governance_reason_keys_from_outcome(&outcome),
        outcome,
        delivery_continuity,
        human_decision,
        archived_unclosed,
        lifecycle_status,
        assembly: None,
    }
}

fn committed_legacy_outcome(root: &Path, outcome: &OutcomeV2) -> Option<Value> {
    if outcome
        .unknowns
        .iter()
        .any(|reason| reason == super::ORDINARY_FINISH_PENDING_VIEW)
    {
        return None;
    }
    load_legacy_outcome_projection(root, &outcome.work_item_id)
}

fn load_legacy_outcome_projection(root: &Path, work_item_id: &str) -> Option<Value> {
    for directory in ["active", "archive"] {
        let path = root
            .join(".ai/work-items")
            .join(directory)
            .join(format!("{work_item_id}.outcome.json"));
        let Ok(value) = read_json(&path) else {
            continue;
        };
        if value.get("workItemId").and_then(Value::as_str) == Some(work_item_id) {
            return Some(value);
        }
    }
    None
}

fn assemble_outcome_render_input(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
) -> Result<OutcomeRenderInput, ObserverError> {
    super::lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        assemble_outcome_render_input_with_hook(root, work_item_id, runtime, None)
    })
}

fn assemble_outcome_render_input_with_hook(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    mut after_assembly: Option<&mut dyn FnMut(usize)>,
) -> Result<OutcomeRenderInput, ObserverError> {
    let mut last_change = None;
    for attempt in 1..=MAX_OUTCOME_ASSEMBLY_ATTEMPTS {
        let context = RepositoryExecutionContext::capture(root)?;
        let contract_path = outcome_contract_path(context.root(), work_item_id)?;
        let observation = context.observe_phase_with_contract_uncached(
            ObservationPhase::BeforeGovernance,
            runtime,
            &contract_path,
        )?;
        let mut ledger = assembly_observation_ledger(context.root(), work_item_id)?;
        let before_external = resource_observation_facts(context.root());
        let before_observation = ledger.digest(&before_external);
        let before_facts = ledger.facts_digest();
        let snapshot_digest = super::snapshot_digest(context.snapshot())?;
        let outcome = super::outcome_v2_internal_with_snapshot(
            context.root(),
            work_item_id,
            runtime,
            Some((context.snapshot(), &snapshot_digest)),
        )?;
        let outcome =
            super::outcome_with_finish_publication_notice(context.root(), outcome, runtime);
        let historical = outcome.historical_status.is_some();
        let superseded = outcome.historical_status.as_deref() == Some("superseded");
        let archived_contract = context
            .root()
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.contract.json"));
        let archived_unclosed = !historical
            && archived_contract.is_file()
            && (outcome_has_invalid_frozen_usage(&outcome)
                || !close_decision_is_valid_for_status(
                    context.root(),
                    work_item_id,
                    &outcome.repository_id,
                ));
        let human_decision = load_human_decision(context.root(), work_item_id);
        let lifecycle_status = lifecycle_status(context.root(), &outcome, historical, superseded);
        let delivery_continuity = delivery_continuity_projection(context.root(), &outcome, runtime);
        let finalization =
            finalization_projection(&ledger, context.root(), work_item_id, &outcome, runtime);
        let reason_keys = governance_reason_keys(context.root(), work_item_id, &outcome, runtime);
        let mut outcome = outcome;
        outcome.governance_reasons = reason_keys.clone();
        outcome.finalization = Some(finalization.clone());
        if !historical && !archived_contract.is_file() {
            outcome.source_coverage = super::core_source_coverage::for_outcome(
                context.root(),
                work_item_id,
                context.snapshot(),
            );
        }
        let mut input = OutcomeRenderInput {
            legacy_outcome: committed_legacy_outcome(context.root(), &outcome),
            finalization,
            reason_keys,
            outcome,
            delivery_continuity,
            human_decision,
            archived_unclosed,
            lifecycle_status,
            assembly: None,
        };
        if let Some(hook) = after_assembly.as_mut() {
            hook(attempt);
        }
        let after_external = resource_observation_facts(context.root());
        let after_observation = ledger.recheck_digest(&after_external);
        let after_observation = match after_observation {
            Ok(digest) => digest,
            Err(error) => {
                last_change = Some((
                    before_observation,
                    Digest::sha256_bytes(error.to_string().as_bytes()),
                ));
                continue;
            }
        };
        let after_facts = ledger.facts_digest();
        if before_observation != after_observation || before_facts != after_facts {
            last_change = Some((before_observation, after_observation));
            continue;
        }
        observation.validate_current()?;
        input.assembly = Some(OutcomeAssemblyMetadata {
            snapshot_digest,
            facts_digest: after_facts,
            attempts: attempt,
        });
        return Ok(input);
    }
    let (before, after) = last_change.expect("bounded Outcome assembly records a change");
    Err(ObserverError::State {
        path: PathBuf::from(".ai/work-items"),
        message: format!(
            "Outcome assembly observation changed during bounded assembly; facts before={before}, after={after}; result is unknown"
        ),
    })
}

fn assembly_observation_ledger(
    root: &Path,
    work_item_id: &str,
) -> Result<ObservationLedger, ObserverError> {
    let mut ledger = ObservationLedger::new(root);
    let fixed = [
        ".ai/cockpit.toml",
        ".ai/project.json",
        ".ai/policy.json",
        ".ai/project/capabilities.json",
        ".ai/project/success_criteria.json",
        ".ai/project/profile-policy.json",
    ];
    for relative in fixed {
        ledger.register_file(relative, &root.join(relative))?;
    }
    for phase in ["active", "archive"] {
        for suffix in [
            "contract.json",
            "summary.json",
            "outcome.json",
            "task-report.json",
            "task-report.md",
            "approach.json",
            "intelligence.json",
            "archive.json",
        ] {
            let relative = format!(".ai/work-items/{phase}/{work_item_id}.{suffix}");
            ledger.register_file(
                relative,
                &root.join(format!(".ai/work-items/{phase}/{work_item_id}.{suffix}")),
            )?;
        }
        let relative = format!(".ai/work-items/{phase}/{work_item_id}.events.jsonl");
        ledger.register_file(
            relative,
            &super::task_outcome_event_path(root, work_item_id, phase == "archive"),
        )?;
        ledger.register_candidate_set(
            format!("{phase} Work Item candidates"),
            &root.join(format!(".ai/work-items/{phase}")),
            CandidateMatcher::PrefixSuffix {
                prefix: Some(format!("{work_item_id}.")),
                suffix: Some(".json".into()),
            },
        )?;
    }
    register_delivery_continuity_observations(&mut ledger, root, work_item_id)?;
    ledger.register_file(
        format!(".ai/evidence/{work_item_id}.verification.json"),
        &root.join(format!(".ai/evidence/{work_item_id}.verification.json")),
    )?;

    let decisions = root.join(".ai/decisions");
    for (label, prefix) in [
        (
            "finalization decision candidates",
            format!("{work_item_id}.finalize"),
        ),
        (
            "recovery decision candidates",
            format!("{work_item_id}.recovery"),
        ),
        (
            "finalization recovery decision candidates",
            format!("{work_item_id}.finalize-recovery"),
        ),
        (
            "ordinary cleanup receipt candidates",
            format!("{work_item_id}.cleanup."),
        ),
        (
            "preflight review decision candidates",
            format!("{work_item_id}.preflight-review"),
        ),
        ("close decision candidates", format!("{work_item_id}.close")),
    ] {
        ledger.register_candidate_set(
            label,
            &decisions,
            CandidateMatcher::PrefixSuffix {
                prefix: Some(prefix),
                suffix: Some(".json".into()),
            },
        )?;
    }

    for phase in ["active", "archive"] {
        let manifest = root.join(format!(
            ".ai/work-items/{phase}/{work_item_id}.archive.json"
        ));
        register_manifest_references(&mut ledger, root, &manifest)?;
    }
    register_decision_references(&mut ledger, root, work_item_id)?;
    Ok(ledger)
}

fn register_delivery_continuity_observations(
    ledger: &mut ObservationLedger,
    root: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    let contract_path = match outcome_contract_path(root, work_item_id) {
        Ok(path) => path,
        Err(_) => return Ok(()),
    };
    let Some(contract_bytes) = ledger.cached_file_bytes(&contract_path)? else {
        return Ok(());
    };
    let contract_value = match serde_json::from_slice::<Value>(contract_bytes) {
        Ok(value) => value,
        Err(_) => return Ok(()),
    };
    register_json_path_references(ledger, root, &contract_value, &contract_path)?;
    let Ok(lineage) = super::recovery_predecessor_lineage_for_candidate(root, work_item_id) else {
        return Ok(());
    };
    for predecessor_id in lineage {
        if predecessor_id == work_item_id {
            continue;
        }
        for phase in ["active", "archive"] {
            for suffix in [
                "contract.json",
                "summary.json",
                "outcome.json",
                "task-report.json",
                "task-report.md",
                "archive.json",
            ] {
                let path = root.join(format!(".ai/work-items/{phase}/{predecessor_id}.{suffix}"));
                let relative = format!(".ai/work-items/{phase}/{predecessor_id}.{suffix}");
                ledger.register_file(relative, &path)?;
                if (suffix == "contract.json" || suffix == "summary.json")
                    && let Some(bytes) = ledger.cached_file_bytes(&path)?
                    && let Ok(value) = serde_json::from_slice::<Value>(bytes)
                {
                    register_json_path_references(ledger, root, &value, &path)?;
                }
                if suffix == "archive.json" {
                    register_manifest_references(ledger, root, &path)?;
                }
            }
            let events = root.join(format!(
                ".ai/work-items/{phase}/{predecessor_id}.events.jsonl"
            ));
            ledger.register_file(
                format!(".ai/work-items/{phase}/{predecessor_id}.events.jsonl"),
                &events,
            )?;
        }
    }
    Ok(())
}

fn register_manifest_references(
    ledger: &mut ObservationLedger,
    root: &Path,
    manifest: &Path,
) -> Result<(), ObserverError> {
    ledger.register_file("archive manifest", manifest)?;
    let Some(bytes) = ledger.cached_file_bytes(manifest)? else {
        return Ok(());
    };
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return Ok(());
    };
    register_json_path_references(ledger, root, &value, manifest)
}

fn register_decision_references(
    ledger: &mut ObservationLedger,
    root: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    let decisions = root.join(".ai/decisions");
    let entries = ledger.cached_directory_entries(&decisions)?;
    let prefixes = [
        format!("{work_item_id}.finalize"),
        format!("{work_item_id}.recovery"),
        format!("{work_item_id}.finalize-recovery"),
        format!("{work_item_id}.cleanup."),
        format!("{work_item_id}.preflight-review"),
        format!("{work_item_id}.close"),
    ];
    for (name, path) in entries {
        if !name.ends_with(".json") || !prefixes.iter().any(|prefix| name.starts_with(prefix)) {
            continue;
        }
        let Some(bytes) = ledger.cached_file_bytes(&path)? else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
            continue;
        };
        register_json_path_references(ledger, root, &value, &path)?;
    }
    Ok(())
}

fn register_json_path_references(
    ledger: &mut ObservationLedger,
    root: &Path,
    value: &Value,
    source: &Path,
) -> Result<(), ObserverError> {
    match value {
        Value::Array(values) => {
            for value in values {
                register_json_path_references(ledger, root, value, source)?;
            }
        }
        Value::Object(values) => {
            for value in values.values() {
                register_json_path_references(ledger, root, value, source)?;
            }
        }
        Value::String(raw) if raw.starts_with(".ai/") && !super::scope_pattern_has_glob(raw) => {
            let relative = Path::new(raw);
            if relative.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::RootDir | std::path::Component::ParentDir
                )
            }) {
                return Err(ObserverError::State {
                    path: source.to_path_buf(),
                    message: format!("referenced path escapes repository root: {raw}"),
                });
            }
            ledger.register_file(
                format!("referenced by {}", source.display()),
                &root.join(relative),
            )?;
        }
        _ => {}
    }
    Ok(())
}

fn outcome_contract_path(root: &Path, work_item_id: &str) -> Result<PathBuf, ObserverError> {
    let candidates = [
        root.join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json")),
        root.join(".ai/work-items/archive")
            .join(format!("{work_item_id}.contract.json")),
    ];
    for path in candidates {
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path,
                    message: "observation Contract must be a regular non-symlink file".into(),
                });
            }
            Ok(metadata) if metadata.is_file() => return Ok(path),
            Ok(_) => {
                return Err(ObserverError::State {
                    path,
                    message: "observation Contract must be a regular non-symlink file".into(),
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ObserverError::Read { path, source }),
        }
    }
    Err(ObserverError::State {
        path: root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json")),
        message: "work item Contract not found for Outcome observation".into(),
    })
}

fn resource_observation_facts(root: &Path) -> Vec<u8> {
    resource_observation_facts_with(|args| super::git_text(root, args))
}

fn resource_observation_facts_with<F>(mut git_text: F) -> Vec<u8>
where
    F: FnMut(&[&str]) -> Option<String>,
{
    let branch = git_text(&["branch", "--format=%(refname:short)"])
        .unwrap_or_else(|| "<unavailable>".into());
    let worktrees =
        git_text(&["worktree", "list", "--porcelain"]).unwrap_or_else(|| "<unavailable>".into());
    format!("branch\0{branch}\0worktrees\0{worktrees}").into_bytes()
}

fn finalization_projection(
    ledger: &ObservationLedger,
    root: &Path,
    work_item_id: &str,
    _outcome: &OutcomeV2,
    runtime: Option<&RuntimeContext>,
) -> FinalizationProjection {
    let contract_path = match outcome_contract_path(root, work_item_id) {
        Ok(path) => path,
        Err(_) => {
            return finalization_projection_unknown(FinalizationProjectionError::Known(
                FinalizationErrorCode::ContractMissing,
            ));
        }
    };
    let Some(contract_bytes) = ledger.cached_file_bytes(&contract_path).ok().flatten() else {
        return finalization_projection_unknown(FinalizationProjectionError::Known(
            FinalizationErrorCode::ContractInvalid,
        ));
    };
    let Ok(contract) = serde_json::from_slice::<cockpit_protocol::Contract>(contract_bytes) else {
        return finalization_projection_unknown(FinalizationProjectionError::Known(
            FinalizationErrorCode::ContractInvalid,
        ));
    };
    let effective_context = match effective_resource_context(root, work_item_id, &contract) {
        Ok(context) => context,
        Err(error) => {
            return finalization_projection_unknown(FinalizationProjectionError::LegacyRaw(
                &error.to_string(),
            ));
        }
    };
    if effective_context.is_none() {
        let mut projection = finalization_projection_from_parts(FinalizationProjectionParts {
            root,
            work_item_id,
            state: "not_required",
            error_code: None,
            disposition: None,
            action: "human_decision_or_lifecycle",
            reliable: true,
            diagnostic: None,
        });
        return match ordinary_cleanup_projection(root, work_item_id, &contract.repository_id) {
            Ok(cleanup) => {
                projection.cleanup = cleanup;
                projection
            }
            Err(error) => finalization_projection_from_parts(FinalizationProjectionParts {
                root,
                work_item_id,
                state: "record_corrupt",
                error_code: Some(FinalizationProjectionError::Known(
                    FinalizationErrorCode::RecordCorrupt,
                )),
                disposition: None,
                action: "inspect_recovery_conditions_before_action",
                reliable: false,
                diagnostic: Some(error.to_string()),
            }),
        };
    }
    let receipt_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.finalize.json"));
    match fs::symlink_metadata(&receipt_path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return finalization_projection_from_parts(FinalizationProjectionParts {
                root,
                work_item_id,
                state: "receipt_missing",
                error_code: Some(FinalizationProjectionError::Known(
                    FinalizationErrorCode::ReceiptMissing,
                )),
                disposition: None,
                action: "record_finalization_receipt",
                reliable: false,
                diagnostic: Some("resource finalization receipt is not present".into()),
            });
        }
        Err(_) => {
            return finalization_projection_unknown(FinalizationProjectionError::Known(
                FinalizationErrorCode::ReceiptUnreadable,
            ));
        }
    }
    let (verified, retained) =
        super::resource_lifecycle::inspect_resource_finalization(root, work_item_id, runtime);
    match verified {
        Ok(value) => {
            let disposition = value["disposition"].as_str().map(str::to_owned);
            let state = value["state"].as_str().unwrap_or("verified");
            let retained_close_reference =
                crate::work_item_close::verified_retained_cleanup_close_reference(
                    root,
                    work_item_id,
                    &value,
                );
            let action = match disposition.as_deref() {
                Some("retained") if retained_close_reference.is_some() => {
                    "request_human_close_with_retained_resources"
                }
                Some("retained") => "retain_resources_and_follow_close_rules",
                Some("deleted" | "abandoned") => "record_close_decision_if_required",
                _ => "inspect_finalization_result",
            };
            let mut projection = finalization_projection_from_parts(FinalizationProjectionParts {
                root,
                work_item_id,
                state,
                error_code: None,
                disposition: disposition.as_deref(),
                action,
                reliable: true,
                diagnostic: None,
            });
            projection.cleanup = finalization_cleanup_projection(&value);
            if let (Some(next), Some(reference)) =
                (&mut projection.next_action, retained_close_reference)
            {
                next.evidence_refs.push(reference);
            }
            projection
        }
        Err(error) => {
            let (code, diagnostic) = match error {
                ObserverError::FinalizationObservation {
                    code, diagnostic, ..
                } => (code, Some(diagnostic)),
                other => (
                    FinalizationErrorCode::ObservationUnavailable,
                    Some(other.to_string()),
                ),
            };
            if code == FinalizationErrorCode::CleanupPending
                && let Some(retained) = retained
            {
                let mut projection =
                    finalization_projection_from_parts(FinalizationProjectionParts {
                        root,
                        work_item_id,
                        state: "cleanup_pending",
                        error_code: Some(FinalizationProjectionError::Known(
                            FinalizationErrorCode::CleanupPending,
                        )),
                        disposition: Some("retained"),
                        action: "obtain_bound_provider_cleanup_observation",
                        reliable: false,
                        diagnostic,
                    });
                projection.cleanup = finalization_cleanup_projection(&serde_json::json!({
                    "receipt": retained.receipt, "headPath": retained.head_path,
                    "headDigest": retained.head_digest,
                }));
                if let (Some(action), Some(cleanup)) =
                    (&mut projection.next_action, &projection.cleanup)
                {
                    action.evidence_refs.clone_from(&cleanup.evidence_refs);
                }
                return projection;
            }
            let (state, action) = finalization_state_and_action_for_error(code);
            finalization_projection_from_parts(FinalizationProjectionParts {
                root,
                work_item_id,
                state,
                error_code: Some(FinalizationProjectionError::Known(code)),
                disposition: None,
                action,
                reliable: false,
                diagnostic,
            })
        }
    }
}

fn ordinary_cleanup_projection(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Result<Option<OutcomeFinalizationCleanupProjection>, ObserverError> {
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    if !close_decision_is_valid_for_status(root, work_item_id, repository_id) {
        return Ok(None);
    }
    let decision = read_json(&close_path)?;
    let Some(binding) =
        ordinary_cleanup_binding_from_decision(root, work_item_id, repository_id, &decision)?
    else {
        return Ok(None);
    };
    let binding_value = serde_json::to_value(&binding).map_err(|error| ObserverError::State {
        path: close_path.clone(),
        message: error.to_string(),
    })?;
    let binding_digest =
        cockpit_protocol::digest_json(&binding_value).map_err(|error| ObserverError::State {
            path: close_path.clone(),
            message: error.to_string(),
        })?;
    let Some(head) = ordinary_cleanup_receipt_head(root, work_item_id, &binding, &binding_digest)?
    else {
        return Ok(None);
    };

    let disposition = |state: &str| match state {
        "removed" => OutcomeFinalizationResourceDisposition::Deleted,
        "present" => OutcomeFinalizationResourceDisposition::Retained,
        _ => OutcomeFinalizationResourceDisposition::Unknown,
    };
    let resources = vec![
        OutcomeFinalizationResource {
            kind: "branch".into(),
            identity: head.receipt.branch_ref.clone(),
            state: head.receipt.observation.branch.clone(),
            disposition: disposition(&head.receipt.observation.branch),
        },
        OutcomeFinalizationResource {
            kind: "worktree".into(),
            identity: head.receipt.worktree_id.to_string(),
            state: head.receipt.observation.worktree.clone(),
            disposition: disposition(&head.receipt.observation.worktree),
        },
    ];
    let count = |value| {
        resources
            .iter()
            .filter(|resource| resource.disposition == value)
            .count() as u32
    };
    let reason = if head.receipt.result.state == "verified" {
        "ordinary cleanup receipt verified the bound branch and worktree removal".into()
    } else if head.receipt.result.failure_codes.is_empty() {
        "ordinary cleanup receipt recorded a failed cleanup observation".into()
    } else {
        format!(
            "ordinary cleanup receipt recorded failed cleanup: {}",
            head.receipt.result.failure_codes.join(", ")
        )
    };
    let digest = head.digest.to_string();
    let digest_suffix = digest.strip_prefix("sha256:").unwrap_or(&digest);
    let receipt_path = format!(
        ".ai/decisions/{work_item_id}.cleanup.{:06}.{digest_suffix}.json",
        head.receipt.sequence
    );
    Ok(Some(OutcomeFinalizationCleanupProjection {
        deleted_count: count(OutcomeFinalizationResourceDisposition::Deleted),
        retained_count: count(OutcomeFinalizationResourceDisposition::Retained),
        unknown_count: count(OutcomeFinalizationResourceDisposition::Unknown),
        resources,
        reason,
        evidence_refs: vec![receipt_path, format!("receiptDigest:{digest}")],
    }))
}

fn finalization_cleanup_projection(value: &Value) -> Option<OutcomeFinalizationCleanupProjection> {
    let receipt =
        serde_json::from_value::<ResourceFinalizationReceipt>(value.get("receipt")?.clone())
            .ok()?;
    if receipt.reason.trim().is_empty() {
        return None;
    }
    let resource =
        |kind: &str, identity: String, state: String, disposition| OutcomeFinalizationResource {
            kind: kind.into(),
            identity,
            state,
            disposition,
        };
    let pull_request_state = serde_json::to_string(&receipt.after.pull_request)
        .ok()?
        .trim_matches('"')
        .to_owned();
    let branch_state = serde_json::to_string(&receipt.after.branch)
        .ok()?
        .trim_matches('"')
        .to_owned();
    let worktree_state = serde_json::to_string(&receipt.after.worktree)
        .ok()?
        .trim_matches('"')
        .to_owned();
    let pull_request_disposition = match receipt.after.pull_request {
        ResourceFinalizationPullRequestState::Merged
        | ResourceFinalizationPullRequestState::Unmerged => {
            OutcomeFinalizationResourceDisposition::Retained
        }
        ResourceFinalizationPullRequestState::Unknown => {
            OutcomeFinalizationResourceDisposition::Unknown
        }
    };
    let branch_disposition = match receipt.after.branch {
        ResourceFinalizationBranchState::Deleted => OutcomeFinalizationResourceDisposition::Deleted,
        ResourceFinalizationBranchState::Present | ResourceFinalizationBranchState::Protected => {
            OutcomeFinalizationResourceDisposition::Retained
        }
        ResourceFinalizationBranchState::Unknown => OutcomeFinalizationResourceDisposition::Unknown,
    };
    let worktree_disposition = match receipt.after.worktree {
        ResourceFinalizationWorktreeState::Removed => {
            OutcomeFinalizationResourceDisposition::Deleted
        }
        ResourceFinalizationWorktreeState::Clean | ResourceFinalizationWorktreeState::Dirty => {
            OutcomeFinalizationResourceDisposition::Retained
        }
        ResourceFinalizationWorktreeState::Unknown => {
            OutcomeFinalizationResourceDisposition::Unknown
        }
    };
    let resources = vec![
        resource(
            "pull_request",
            format!(
                "#{} {}",
                receipt.pull_request.number, receipt.pull_request.url
            ),
            pull_request_state,
            pull_request_disposition,
        ),
        resource(
            "branch",
            receipt.branch.name,
            branch_state,
            branch_disposition,
        ),
        resource(
            "worktree",
            receipt.worktree.path,
            worktree_state,
            worktree_disposition,
        ),
    ];
    let count = |disposition| {
        resources
            .iter()
            .filter(|resource| resource.disposition == disposition)
            .count() as u32
    };
    let mut evidence_refs = Vec::new();
    if let Some(path) = value.get("headPath").and_then(Value::as_str) {
        evidence_refs.push(path.into());
    }
    if let Some(digest) = value.get("headDigest").and_then(Value::as_str) {
        evidence_refs.push(format!("receiptDigest:{digest}"));
    }
    Some(OutcomeFinalizationCleanupProjection {
        deleted_count: count(OutcomeFinalizationResourceDisposition::Deleted),
        retained_count: count(OutcomeFinalizationResourceDisposition::Retained),
        unknown_count: count(OutcomeFinalizationResourceDisposition::Unknown),
        resources,
        reason: receipt.reason,
        evidence_refs,
    })
}

fn finalization_projection_from_outcome(
    root: &Path,
    outcome: &OutcomeV2,
) -> FinalizationProjection {
    if let Some(projection) = outcome.finalization.clone() {
        return projection;
    }
    if outcome
        .unknowns
        .iter()
        .any(|unknown| unknown == "resource_finalization_pending")
    {
        finalization_projection_from_parts(FinalizationProjectionParts {
            root,
            work_item_id: &outcome.work_item_id,
            state: "unknown",
            error_code: Some(FinalizationProjectionError::LegacyRaw(
                "resource_finalization_pending",
            )),
            disposition: None,
            action: "inspect_recovery_conditions_before_action",
            reliable: false,
            diagnostic: None,
        })
    } else {
        finalization_projection_from_parts(FinalizationProjectionParts {
            root,
            work_item_id: &outcome.work_item_id,
            state: "not_observed",
            error_code: None,
            disposition: None,
            action: "use_current_runtime_observation",
            reliable: false,
            diagnostic: None,
        })
    }
}

fn finalization_projection_unknown(
    code: FinalizationProjectionError<'_>,
) -> FinalizationProjection {
    finalization_projection_from_parts(FinalizationProjectionParts {
        root: Path::new("."),
        work_item_id: "unknown",
        state: "unknown",
        error_code: Some(code),
        disposition: None,
        action: "inspect_recovery_conditions_before_action",
        reliable: false,
        diagnostic: None,
    })
}

#[derive(Clone, Copy)]
enum FinalizationProjectionError<'a> {
    Known(FinalizationErrorCode),
    LegacyRaw(&'a str),
}

impl<'a> FinalizationProjectionError<'a> {
    fn as_str(self) -> &'a str {
        match self {
            Self::Known(code) => code.as_str(),
            Self::LegacyRaw(raw) => raw,
        }
    }

    fn typed_code(self) -> FinalizationErrorCode {
        match self {
            Self::Known(code) => code,
            Self::LegacyRaw(raw) => {
                FinalizationErrorCode::from_wire(raw).unwrap_or(FinalizationErrorCode::Unknown)
            }
        }
    }
}

struct FinalizationProjectionParts<'a> {
    root: &'a Path,
    work_item_id: &'a str,
    state: &'a str,
    error_code: Option<FinalizationProjectionError<'a>>,
    disposition: Option<&'a str>,
    action: &'a str,
    reliable: bool,
    diagnostic: Option<String>,
}

fn finalization_projection_from_parts(
    parts: FinalizationProjectionParts<'_>,
) -> FinalizationProjection {
    let FinalizationProjectionParts {
        root,
        work_item_id,
        state,
        error_code,
        disposition,
        action,
        reliable,
        diagnostic,
    } = parts;
    let observation_state = finalization_observation_state(state, disposition);
    let error = error_code.map(|code| FinalizationError {
        code: code.typed_code(),
        diagnostic,
    });
    let next_action = Some(finalization_action_projection_for_context(
        action,
        root,
        work_item_id,
    ));
    FinalizationProjection {
        state: state.into(),
        error_code: error_code.map(|code| code.as_str().to_owned()),
        disposition: disposition.map(str::to_owned),
        action: action.into(),
        reliable,
        observation_state: Some(observation_state),
        error,
        next_action,
        cleanup: None,
    }
}

fn finalization_observation_state(
    value: &str,
    disposition: Option<&str>,
) -> FinalizationObservationState {
    match value {
        "not_required" => FinalizationObservationState::NotRequired,
        "not_observed" => FinalizationObservationState::NotObserved,
        "receipt_missing" => FinalizationObservationState::ReceiptMissing,
        "record_corrupt" => FinalizationObservationState::RecordCorrupt,
        "identity_mismatch" => FinalizationObservationState::IdentityMismatch,
        "cleanup_pending" => FinalizationObservationState::CleanupPending,
        "verified" => match disposition {
            Some("retained") => FinalizationObservationState::VerifiedRetained,
            Some("deleted") => FinalizationObservationState::VerifiedDeleted,
            Some("abandoned") => FinalizationObservationState::VerifiedAbandoned,
            _ => FinalizationObservationState::Verified,
        },
        "historical_verified" => FinalizationObservationState::HistoricalVerified,
        "historical_unverifiable" => FinalizationObservationState::HistoricalUnverifiable,
        _ => FinalizationObservationState::Unknown,
    }
}

fn finalization_state_and_action_for_error(
    code: FinalizationErrorCode,
) -> (&'static str, &'static str) {
    match code {
        FinalizationErrorCode::ReceiptMissing => ("receipt_missing", "record_finalization_receipt"),
        FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable => (
            "historical_unverifiable",
            "stop_and_preserve_historical_archive",
        ),
        FinalizationErrorCode::HistoricalMaterialRecipeUnsupported => (
            "historical_unverifiable",
            "stop_and_preserve_historical_material",
        ),
        FinalizationErrorCode::CleanupPending => {
            ("cleanup_pending", "reobserve_resources_before_cleanup")
        }
        FinalizationErrorCode::IdentityMismatch
        | FinalizationErrorCode::BaseMismatch
        | FinalizationErrorCode::RuntimeMismatch => {
            ("identity_mismatch", "inspect_binding_and_recovery_evidence")
        }
        FinalizationErrorCode::UnsupportedSchema
        | FinalizationErrorCode::RecordCorrupt
        | FinalizationErrorCode::EmptyField
        | FinalizationErrorCode::InvalidDigest
        | FinalizationErrorCode::InvalidCode
        | FinalizationErrorCode::InvalidState
        | FinalizationErrorCode::InvalidDisposition
        | FinalizationErrorCode::ReplayMismatch
        | FinalizationErrorCode::TransitionForked
        | FinalizationErrorCode::TransitionStale => {
            ("record_corrupt", "inspect_binding_and_recovery_evidence")
        }
        _ => ("unknown", "inspect_recovery_conditions_before_action"),
    }
}

#[cfg(test)]
fn finalization_action_projection(action: &str) -> FinalizationActionProjection {
    finalization_action_projection_for_context(action, Path::new("."), "unknown")
}

fn finalization_action_projection_for_context(
    action: &str,
    root: &Path,
    work_item_id: &str,
) -> FinalizationActionProjection {
    let (id, authorization, safety, argv) = match action {
        "record_finalization_receipt" | "inspect_resources_and_record_receipt" => (
            FinalizationActionId::RecordFinalizationReceipt,
            FinalizationAuthorization::ProviderRequired,
            FinalizationSafety::RepositoryRecordOnly,
            Some(vec![
                "ai-cockpit".into(),
                "work-item".into(),
                "finalize".into(),
                "--repo".into(),
                root.display().to_string(),
                "--id".into(),
                work_item_id.into(),
                "--input".into(),
                root.join(".ai/decisions")
                    .join(format!("{work_item_id}.finalize.json"))
                    .display()
                    .to_string(),
            ]),
        ),
        "obtain_bound_provider_cleanup_observation" => (
            FinalizationActionId::InspectCurrentObservation,
            FinalizationAuthorization::ProviderRequired,
            FinalizationSafety::ObserveOnly,
            None,
        ),
        "reobserve_resources_before_cleanup" => (
            FinalizationActionId::VerifyFinalizationReceipt,
            FinalizationAuthorization::None,
            FinalizationSafety::ObserveOnly,
            Some(vec![
                "ai-cockpit".into(),
                "work-item".into(),
                "finalize-verify".into(),
                "--repo".into(),
                root.display().to_string(),
                "--id".into(),
                work_item_id.into(),
            ]),
        ),
        "record_close_decision_if_required"
        | "human_decision_or_lifecycle"
        | "request_human_close_with_retained_resources" => (
            FinalizationActionId::RecordCloseDecision,
            FinalizationAuthorization::HumanRequired,
            FinalizationSafety::HumanDecisionOnly,
            None,
        ),
        "retain_resources_and_follow_close_rules" => (
            FinalizationActionId::PreserveHistoricalEvidence,
            FinalizationAuthorization::None,
            FinalizationSafety::StopAndPreserveEvidence,
            None,
        ),
        "inspect_binding_and_recovery_evidence" => (
            FinalizationActionId::InspectRecoveryConditions,
            FinalizationAuthorization::None,
            FinalizationSafety::ObserveOnly,
            None,
        ),
        "inspect_finalization_result" | "use_current_runtime_observation" => (
            FinalizationActionId::InspectCurrentObservation,
            FinalizationAuthorization::None,
            FinalizationSafety::ObserveOnly,
            None,
        ),
        _ => (
            FinalizationActionId::StopAndPreserveEvidence,
            FinalizationAuthorization::None,
            FinalizationSafety::StopAndPreserveEvidence,
            None,
        ),
    };
    FinalizationActionProjection {
        id,
        authorization,
        safety,
        argv,
        evidence_refs: Vec::new(),
    }
}

fn governance_reason_keys_from_outcome(outcome: &OutcomeV2) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(gate) = outcome
        .failed_gate
        .as_deref()
        .or_else(|| outcome.task_outcome_report.as_ref()?.failed_gate.as_deref())
    {
        push_reason_for_gate(&mut keys, gate);
    }
    for unknown in &outcome.unknowns {
        push_reason_for_unknown(&mut keys, unknown);
    }
    if outcome.decision_state == Some(DecisionState::Red) && keys.is_empty() {
        keys.push("governance_reason_unknown".into());
    }
    keys
}

fn governance_reason_keys(
    root: &Path,
    work_item_id: &str,
    outcome: &OutcomeV2,
    runtime: Option<&RuntimeContext>,
) -> Vec<String> {
    let mut keys = governance_reason_keys_from_outcome(outcome);
    let controls = runtime
        .map(|runtime| {
            crate::validate_work_item_governance_controls_with_runtime(root, work_item_id, runtime)
        })
        .unwrap_or_else(|| crate::validate_work_item_governance_controls(root, work_item_id));
    match controls {
        Ok(report) => {
            if !matches!(
                report.scenario_coverage.as_str(),
                "verified" | "not_applicable"
            ) {
                keys.push("scenario_coverage_insufficient".into());
            }
            if !matches!(
                report.acceptance_evidence.as_str(),
                "verified" | "not_applicable"
            ) {
                keys.push("acceptance_evidence_insufficient".into());
            }
            let optional_alignment_is_unrecorded = report.intent_alignment == "unknown"
                && report
                    .unknowns
                    .iter()
                    .any(|unknown| unknown == "intent_alignment_missing");
            if !matches!(
                report.intent_alignment.as_str(),
                "resolved" | "not_applicable"
            ) && !optional_alignment_is_unrecorded
            {
                keys.push("intent_alignment_insufficient".into());
            }
            if !matches!(
                report.final_dimensions.as_str(),
                "verified" | "not_applicable"
            ) {
                keys.push("final_dimensions_insufficient".into());
            }
            for finding in report.findings {
                push_reason_for_control_code(&mut keys, &finding.code);
            }
            for unknown in report.unknowns {
                push_reason_for_unknown(&mut keys, &unknown);
            }
        }
        Err(_) => keys.push("governance_reason_unknown".into()),
    }
    keys.sort();
    keys.dedup();
    keys
}

fn push_reason_for_gate(keys: &mut Vec<String>, gate: &str) {
    let key = if gate.starts_with("finish.verification") {
        "verification_failed"
    } else if gate.starts_with("finish.preflight") {
        "preflight_failed"
    } else if gate.starts_with("finish.governance") {
        "governance_failed"
    } else if gate.starts_with("finish.lifecycle") {
        "lifecycle_failed"
    } else {
        "governance_gate_failed"
    };
    keys.push(key.into());
}

fn push_reason_for_unknown(keys: &mut Vec<String>, unknown: &str) {
    let key = if unknown == "unmanaged_descendant_closure_unproved" {
        "unmanaged_descendant_closure_unproved"
    } else if unknown == "wi_process_cleanup_unresolved"
        || unknown == "wi_process_cleanup_record_invalid"
    {
        "wi_process_cleanup_unknown"
    } else if unknown.starts_with("verification_attempt_cleanup_unknown:succeeded:") {
        "mac_command_succeeded_cleanup_unknown"
    } else if unknown.starts_with("verification_attempt_cleanup_unknown:failed:") {
        "mac_command_failed_cleanup_unknown"
    } else if unknown.starts_with("verification_attempt_cleanup_unknown:unknown:") {
        "mac_command_result_unknown_cleanup_unknown"
    } else if unknown == "prior_finish_diagnostic_unconfirmed" {
        "prior_finish_diagnostic_unconfirmed"
    } else if unknown == "verification_attempt_advisory_unavailable" {
        "verification_attempt_advisory_unavailable"
    } else if unknown.starts_with("verification_attempt_execution_failed:") {
        "verification_attempt_execution_failed"
    } else if unknown == "verification_evidence_missing" {
        "verification_evidence_missing"
    } else if unknown == "evidence_stale"
        || unknown.contains("evidence") && unknown.contains("stale")
    {
        "evidence_expired"
    } else if unknown == "evidence_contradictory" {
        "evidence_invalid"
    } else if unknown == "evidence_unknown" {
        "verification_evidence_unknown"
    } else if unknown == "identity_mismatch" {
        "evidence_identity_mismatch"
    } else if unknown == "outcome_report_invalid" {
        "outcome_report_invalid"
    } else if unknown.starts_with("required_scenario_") || unknown.starts_with("scenario_") {
        "scenario_coverage_insufficient"
    } else if unknown.starts_with("acceptance_") {
        "acceptance_evidence_insufficient"
    } else if unknown.starts_with("intent_alignment") {
        "intent_alignment_insufficient"
    } else if unknown.starts_with("final_dimension") {
        "final_dimensions_insufficient"
    } else if unknown.contains("authority") {
        "authorization_insufficient"
    } else if unknown.contains("scope") || unknown.contains("out_of_range") {
        "scope_out_of_range"
    } else {
        return;
    };
    keys.push(key.into());
}

fn push_reason_for_control_code(keys: &mut Vec<String>, code: &str) {
    if code.contains("acceptance") {
        keys.push("acceptance_evidence_insufficient".into());
    } else if code.contains("intent_alignment") {
        keys.push("intent_alignment_insufficient".into());
    } else if code.contains("scenario") {
        keys.push("scenario_coverage_insufficient".into());
    } else if code.contains("authority") {
        keys.push("authorization_insufficient".into());
    } else if code.contains("scope") || code.contains("range") {
        keys.push("scope_out_of_range".into());
    } else if code.contains("final_dimension") {
        keys.push("final_dimensions_insufficient".into());
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutcomeRenderView {
    Summary,
    Full,
}

pub fn render_human_outcome(input: &OutcomeRenderInput, language: &str) -> String {
    render_human_outcome_with_view(input, language, OutcomeRenderView::Full)
}

pub fn render_human_outcome_with_view(
    input: &OutcomeRenderInput,
    language: &str,
    view: OutcomeRenderView,
) -> String {
    render_with_finish_usage_reference(input, language, view, false)
}

fn render_with_finish_usage_reference(
    input: &OutcomeRenderInput,
    language: &str,
    view: OutcomeRenderView,
    finish_usage_reference: bool,
) -> String {
    let mut body = match view {
        OutcomeRenderView::Summary => {
            render_summary_outcome(input, language, finish_usage_reference)
        }
        OutcomeRenderView::Full => render_full_outcome(input, language, finish_usage_reference),
    };
    if let Some(file_size) = input
        .outcome
        .task_outcome_report
        .as_ref()
        .and_then(|report| report.file_size.as_deref())
    {
        body.push_str("\n\n");
        body.push_str(&file_size::render(file_size, normalized_language(language)));
    }
    if let Some(advisory) = input.outcome.source_coverage.as_deref() {
        body.push_str(&source_coverage::render(
            advisory,
            normalized_language(language),
        ));
    }
    if let Some(summary) = input.outcome.probe_summary.as_deref() {
        body.push_str("\n\n");
        body.push_str(&probe_summary::render(
            summary,
            normalized_language(language),
        ));
    }
    body
}

pub fn render_human_outcome_with_timezone(
    root: &Path,
    input: &OutcomeRenderInput,
    runtime: &RuntimeContext,
    language: &str,
    view: OutcomeRenderView,
    display_timezone: &str,
) -> Result<String, ObserverError> {
    render_human_outcome_with_timezone_with_hook(
        root,
        input,
        runtime,
        language,
        view,
        display_timezone,
        None,
    )
}

fn render_human_outcome_with_timezone_with_hook(
    root: &Path,
    input: &OutcomeRenderInput,
    runtime: &RuntimeContext,
    language: &str,
    view: OutcomeRenderView,
    display_timezone: &str,
    mut after_first_guard: Option<&mut dyn FnMut()>,
) -> Result<String, ObserverError> {
    require_outcome_generation(root, input)?;
    if let Some(hook) = after_first_guard.as_mut() {
        hook();
    }
    let mut filters = cockpit_protocol::AuditQueryFilters {
        work_item_id: Some(input.outcome.work_item_id.clone()),
        limit: Some(100),
        display_timezone: Some(display_timezone.into()),
        ..Default::default()
    };
    let event_types = [
        "work_item_started",
        "work_item_finished",
        "work_item_archived",
        "work_item_closed",
    ];
    let mut display_times: [Option<String>; 4] = std::array::from_fn(|_| None);
    let mut wall_elapsed_ms = None;
    loop {
        let page = crate::query_audit_events(root, runtime, &filters)?;
        for item in page.items {
            if let Some(index) = event_types.iter().position(|kind| *kind == item.event_type) {
                display_times[index] = item.display_time;
                if index == 3 {
                    wall_elapsed_ms = item.wall_elapsed_ms;
                }
            }
        }
        let Some(cursor) = page.next_cursor else {
            break;
        };
        filters.cursor = Some(cursor);
    }
    require_outcome_generation(root, input)?;
    let language = normalized_language(language);
    let (zone_label, labels, unknown, elapsed_label) = match language {
        "zh" => (
            "时区",
            ["开始", "完成", "归档", "关闭"],
            "未知",
            "墙钟历时（含等待）",
        ),
        "ja" => (
            "タイムゾーン",
            ["開始", "完了", "アーカイブ", "終了"],
            "不明",
            "壁時計の経過時間（待機を含む）",
        ),
        _ => (
            "Time zone",
            ["start", "finish", "archive", "close"],
            "unknown",
            "wall elapsed (includes waiting)",
        ),
    };
    let parts = labels
        .iter()
        .zip(display_times.iter())
        .map(|(label, time)| format!("{label}: {}", time.as_deref().unwrap_or(unknown)))
        .collect::<Vec<_>>();
    let elapsed = wall_elapsed_ms
        .map(|ms| format!("{ms} ms"))
        .unwrap_or_else(|| unknown.into());
    Ok(format!(
        "{}\n{zone_label}: {display_timezone}; {}; {elapsed_label}: {elapsed}",
        render_with_finish_usage_reference(
            input,
            language,
            view,
            finish_usage_reference_for_human_view(root, &input.outcome.work_item_id),
        ),
        parts.join("; "),
    ))
}

fn require_outcome_generation(
    root: &Path,
    input: &OutcomeRenderInput,
) -> Result<(), ObserverError> {
    let Some(assembly) = input.assembly.as_ref() else {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items"),
            message: "Outcome lifecycle generation is unavailable; result is unknown".into(),
        });
    };
    let context = RepositoryExecutionContext::capture(root)?;
    let snapshot = super::snapshot_digest(context.snapshot())?;
    let facts =
        assembly_observation_ledger(context.root(), &input.outcome.work_item_id)?.facts_digest();
    if snapshot != assembly.snapshot_digest || facts != assembly.facts_digest {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items"),
            message:
                "Outcome lifecycle facts changed during timezone projection; result is unknown"
                    .into(),
        });
    }
    Ok(())
}

pub fn render_full_human_outcome(input: &OutcomeRenderInput, language: &str) -> String {
    render_human_outcome_with_view(input, language, OutcomeRenderView::Full)
}

pub fn render_collaboration_outcome(
    projection: &crate::CollaborationOutcomeProjection,
    language: &str,
) -> String {
    if projection.state == "allowed"
        && projection.integration_owner.is_none()
        && projection.providers.is_empty()
        && projection.consumers.is_empty()
        && projection.waiting_edges.is_empty()
        && projection.invalidated_event_ids.is_empty()
        && projection.unhandled_requests.is_empty()
        && projection.composition_order.is_empty()
        && projection.blockers.is_empty()
        && projection.unknowns.is_empty()
        && !projection.human_decision_required
        && projection.composition_state == "not_observed"
        && projection.composition_applicability == "not_observed"
        && projection.target_merge_state == "not_observed"
        && projection.cleanup_state == "not_observed"
        && projection.execution_outcome
            == cockpit_verification::CompositionExecutionOutcome::Unknown
        && projection.cleanup_disposition
            == cockpit_verification::CompositionCleanupDisposition::Unknown
        && !projection.execution_evidence_complete
        && projection.revalidation == "not_required"
        && projection.reusable_checks.is_empty()
    {
        return String::new();
    }
    let language = normalized_language(language);
    let labels = match language {
        "zh" => (
            "跨 WI 协调",
            "状态",
            "实现状态",
            "组合验证",
            "执行结果",
            "执行证据完整",
            "组合适用性",
            "目标合并",
            "清理",
            "清理处置",
            "提供方",
            "消费者",
            "等待边",
            "影响事件",
            "阻塞",
            "未知",
            "人工决定",
            "复验",
            "可复用检查",
            "下一步",
        ),
        "ja" => (
            "WI 間調整",
            "状態",
            "実装状態",
            "構成検証",
            "実行結果",
            "実行証拠の完全性",
            "構成適用性",
            "対象マージ",
            "クリーンアップ",
            "クリーンアップ処置",
            "提供元",
            "利用者",
            "待機エッジ",
            "影響イベント",
            "ブロッカー",
            "不明点",
            "人間の判断",
            "再検証",
            "再利用可能な検査",
            "次のアクション",
        ),
        _ => (
            "Cross-WI coordination",
            "State",
            "Implementation state",
            "Composition verification",
            "Execution outcome",
            "Execution evidence complete",
            "Composition applicability",
            "Target merge",
            "Cleanup",
            "Cleanup disposition",
            "Providers",
            "Consumers",
            "Waiting edges",
            "Impact events",
            "Blockers",
            "Unknowns",
            "Human decision",
            "Revalidation",
            "Reusable checks",
            "Next action",
        ),
    };
    let owner = projection
        .integration_owner
        .as_deref()
        .unwrap_or("not observed");
    format!(
        "{}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}\n- integration owner/order: {}/{}\n",
        labels.0,
        projection.work_item_id,
        labels.1,
        projection.state,
        labels.2,
        projection.implementation_state,
        labels.3,
        projection.composition_state,
        labels.4,
        match projection.execution_outcome {
            cockpit_verification::CompositionExecutionOutcome::Passed => "passed",
            cockpit_verification::CompositionExecutionOutcome::Failed => "failed",
            cockpit_verification::CompositionExecutionOutcome::Unknown => "unknown",
        },
        labels.5,
        projection.execution_evidence_complete,
        labels.6,
        projection.composition_applicability,
        labels.7,
        projection.target_merge_state,
        labels.8,
        projection.cleanup_state,
        labels.9,
        match projection.cleanup_disposition {
            cockpit_verification::CompositionCleanupDisposition::Cleaned => "cleaned",
            cockpit_verification::CompositionCleanupDisposition::Deferred => "deferred",
            cockpit_verification::CompositionCleanupDisposition::Retained => "retained",
            cockpit_verification::CompositionCleanupDisposition::Failed => "failed",
            cockpit_verification::CompositionCleanupDisposition::Unknown => "unknown",
        },
        labels.10,
        projection.providers.join(", "),
        labels.11,
        projection.consumers.join(", "),
        labels.12,
        projection.waiting_edges.join(", "),
        labels.13,
        projection.invalidated_event_ids.join(", "),
        labels.14,
        projection.blockers.join(", "),
        labels.15,
        projection.unknowns.join(", "),
        labels.16,
        projection.human_decision_required,
        labels.17,
        projection.revalidation,
        labels.18,
        projection.reusable_checks.join(", "),
        labels.19,
        projection.next_action,
        owner,
        projection.composition_order.join(" -> "),
    )
}

pub(crate) const OUTCOME_TRANSPORT_ORIGIN_FIELD: &str = "outcomeTransportOriginVersion";
pub(crate) const OUTCOME_TRANSPORT_ORIGIN_VERSION: u64 = 1;

pub struct ArchiveOutcomeTransport {
    pub delivery: OutcomeDelivery,
    allows_initial_host_dispatch: bool,
}

impl ArchiveOutcomeTransport {
    pub fn allows_initial_host_dispatch(&self) -> bool {
        self.allows_initial_host_dispatch
    }
}

pub fn prepare_archive_outcome_transport(
    root: &Path,
    work_item_id: &str,
    _runtime: &RuntimeContext,
    language: &str,
) -> Result<ArchiveOutcomeTransport, ObserverError> {
    prepare_archive_outcome_transport_bound(root, work_item_id, language, None)
}

pub fn prepare_archive_outcome_delivery(
    root: &Path,
    work_item_id: &str,
    _runtime: &RuntimeContext,
    language: &str,
) -> Result<OutcomeDelivery, ObserverError> {
    prepare_archive_outcome_delivery_bound(root, work_item_id, language, None)
}

pub(super) fn prepare_archive_outcome_delivery_bound(
    root: &Path,
    work_item_id: &str,
    language: &str,
    expected_archive_identity: Option<&Digest>,
) -> Result<OutcomeDelivery, ObserverError> {
    prepare_archive_outcome_transport_bound(root, work_item_id, language, expected_archive_identity)
        .map(|transport| transport.delivery)
}

fn prepare_archive_outcome_transport_bound(
    root: &Path,
    work_item_id: &str,
    language: &str,
    expected_archive_identity: Option<&Digest>,
) -> Result<ArchiveOutcomeTransport, ObserverError> {
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    if !manifest_path.is_file() {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "archive delivery requires an immutable archive manifest".into(),
        });
    }
    let manifest_bytes = fs::read(&manifest_path).map_err(|source| ObserverError::Read {
        path: manifest_path.clone(),
        source,
    })?;
    let archive_identity = Digest::sha256_bytes(&manifest_bytes);
    if expected_archive_identity.is_some_and(|expected| expected != &archive_identity) {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "the published archive changed before its Outcome could be prepared".into(),
        });
    }
    let manifest: Value =
        serde_json::from_slice(&manifest_bytes).map_err(|error| ObserverError::State {
            path: manifest_path.clone(),
            message: format!("archive manifest is not valid JSON: {error}"),
        })?;
    let verified =
        super::verify_archive_manifest_with_report_options(root, work_item_id, &manifest, None)?;
    let allows_initial_host_dispatch = manifest[OUTCOME_TRANSPORT_ORIGIN_FIELD].as_u64()
        == Some(OUTCOME_TRANSPORT_ORIGIN_VERSION)
        && manifest["state"].as_str() == Some("archived")
        && manifest.get("historicalEvidence").is_none()
        && verified.archive_manifest_digest == archive_identity;
    let outcome_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.outcome.json"));
    let outcome_bytes = fs::read(&outcome_path).map_err(|source| ObserverError::Read {
        path: outcome_path.clone(),
        source,
    })?;
    let outcome_matches_manifest = manifest["files"]["outcomeDigest"].as_str()
        == Some(Digest::sha256_bytes(&outcome_bytes).as_str());
    if (expected_archive_identity.is_some() || allows_initial_host_dispatch)
        && !outcome_matches_manifest
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "the Outcome bytes no longer match the published archive".into(),
        });
    }
    let legacy_outcome: Value =
        serde_json::from_slice(&outcome_bytes).map_err(|error| ObserverError::State {
            path: outcome_path.clone(),
            message: format!("archived Outcome is not valid JSON: {error}"),
        })?;
    let mut outcome: OutcomeV2 = serde_json::from_value(archived_outcome_v2_value(&legacy_outcome))
        .map_err(|error| ObserverError::State {
            path: outcome_path.clone(),
            message: format!("archived Outcome does not match the current protocol: {error}"),
        })?;
    if outcome.work_item_id != work_item_id
        || outcome.repository_id != repository_id(root).to_string()
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "archived Outcome identity does not match the repository or Work Item".into(),
        });
    }
    if outcome_matches_manifest {
        outcome.probe_summary = super::frozen_finish_probe_summary(&verified);
    }
    let input = archive_outcome_render_input(outcome, legacy_outcome, &manifest);
    let language = normalized_language(language).to_owned();
    let body = render_with_finish_usage_reference(
        &input,
        &language,
        OutcomeRenderView::Full,
        verified.finish_bound_usage.is_some(),
    );
    let body_digest = Digest::sha256_bytes(body.as_bytes());
    let delivery_id = Digest::sha256_bytes(
        format!("{work_item_id}|{archive_identity}|{language}|{body_digest}").as_bytes(),
    );
    let segments = segment_outcome_delivery_body(
        &delivery_id,
        work_item_id,
        &archive_identity,
        &language,
        &body,
    );
    let body_summary = body
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .chars()
        .take(240)
        .collect::<String>();
    let next_action = localized_delivery_next_action(&language);
    let delivery = OutcomeDelivery {
        schema_version: OUTCOME_DELIVERY_SCHEMA_VERSION,
        delivery_id,
        work_item_id: work_item_id.to_owned(),
        archive_identity,
        language,
        view: "full".into(),
        body,
        body_digest,
        body_summary,
        segments,
        delivery_state: "prepared".into(),
        host_confirmation: "unknown".into(),
        next_action,
        outcome: Some(input.outcome.clone()),
        legacy_outcome: input.legacy_outcome.clone(),
        error: None,
    };
    Ok(ArchiveOutcomeTransport {
        delivery,
        allows_initial_host_dispatch,
    })
}

fn archived_outcome_v2_value(legacy_outcome: &Value) -> Value {
    const OUTCOME_V2_FIELDS: &[&str] = &[
        "schemaVersion",
        "repositoryId",
        "workItemId",
        "state",
        "decisionState",
        "summary",
        "acceptanceResults",
        "unknowns",
        "evidenceRefs",
        "humanBenefitReport",
        "taskOutcomeReport",
        "failedGate",
        "recoveryCondition",
        "recoveryDecision",
        "historicalStatus",
        "governanceReasons",
        "finalization",
        "sourceCoverage",
    ];
    let mut value = legacy_outcome.clone();
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|key, _| OUTCOME_V2_FIELDS.contains(&key.as_str()));
        if fields.get("state").and_then(Value::as_str) == Some("finish_ready") {
            fields.insert("state".into(), Value::String("verified".into()));
        } else if fields.get("state").and_then(Value::as_str) == Some("blocked") {
            fields.insert("state".into(), Value::String("unknown".into()));
        }
    }
    value
}

fn archive_outcome_render_input(
    outcome: OutcomeV2,
    legacy_outcome: Value,
    manifest: &Value,
) -> OutcomeRenderInput {
    let manifest_state = manifest["state"].as_str().unwrap_or("archived");
    let historical = outcome.historical_status.is_some()
        || matches!(manifest_state, "superseded" | "retired" | "replaced");
    let superseded = outcome.historical_status.as_deref() == Some("superseded")
        || manifest_state == "superseded";
    let lifecycle_status = if historical {
        if superseded {
            "historical_superseded"
        } else {
            "historical"
        }
    } else {
        "archived"
    };
    let finalization = outcome
        .finalization
        .clone()
        .unwrap_or(FinalizationProjection {
            state: "not_observed".into(),
            error_code: None,
            disposition: None,
            action: "not_recorded_at_archive".into(),
            reliable: false,
            observation_state: Some(FinalizationObservationState::NotObserved),
            error: None,
            next_action: None,
            cleanup: None,
        });
    let reason_keys = outcome.governance_reasons.clone();
    OutcomeRenderInput {
        outcome,
        delivery_continuity: None,
        legacy_outcome: Some(legacy_outcome),
        human_decision: HumanDecisionProjection::Missing,
        archived_unclosed: !historical,
        lifecycle_status: lifecycle_status.into(),
        finalization,
        reason_keys,
        assembly: None,
    }
}

fn delivery_continuity_projection(
    root: &Path,
    outcome: &OutcomeV2,
    runtime: Option<&RuntimeContext>,
) -> Option<DeliveryContinuityProjection> {
    let contract_path = outcome_contract_path(root, &outcome.work_item_id).ok()?;
    let contract = match super::read_contract(&contract_path) {
        Ok(contract) => contract,
        Err(_) => return None,
    };
    let predecessor_id = contract.predecessor_work_item_id.clone()?;
    let unknown = |reason: &str| DeliveryContinuityProjection {
        schema_version: 1,
        state: "unknown".into(),
        predecessor_work_item_id: None,
        predecessor_archive_state: "unknown".into(),
        predecessor_archive_manifest_digest: None,
        external_validation_state: "unknown".into(),
        external_binding_state: "unknown".into(),
        successor_lifecycle_state: "unknown".into(),
        runtime_admitted_next_action: None,
        material_review_reference: None,
        reason: Some(reason.into()),
    };
    let lineage =
        match super::recovery_predecessor_lineage_for_candidate(root, &outcome.work_item_id) {
            Ok(lineage) if lineage.contains(&predecessor_id) => lineage,
            Ok(_) => return Some(unknown("recovery_lineage_unverified")),
            Err(_) => return Some(unknown("recovery_lineage_unverified")),
        };
    let _ = lineage;
    let predecessor_contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{predecessor_id}.contract.json"));
    let predecessor_contract_document =
        match super::read_contract_document(&predecessor_contract_path) {
            Ok(document)
                if contract.predecessor_contract_digest.as_ref() == Some(&document.digest) =>
            {
                document
            }
            _ => return Some(unknown("predecessor_contract_binding_invalid")),
        };
    let predecessor_contract = predecessor_contract_document.contract;
    if predecessor_contract.repository_id != contract.repository_id
        || contract.repository_id != repository_id(root).to_string()
    {
        return Some(unknown("predecessor_repository_identity_invalid"));
    }
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{predecessor_id}.archive.json"));
    let manifest_bytes = match super::read_governance_bytes(&manifest_path) {
        Ok(bytes) => bytes,
        Err(_) => return Some(unknown("predecessor_archive_missing")),
    };
    let manifest = match serde_json::from_slice::<Value>(&manifest_bytes) {
        Ok(manifest) => manifest,
        Err(_) => return Some(unknown("predecessor_archive_invalid")),
    };
    let (predecessor_archive_state, archive_manifest_digest) = match manifest["state"].as_str() {
        Some("archived")
            if manifest["workItemId"] == predecessor_id
                && super::verify_archive_manifest(root, &predecessor_id, &manifest).is_ok() =>
        {
            ("verified_archived", Digest::sha256_bytes(&manifest_bytes))
        }
        Some("replaced") => match validated_retirement_manifest_digest(
            root,
            &predecessor_id,
            RetirementDisposition::Replaced(&contract.work_item_id),
            &predecessor_contract_document.digest,
            &manifest,
        ) {
            Some(digest) => ("replaced_not_verified", digest),
            None => return Some(unknown("predecessor_retirement_unverified")),
        },
        _ => return Some(unknown("predecessor_archive_unverified")),
    };
    let current_contract_digest = match super::read_contract_document(&contract_path) {
        Ok(document) => document.digest,
        Err(_) => return Some(unknown("successor_contract_binding_unavailable")),
    };
    let material_review_reference = material_review_reference_projection(
        root,
        &contract,
        &current_contract_digest,
        &predecessor_contract,
        &predecessor_contract_document.digest,
    );
    let binding_state = match effective_resource_context(root, &contract.work_item_id, &contract) {
        Ok(Some(_)) => "bound",
        Ok(None) => "not_bound",
        Err(_) => return Some(unknown("successor_resource_binding_unavailable")),
    };
    let status = runtime.and_then(|runtime| {
        super::work_item_status_snapshot_with_runtime(root, &contract.work_item_id, runtime).ok()
    });
    if runtime.is_some() && status.is_none() {
        return Some(DeliveryContinuityProjection {
            schema_version: 1,
            state: "unknown".into(),
            predecessor_work_item_id: Some(predecessor_id),
            predecessor_archive_state: predecessor_archive_state.into(),
            predecessor_archive_manifest_digest: Some(archive_manifest_digest),
            external_validation_state: "pending".into(),
            external_binding_state: binding_state.into(),
            successor_lifecycle_state: "unknown".into(),
            runtime_admitted_next_action: None,
            material_review_reference,
            reason: Some("successor_status_unavailable".into()),
        });
    }
    let (successor_lifecycle_state, next_action) = match status.as_ref() {
        Some(status) => {
            let action = status
                .action_explanation
                .as_ref()
                .and_then(|explanation| explanation.recommended_action.as_deref())
                .filter(|action| status.safe_actions.iter().any(|safe| safe == action))
                .map(str::to_owned);
            (status.lifecycle_phase.clone(), action)
        }
        None => ("runtime_status_not_supplied".into(), None),
    };
    Some(DeliveryContinuityProjection {
        schema_version: 1,
        state: "in_progress".into(),
        predecessor_work_item_id: Some(predecessor_id),
        predecessor_archive_state: predecessor_archive_state.into(),
        predecessor_archive_manifest_digest: Some(archive_manifest_digest),
        external_validation_state: "pending".into(),
        external_binding_state: binding_state.into(),
        successor_lifecycle_state,
        runtime_admitted_next_action: next_action,
        material_review_reference,
        reason: Some(if binding_state == "not_bound" {
            "external_provider_validation_not_bound".into()
        } else {
            "external_provider_validation_not_verified".into()
        }),
    })
}

fn material_review_reference_projection(
    root: &Path,
    current_contract: &cockpit_protocol::Contract,
    current_contract_digest: &Digest,
    predecessor_contract: &cockpit_protocol::Contract,
    predecessor_contract_digest: &Digest,
) -> Option<MaterialReviewReferenceProjection> {
    let current_profile_digest = match current_contract.material_inspection_review_profile() {
        Ok(Some(profile)) => cockpit_protocol::digest_json(&profile).ok(),
        Ok(None) => None,
        Err(_) => return None,
    };
    let unavailable = |reason: &str| MaterialReviewReferenceProjection {
        schema_version: 1,
        state: "unavailable".into(),
        predecessor_work_item_id: predecessor_contract.work_item_id.clone(),
        predecessor_contract_digest: predecessor_contract_digest.clone(),
        predecessor_request_digest: None,
        reference_only: true,
        satisfies_current_review: false,
        same_content_blobs: Vec::new(),
        context_differences: vec!["contract".into()],
        prior_hunk_identity: "not_retained".into(),
        prior_scanner_identity: "not_attested_in_receipt".into(),
        prior_policy_identity: "not_retained_in_receipt".into(),
        current_unknown_codes: Vec::new(),
        current_finding_codes: Vec::new(),
        reason: Some(reason.into()),
    };
    let Some((receipt, summary_request_digest)) =
        read_predecessor_material_review_receipt(root, &predecessor_contract.work_item_id)
    else {
        return Some(unavailable("predecessor_review_receipt_unavailable"));
    };
    if receipt.repository_id != current_contract.repository_id
        || receipt.work_item_id != predecessor_contract.work_item_id
        || receipt.contract_digest != *predecessor_contract_digest
        || summary_request_digest != receipt.request_digest
        || receipt.assurance != MaterialInspectionReviewAssurance::SelfDeclared
        || receipt.decision != MaterialInspectionReviewDecision::AcceptPermittedUnknowns
    {
        return Some(unavailable("predecessor_review_receipt_identity_invalid"));
    }
    let Ok(Some(predecessor_profile)) = predecessor_contract.material_inspection_review_profile()
    else {
        return Some(unavailable("predecessor_review_profile_unavailable"));
    };
    let Ok(predecessor_profile_digest) = cockpit_protocol::digest_json(&predecessor_profile) else {
        return Some(unavailable("predecessor_review_profile_invalid"));
    };
    if receipt.profile_digest != predecessor_profile_digest {
        return Some(unavailable("predecessor_review_profile_binding_invalid"));
    }
    let Ok(current_request) =
        super::plan_work_item_material_review(root, &current_contract.work_item_id)
    else {
        return Some(unavailable("current_material_request_unavailable"));
    };
    if current_request.work_item_id != current_contract.work_item_id
        || current_request.repository_id != current_contract.repository_id
        || current_request.contract_digest != *current_contract_digest
        || receipt.reviewed_source_head.is_none()
    {
        return Some(unavailable("current_material_request_identity_invalid"));
    }
    let reviewed_source_head = receipt.reviewed_source_head.as_deref().unwrap_or_default();
    let Ok(git) = cockpit_git::GitRepository::discover(root) else {
        return Some(unavailable("source_history_unavailable"));
    };
    if !git
        .is_ancestor_bounded(
            reviewed_source_head,
            &current_request.reviewed_source_head,
            1024,
        )
        .unwrap_or(false)
    {
        return Some(unavailable("predecessor_review_source_not_ancestor"));
    }

    let mut seen = BTreeSet::new();
    let mut same_content_blobs = Vec::new();
    for reference in &receipt.evidence_refs {
        if reference.path.starts_with(".ai/") {
            continue;
        }
        if !safe_material_source_path(&reference.path)
            || !seen.insert(reference.path.as_str())
            || !path_is_in_scope(&reference.path, &predecessor_contract.scope)
        {
            return Some(unavailable("predecessor_review_source_reference_invalid"));
        }
        let Ok(old_bytes) =
            super::git_revision_blob_bytes(root, reviewed_source_head, &reference.path)
        else {
            return Some(unavailable("predecessor_review_source_blob_unavailable"));
        };
        if Digest::sha256_bytes(&old_bytes) != reference.digest {
            return Some(unavailable("predecessor_review_source_blob_mismatch"));
        }
        let Ok(current_bytes) = super::git_revision_blob_bytes(
            root,
            &current_request.reviewed_source_head,
            &reference.path,
        ) else {
            return Some(unavailable("current_source_blob_unavailable"));
        };
        if Digest::sha256_bytes(&current_bytes) == reference.digest {
            same_content_blobs.push(MaterialReviewBlobReference {
                path: reference.path.clone(),
                digest: reference.digest.clone(),
            });
        }
    }
    if seen.is_empty() {
        return Some(unavailable("predecessor_review_has_no_source_references"));
    }
    same_content_blobs.sort_by(|left, right| left.path.cmp(&right.path));

    let mut context_differences = Vec::new();
    if receipt.contract_digest != *current_contract_digest {
        context_differences.push("contract".into());
    }
    if predecessor_contract.base_revision != current_contract.base_revision {
        context_differences.push("base_revision".into());
    }
    if predecessor_contract.scope != current_contract.scope {
        context_differences.push("scope".into());
    }
    if current_profile_digest.as_ref() != Some(&receipt.profile_digest) {
        context_differences.push("review_profile".into());
    }
    if receipt.material_manifest_digest != current_request.material_manifest_digest {
        context_differences.push("material_manifest".into());
    }
    if receipt.request_digest != current_request.request_digest {
        context_differences.push("request".into());
    }
    context_differences.sort();
    context_differences.dedup();

    Some(MaterialReviewReferenceProjection {
        schema_version: 1,
        state: if context_differences.is_empty() {
            "content_matches_context_unverified".into()
        } else {
            "context_changed".into()
        },
        predecessor_work_item_id: predecessor_contract.work_item_id.clone(),
        predecessor_contract_digest: predecessor_contract_digest.clone(),
        predecessor_request_digest: Some(receipt.request_digest),
        reference_only: true,
        satisfies_current_review: false,
        same_content_blobs,
        context_differences,
        prior_hunk_identity: "not_retained".into(),
        prior_scanner_identity: "not_attested_in_receipt".into(),
        prior_policy_identity: "not_retained_in_receipt".into(),
        current_unknown_codes: current_request.raw_unknown_codes,
        current_finding_codes: current_request.finding_codes,
        reason: Some("prior_review_is_read_only_context_not_current_authority".into()),
    })
}

fn safe_material_source_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|component| !component.is_empty() && component != "." && component != "..")
        && !path.starts_with(".ai/")
}

fn path_is_in_scope(path: &str, scope: &[String]) -> bool {
    scope.iter().any(|pattern| {
        matches!(
            super::scope_pattern_relation(pattern, path),
            super::ScopeRelation::Overlap
        )
    })
}

fn read_predecessor_material_review_receipt(
    root: &Path,
    predecessor_id: &str,
) -> Option<(MaterialInspectionReviewDecisionReceipt, Digest)> {
    let archive = root.join(".ai/work-items/archive");
    let summary_name = format!("{predecessor_id}.summary.json");
    let summary_path = archive.join(&summary_name);
    let root_dir = cap_std::fs::Dir::open_ambient_dir(root, cap_std::ambient_authority()).ok()?;
    let ai_path = root.join(".ai");
    let ai = super::open_cap_directory_nofollow_strict(&root_dir, ".ai", &ai_path).ok()?;
    let work_items_path = ai_path.join("work-items");
    let work_items =
        super::open_cap_directory_nofollow_strict(&ai, "work-items", &work_items_path).ok()?;
    let archive_dir =
        super::open_cap_directory_nofollow_strict(&work_items, "archive", &archive).ok()?;
    let summary_bytes = super::read_cap_file_nofollow_bounded(
        &archive_dir,
        &summary_name,
        &summary_path,
        cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES as u64,
    )
    .ok()?;
    super::reject_duplicate_json_keys(&summary_bytes).ok()?;
    let summary: Value = serde_json::from_slice(&summary_bytes).ok()?;
    if summary["workItemId"] != predecessor_id {
        return None;
    }
    let pointer = summary.get("materialReviewReceipt")?;
    let path = pointer.get("path")?.as_str()?;
    let file_digest = pointer.get("digest")?.as_str()?.parse::<Digest>().ok()?;
    let request_digest = pointer
        .get("requestDigest")?
        .as_str()?
        .parse::<Digest>()
        .ok()?;
    let receipt_digest = pointer
        .get("receiptDigest")?
        .as_str()?
        .parse::<Digest>()
        .ok()?;
    let request_hex = request_digest.as_str().strip_prefix("sha256:")?;
    let expected_path =
        format!(".ai/evidence/material-inspection-review/{predecessor_id}/{request_hex}.json");
    if path != expected_path {
        return None;
    }
    let evidence_path = root.join(".ai/evidence");
    let evidence =
        super::open_cap_directory_nofollow_strict(&ai, "evidence", &evidence_path).ok()?;
    let review_path = evidence_path.join("material-inspection-review");
    let review = super::open_cap_directory_nofollow_strict(
        &evidence,
        "material-inspection-review",
        &review_path,
    )
    .ok()?;
    let predecessor_path = review_path.join(predecessor_id);
    let predecessor_dir =
        super::open_cap_directory_nofollow_strict(&review, predecessor_id, &predecessor_path)
            .ok()?;
    let receipt_name = format!("{request_hex}.json");
    let receipt_path = predecessor_path.join(&receipt_name);
    let receipt_bytes = super::read_cap_file_nofollow_bounded(
        &predecessor_dir,
        &receipt_name,
        &receipt_path,
        cockpit_git::MAX_BOUNDED_GIT_OUTPUT_BYTES as u64,
    )
    .ok()?;
    super::reject_duplicate_json_keys(&receipt_bytes).ok()?;
    if Digest::sha256_bytes(&receipt_bytes) != file_digest {
        return None;
    }
    let receipt: MaterialInspectionReviewDecisionReceipt =
        serde_json::from_slice(&receipt_bytes).ok()?;
    receipt.validate_integrity().ok()?;
    if receipt.request_digest != request_digest || receipt.receipt_digest != receipt_digest {
        return None;
    }
    Some((receipt, request_digest))
}

fn segment_outcome_delivery_body(
    delivery_id: &Digest,
    work_item_id: &str,
    archive_identity: &Digest,
    language: &str,
    body: &str,
) -> Vec<OutcomeDeliverySegment> {
    let chars = body.chars().collect::<Vec<_>>();
    let chunks = if chars.is_empty() {
        vec![String::new()]
    } else {
        chars
            .chunks(OUTCOME_DELIVERY_MAX_SEGMENT_CHARS)
            .map(|chunk| chunk.iter().collect::<String>())
            .collect::<Vec<_>>()
    };
    let total_parts = chunks.len() as u32;
    chunks
        .into_iter()
        .enumerate()
        .map(|(index, body)| OutcomeDeliverySegment {
            schema_version: OUTCOME_DELIVERY_SCHEMA_VERSION,
            delivery_id: delivery_id.clone(),
            work_item_id: work_item_id.to_owned(),
            archive_identity: archive_identity.clone(),
            language: language.to_owned(),
            part: index as u32 + 1,
            total_parts,
            body_digest: Digest::sha256_bytes(body.as_bytes()),
            body,
        })
        .collect()
}

fn localized_delivery_next_action(language: &str) -> String {
    match language {
        "zh" => "Runtime 已准备并返回完整正文；宿主是否接受或展示未知，请将同一正文作为独立 assistant 消息转发。".into(),
        "ja" => "Runtime は完全な本文を準備して返しました。ホストの受理・表示は不明です。同じ本文を独立した assistant message として転送してください。".into(),
        _ => "Runtime prepared and returned the complete body; host acceptance or display is unknown. Forward the same body as an independent assistant message.".into(),
    }
}

fn lifecycle_status(
    root: &Path,
    outcome: &OutcomeV2,
    historical: bool,
    superseded: bool,
) -> String {
    if historical {
        return if superseded {
            "historical_superseded".into()
        } else {
            "historical".into()
        };
    }
    if outcome
        .unknowns
        .iter()
        .any(|reason| reason == "ordinary_finish_invalidated")
    {
        return "invalidated".into();
    }
    let archive_contract = root
        .join(".ai/work-items/archive")
        .join(format!("{}.contract.json", outcome.work_item_id));
    if archive_contract.is_file() {
        if !outcome_has_invalid_frozen_usage(outcome)
            && crate::close_decision_is_valid_for_status(
                root,
                &outcome.work_item_id,
                &outcome.repository_id,
            )
        {
            return "closed".into();
        }
        return "archived".into();
    }
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", outcome.work_item_id));
    fs::read(&summary_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|summary| {
            summary
                .get("state")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "unknown".into())
}

fn outcome_has_invalid_frozen_usage(outcome: &OutcomeV2) -> bool {
    outcome
        .task_outcome_report
        .as_ref()
        .and_then(|report| report.usage.as_ref())
        .is_some_and(invalid_frozen_usage)
}

fn invalid_frozen_usage(usage: &cockpit_protocol::UsageSummary) -> bool {
    usage
        .unknown_reasons
        .iter()
        .any(|reason| reason == "frozen_usage_invalid")
}

#[derive(Clone, Debug)]
pub enum HumanDecisionProjection {
    Missing,
    Valid {
        decision: HumanDecision,
        assurance: Option<String>,
    },
    Invalid(&'static str),
}

fn load_human_decision(root: &Path, work_item_id: &str) -> HumanDecisionProjection {
    let path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return HumanDecisionProjection::Missing;
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return HumanDecisionProjection::Invalid("decision record is not a regular file");
    }
    let Ok(bytes) = fs::read(&path) else {
        return HumanDecisionProjection::Invalid("decision record cannot be read");
    };
    let Ok(record): Result<Value, _> = serde_json::from_slice(&bytes) else {
        return HumanDecisionProjection::Invalid("decision record is not valid JSON");
    };
    if record.get("workItemId").and_then(Value::as_str) != Some(work_item_id) {
        return HumanDecisionProjection::Invalid(
            "decision record Work Item binding is missing or mismatched",
        );
    }
    let expected_repository_id = repository_id(root).to_string();
    if record.get("repositoryId").and_then(Value::as_str) != Some(expected_repository_id.as_str()) {
        return HumanDecisionProjection::Invalid(
            "decision record repository binding is missing or mismatched",
        );
    }
    if record.get("state").and_then(Value::as_str) != Some("closed") {
        return HumanDecisionProjection::Invalid("decision record state is not closed");
    }
    if record.get("decisionState").and_then(Value::as_str) != Some("confirmed") {
        return HumanDecisionProjection::Invalid("decision record is not confirmed");
    }
    let Some(structured) = record.get("structuredDecision").cloned() else {
        return HumanDecisionProjection::Invalid("structured decision is missing");
    };
    let assurance = record
        .get("assurance")
        .or_else(|| structured.get("assurance"))
        .and_then(Value::as_str)
        .filter(|value| {
            matches!(
                *value,
                "self_declared"
                    | "repository_verified"
                    | "provider_verified"
                    | "enterprise_verified"
            )
        })
        .map(str::to_owned);
    let Ok(decision): Result<HumanDecision, _> = serde_json::from_value(structured) else {
        return HumanDecisionProjection::Invalid(
            "structured decision fields are incomplete or unknown",
        );
    };
    for value in [
        decision.decision.as_str(),
        decision.actor.as_str(),
        decision.authority_source.as_str(),
        decision.reason.as_str(),
        decision.decided_at.as_str(),
    ] {
        if value.trim().is_empty() {
            return HumanDecisionProjection::Invalid(
                "structured decision contains an empty required field",
            );
        }
    }
    if record.get("humanDecision").and_then(Value::as_str) != Some(decision.decision.as_str()) {
        return HumanDecisionProjection::Invalid(
            "decision record summary does not match structured decision",
        );
    }
    HumanDecisionProjection::Valid {
        decision,
        assurance,
    }
}

#[cfg(test)]
mod render_tests;

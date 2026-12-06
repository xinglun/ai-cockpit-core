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
    TaskOutcomeReport, UsageAssurance, UsageCoverage, UsageSourceKind, UsageSummary,
    UsageTokenCounts,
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
        let input =
            assemble_outcome_render_input_with_hook(root, work_item_id, Some(runtime), None)?;
        let collaboration = crate::collaboration_outcome_projection(root, work_item_id, runtime);
        let human_handoff = match display_timezone {
            Some(zone) => {
                render_human_outcome_with_timezone(root, &input, runtime, language, view, zone)?
            }
            None => render_human_outcome_with_view(&input, language, view),
        };
        Ok(WorkItemOutcomeSnapshot {
            input,
            collaboration,
            human_handoff,
        })
    })
}

pub fn outcome_render_input_from_outcome(root: &Path, outcome: OutcomeV2) -> OutcomeRenderInput {
    build_outcome_render_input(root, outcome)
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
        legacy_outcome: load_legacy_outcome_projection(root, &outcome.work_item_id),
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
        let mut input = OutcomeRenderInput {
            legacy_outcome: load_legacy_outcome_projection(context.root(), work_item_id),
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
        Err(_) => return finalization_projection_unknown("contract_missing"),
    };
    let Some(contract_bytes) = ledger.cached_file_bytes(&contract_path).ok().flatten() else {
        return finalization_projection_unknown("contract_invalid");
    };
    let Ok(contract) = serde_json::from_slice::<cockpit_protocol::Contract>(contract_bytes) else {
        return finalization_projection_unknown("contract_invalid");
    };
    let effective_context = match effective_resource_context(root, work_item_id, &contract) {
        Ok(context) => context,
        Err(error) => return finalization_projection_unknown(&error.to_string()),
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
                error_code: Some("record_corrupt"),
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
                error_code: Some("receipt_missing"),
                disposition: None,
                action: "record_finalization_receipt",
                reliable: false,
                diagnostic: Some("resource finalization receipt is not present".into()),
            });
        }
        Err(_) => return finalization_projection_unknown("receipt_unreadable"),
    }
    match super::verify_resource_finalization_internal(root, work_item_id, runtime) {
        Ok(value) => {
            let disposition = value["disposition"].as_str().map(str::to_owned);
            let state = value["state"].as_str().unwrap_or("verified");
            let action = match disposition.as_deref() {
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
            let (state, action) = finalization_state_and_action_for_error(code);
            finalization_projection_from_parts(FinalizationProjectionParts {
                root,
                work_item_id,
                state,
                error_code: Some(finalization_error_code_name(code)),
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
            error_code: Some("resource_finalization_pending"),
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

fn finalization_projection_unknown(code: &str) -> FinalizationProjection {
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

struct FinalizationProjectionParts<'a> {
    root: &'a Path,
    work_item_id: &'a str,
    state: &'a str,
    error_code: Option<&'a str>,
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
        code: finalization_error_code(code),
        diagnostic,
    });
    let next_action = Some(finalization_action_projection_for_context(
        action,
        root,
        work_item_id,
    ));
    FinalizationProjection {
        state: state.into(),
        error_code: error_code.map(str::to_owned),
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
        _ => FinalizationObservationState::Unknown,
    }
}

fn finalization_error_code(value: &str) -> FinalizationErrorCode {
    match value {
        "contract_missing" => FinalizationErrorCode::ContractMissing,
        "contract_invalid" => FinalizationErrorCode::ContractInvalid,
        "receipt_missing" => FinalizationErrorCode::ReceiptMissing,
        "receipt_unreadable" => FinalizationErrorCode::ReceiptUnreadable,
        "record_corrupt" => FinalizationErrorCode::RecordCorrupt,
        "unsupported_schema" => FinalizationErrorCode::UnsupportedSchema,
        "empty_field" => FinalizationErrorCode::EmptyField,
        "invalid_digest" => FinalizationErrorCode::InvalidDigest,
        "invalid_code" => FinalizationErrorCode::InvalidCode,
        "identity_mismatch" => FinalizationErrorCode::IdentityMismatch,
        "invalid_state" => FinalizationErrorCode::InvalidState,
        "invalid_disposition" => FinalizationErrorCode::InvalidDisposition,
        "replay_mismatch" => FinalizationErrorCode::ReplayMismatch,
        "transition_forked" => FinalizationErrorCode::TransitionForked,
        "transition_stale" => FinalizationErrorCode::TransitionStale,
        "cleanup_pending" => FinalizationErrorCode::CleanupPending,
        "runtime_mismatch" => FinalizationErrorCode::RuntimeMismatch,
        "base_mismatch" => FinalizationErrorCode::BaseMismatch,
        "historical_recovery_required" => FinalizationErrorCode::HistoricalRecoveryRequired,
        "observation_unavailable" => FinalizationErrorCode::ObservationUnavailable,
        _ => FinalizationErrorCode::Unknown,
    }
}

fn finalization_error_code_name(code: FinalizationErrorCode) -> &'static str {
    match code {
        FinalizationErrorCode::ContractMissing => "contract_missing",
        FinalizationErrorCode::ContractInvalid => "contract_invalid",
        FinalizationErrorCode::ReceiptMissing => "receipt_missing",
        FinalizationErrorCode::ReceiptUnreadable => "receipt_unreadable",
        FinalizationErrorCode::RecordCorrupt => "record_corrupt",
        FinalizationErrorCode::UnsupportedSchema => "unsupported_schema",
        FinalizationErrorCode::EmptyField => "empty_field",
        FinalizationErrorCode::InvalidDigest => "invalid_digest",
        FinalizationErrorCode::InvalidCode => "invalid_code",
        FinalizationErrorCode::IdentityMismatch => "identity_mismatch",
        FinalizationErrorCode::InvalidState => "invalid_state",
        FinalizationErrorCode::InvalidDisposition => "invalid_disposition",
        FinalizationErrorCode::ReplayMismatch => "replay_mismatch",
        FinalizationErrorCode::TransitionForked => "transition_forked",
        FinalizationErrorCode::TransitionStale => "transition_stale",
        FinalizationErrorCode::CleanupPending => "cleanup_pending",
        FinalizationErrorCode::RuntimeMismatch => "runtime_mismatch",
        FinalizationErrorCode::BaseMismatch => "base_mismatch",
        FinalizationErrorCode::HistoricalRecoveryRequired => "historical_recovery_required",
        FinalizationErrorCode::ObservationUnavailable => "observation_unavailable",
        FinalizationErrorCode::Unknown => "unknown",
    }
}

fn finalization_state_and_action_for_error(
    code: FinalizationErrorCode,
) -> (&'static str, &'static str) {
    match code {
        FinalizationErrorCode::ReceiptMissing => ("receipt_missing", "record_finalization_receipt"),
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
        "record_close_decision_if_required" | "human_decision_or_lifecycle" => (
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
    render_full_outcome(input, language)
}

pub fn render_human_outcome_with_view(
    input: &OutcomeRenderInput,
    language: &str,
    view: OutcomeRenderView,
) -> String {
    match view {
        OutcomeRenderView::Summary => render_summary_outcome(input, language),
        OutcomeRenderView::Full => render_full_outcome(input, language),
    }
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
        render_human_outcome_with_view(input, language, view),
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

pub fn prepare_archive_outcome_delivery(
    root: &Path,
    work_item_id: &str,
    _runtime: &RuntimeContext,
    language: &str,
) -> Result<OutcomeDelivery, ObserverError> {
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
    let manifest: Value =
        serde_json::from_slice(&manifest_bytes).map_err(|error| ObserverError::State {
            path: manifest_path.clone(),
            message: format!("archive manifest is not valid JSON: {error}"),
        })?;
    super::verify_archive_manifest(root, work_item_id, &manifest)?;
    let archive_identity = Digest::sha256_bytes(&manifest_bytes);
    let outcome_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.outcome.json"));
    let outcome_bytes = fs::read(&outcome_path).map_err(|source| ObserverError::Read {
        path: outcome_path.clone(),
        source,
    })?;
    let legacy_outcome: Value =
        serde_json::from_slice(&outcome_bytes).map_err(|error| ObserverError::State {
            path: outcome_path.clone(),
            message: format!("archived Outcome is not valid JSON: {error}"),
        })?;
    let outcome: OutcomeV2 = serde_json::from_value(archived_outcome_v2_value(&legacy_outcome))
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
    let input = archive_outcome_render_input(outcome, legacy_outcome, &manifest);
    let language = normalized_language(language).to_owned();
    let body = render_full_human_outcome(&input, &language);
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
    Ok(OutcomeDelivery {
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

fn append_delivery_continuity(
    body: String,
    projection: Option<&DeliveryContinuityProjection>,
    language: &str,
) -> String {
    let Some(projection) = projection else {
        return body;
    };
    let section = if projection.state == "unknown" {
        match language {
            "zh" => format!(
                "交付连续性 v{}\n- 前任关联未验证；不推断完成或已交付。\n- 整体交付状态：未知。",
                projection.schema_version
            ),
            "ja" => format!(
                "引き継ぎ継続性 v{}\n- predecessor の関連付けを検証できません。完了または納品済みとは推定しません。\n- 全体の納品状態：不明。",
                projection.schema_version
            ),
            _ => format!(
                "Delivery continuity v{}\n- Predecessor lineage is unverified; no completion or delivery claim is inferred.\n- Overall delivery: unknown.",
                projection.schema_version
            ),
        }
    } else {
        let predecessor = projection
            .predecessor_work_item_id
            .as_deref()
            .unwrap_or("unknown");
        let next = projection
            .runtime_admitted_next_action
            .as_deref()
            .unwrap_or("unknown");
        let predecessor_fact = if projection.predecessor_archive_state == "replaced_not_verified" {
            match language {
                "zh" => format!(
                    "- 已替代前任：{predecessor}；not_verified。原始记录已保留，替代不表示验证通过。"
                ),
                "ja" => format!(
                    "- replaced の predecessor：{predecessor}；not_verified。元の記録を保持し、検証済みとはみなしません。"
                ),
                _ => format!(
                    "- Replaced predecessor: {predecessor}; not_verified. Original records are preserved; replacement does not assert verification."
                ),
            }
        } else {
            match language {
                "zh" => format!("- 前任本地归档：{predecessor} 已验证并保留。"),
                "ja" => format!(
                    "- predecessor のローカル archive：{predecessor} は検証済みで保持されています。"
                ),
                _ => {
                    format!("- Predecessor local archive: {predecessor} is verified and preserved.")
                }
            }
        };
        match language {
            "zh" => format!(
                "交付连续性 v{}\n{predecessor_fact}\n- 外部验证：待完成（尚无已验证的 provider/CI 结果）。\n- 当前修复状态：{}。\n- Runtime 允许的下一步：{next}。\n- 整体交付状态：进行中。",
                projection.schema_version, projection.successor_lifecycle_state
            ),
            "ja" => format!(
                "引き継ぎ継続性 v{}\n{predecessor_fact}\n- 外部検証：保留中（検証済み provider/CI 結果はありません）。\n- 現在の修復状態：{}。\n- Runtime が許可する次の操作：{next}。\n- 全体の納品状態：進行中。",
                projection.schema_version, projection.successor_lifecycle_state
            ),
            _ => format!(
                "Delivery continuity v{}\n{predecessor_fact}\n- External validation: pending (no verified provider/CI result is bound).\n- Active repair: {}.\n- Runtime-admitted next action: {next}.\n- Overall delivery: in progress.",
                projection.schema_version, projection.successor_lifecycle_state
            ),
        }
    };
    let material_reference = projection
        .material_review_reference
        .as_ref()
        .map(|reference| render_material_review_reference(reference, language));
    match material_reference {
        Some(reference) => format!("{body}\n\n{section}\n\n{reference}"),
        None => format!("{body}\n\n{section}"),
    }
}

fn render_material_review_reference(
    reference: &MaterialReviewReferenceProjection,
    language: &str,
) -> String {
    let matching = reference.same_content_blobs.len();
    let current_unknowns = reference.current_unknown_codes.len();
    let context = if reference.context_differences.is_empty() {
        "context equivalence is not established".to_owned()
    } else {
        reference.context_differences.join(", ")
    };
    match language {
        "zh" => format!(
            "前任材料审阅参考 v{}（{}）\n- 已核实相同的已提交文件字节：{matching} 项；这是内容参照，不表示扫描器或审阅上下文相同。\n- 上下文差异：{context}。\n- 前次 hunk 身份未保留，scanner 身份未由回执证明，policy 身份未保留。\n- 仅供只读参考；不授权或满足当前审阅。当前 Findings：{} 项；当前 Unknown：{current_unknowns} 项。",
            reference.schema_version,
            reference.predecessor_work_item_id,
            reference.current_finding_codes.len()
        ),
        "ja" => format!(
            "前任の材料レビュー参照 v{}（{}）\n- 同一のコミット済みファイル bytes を確認：{matching} 件。これは内容の参照であり、scanner やレビュー context が同じことを意味しません。\n- context の差異：{context}。\n- 前回の hunk identity は保存されておらず、scanner identity は receipt で証明されず、policy identity も保存されていません。\n- 読み取り専用の参考情報です。現在のレビューを許可も充足もしません。現在の Finding：{} 件、Unknown：{current_unknowns} 件。",
            reference.schema_version,
            reference.predecessor_work_item_id,
            reference.current_finding_codes.len()
        ),
        _ => format!(
            "Prior material review reference v{} ({})\n- Same committed file bytes verified: {matching}; this is content context only and does not establish the same scanner or review context.\n- Context differences: {context}.\n- Prior hunk identity was not retained; scanner identity is not attested by the receipt; policy identity was not retained.\n- Read-only reference only; it does not authorize the current review or satisfy it. Current Findings: {}; current Unknowns remain: {current_unknowns}.",
            reference.schema_version,
            reference.predecessor_work_item_id,
            reference.current_finding_codes.len()
        ),
    }
}

fn render_summary_outcome(input: &OutcomeRenderInput, language: &str) -> String {
    let outcome = &input.outcome;
    let language = normalized_language(language);
    let historical_kind = outcome.historical_status.as_deref();
    let historical = historical_kind.is_some();
    let superseded = historical_kind == Some("superseded");
    let (marker, status) = if superseded {
        match language {
            "zh" => ("🟡", "历史已替代"),
            "ja" => ("🟡", "履歴として置換済み"),
            _ => ("🟡", "Superseded historical item"),
        }
    } else {
        outcome_status(&outcome.state, outcome.decision_state.as_ref(), language)
    };
    let report = &outcome.human_benefit_report;
    let task_report = outcome.task_outcome_report.as_ref();
    let not_recorded = match language {
        "zh" => "未记录",
        "ja" => "未記録",
        _ => "Not recorded",
    };
    let (result_title, key_changes, uncertainty, next_action, status_labels) = match language {
        "zh" => (
            "结果",
            "关键变化",
            "剩余不确定性",
            "人的下一步",
            ("验证状态", "生命周期状态", "人工决定状态", "治理信号"),
        ),
        "ja" => (
            "結果",
            "主な変更",
            "残る不確実性",
            "人間の次のアクション",
            (
                "検証状態",
                "ライフサイクル状態",
                "人間の判断状態",
                "ガバナンスシグナル",
            ),
        ),
        _ => (
            "Result",
            "Key changes",
            "Remaining uncertainty",
            "Human next step",
            (
                "Verification",
                "Lifecycle",
                "Human decision",
                "Governance signal",
            ),
        ),
    };
    let raw_lifecycle = input.lifecycle_status.clone();
    let lifecycle = localized_lifecycle_status(raw_lifecycle.clone(), language);
    let decision_projection = input.human_decision.clone();
    let human_decision_status = localized_human_decision_status(&decision_projection, language);
    let governance_signal = localized_governance_signal(outcome.decision_state.as_ref(), language);
    let localized_summary = if historical {
        if superseded {
            match language {
                "zh" => {
                    "该 Work Item 已作为历史 predecessor 被显式替代；原始证据未被重写，也未按当前 Runtime 重验证。"
                }
                "ja" => {
                    "この Work Item は履歴 predecessor として明示的に置換されました。元の evidence は書き換えず、現在の Runtime では再検証していません。"
                }
                _ => {
                    "This Work Item was explicitly superseded as a historical predecessor; original evidence was not rewritten or revalidated under the current Runtime."
                }
            }
        } else {
            match language {
                "zh" => "历史验证证据未按当前 Runtime 重新验证；这不是当前失败。",
                "ja" => {
                    "履歴の検証 evidence は現在の Runtime で再検証されていません。現在の失敗ではありません。"
                }
                _ => {
                    "Historical verification evidence was not revalidated under the current Runtime; this is not a current failure."
                }
            }
        }
    } else {
        localized_outcome_summary(&outcome.state, outcome.decision_state.as_ref(), language)
    };

    let mut result_items = vec![
        format!("{}: {status}", status_labels.0),
        format!("{}: {lifecycle}", status_labels.1),
        format!("{}: {human_decision_status}", status_labels.2),
        format!("{}: {governance_signal}", status_labels.3),
        localized_summary.to_string(),
    ];
    result_items.push(localized_evidence_refs(
        &outcome.evidence_refs,
        language,
        not_recorded,
    ));

    let mut key_change_items = task_report
        .map(|report| {
            let delivered = report
                .sections
                .delivered_changes
                .iter()
                .filter(|claim| !claim.text.starts_with("Changed path:")
                    && !claim.text.starts_with("Observed source path:"))
                .cloned()
                .collect::<Vec<_>>();
            let mut items = summary_claims_with_evidence(&delivered, language, "change");
            if items.is_empty() && !historical && outcome.state == OutcomeState::Verified {
                let observed = report.sections.delivered_changes.iter().filter_map(|claim| {
                    if claim.inference || claim.evidence_refs.is_empty() {
                        return None;
                    }
                    let path = claim.text.strip_prefix("Observed source path: ")?;
                    (!path.is_empty() && !path.starts_with(".ai/") && path != ".ai"
                        && !path.chars().any(char::is_control))
                        .then_some((path, claim.evidence_refs.as_slice()))
                }).collect::<std::collections::BTreeMap<_, _>>();
                if let Some((_, evidence)) = observed.first_key_value() {
                    let examples = observed.keys().take(3).copied().collect::<Vec<_>>().join(", ");
                    let count = observed.len();
                    let label = match language {
                        "zh" => format!("本次验证记录的源码变更：{count} 个路径（最多列 3 个）"),
                        "ja" => format!("今回の検証で記録されたソース変更：{count} パス（最大 3 件を表示）"),
                        _ => format!("Source changes recorded for this verification: {count} paths (up to 3 shown)"),
                    };
                    items.push(format!("{label}: {examples} [{}]", localized_evidence_refs(evidence, language, "Not recorded")));
                }
            }
            items
        })
        .unwrap_or_default();
    if let Some(release) = task_report.and_then(|report| report.release.as_ref()) {
        key_change_items.push(localized_release_projection(release, language));
    }
    if let Some(cleanup) = input.finalization.cleanup.as_ref() {
        key_change_items.extend(localized_cleanup_items(
            cleanup,
            &input.finalization,
            language,
        ));
    }
    let key_change_items = if key_change_items.is_empty() {
        vec![not_recorded.to_string()]
    } else {
        key_change_items
    };

    let not_ready = localized_not_ready_status(outcome, &input.reason_keys, language);
    let failed_gate = if historical {
        None
    } else {
        outcome
            .failed_gate
            .as_deref()
            .or_else(|| task_report.and_then(|report| report.failed_gate.as_deref()))
    };
    let failed_gate_item = failed_gate.map(|gate| {
        let label = match language {
            "zh" => "失败 gate",
            "ja" => "失敗した gate",
            _ => "Failed gate",
        };
        format!("{label}: {gate}")
    });
    let recovery_action = failed_gate.map(|gate| {
        let label = match language {
            "zh" => "恢复条件",
            "ja" => "復旧条件",
            _ => "Recovery condition",
        };
        format!("{label}: {}", localized_recovery_action(gate, language))
    });
    let mut uncertainty_items = Vec::new();
    let mut stop_items = task_report
        .map(|report| claim_texts(&report.sections.forced_stops))
        .unwrap_or_default();
    if historical {
        stop_items.clear();
    } else if stop_items.is_empty()
        && matches!(
            outcome.state,
            OutcomeState::NotReady | OutcomeState::Unknown
        )
    {
        stop_items.push(not_ready.clone());
    }
    uncertainty_items.extend(stop_items);
    if !historical {
        for reason in &input.reason_keys {
            push_unique(
                &mut uncertainty_items,
                localized_governance_reason(reason, language),
            );
        }
    }
    if let Some(item) = failed_gate_item {
        push_unique(&mut uncertainty_items, item);
    }
    if let Some(action) = recovery_action {
        push_unique(&mut uncertainty_items, action);
    }
    if let Some(report) = task_report {
        for claim in report
            .sections
            .risks
            .iter()
            .chain(report.sections.warnings.iter())
            .chain(report.sections.residual_risks.iter())
        {
            for item in summary_claims_with_evidence(std::slice::from_ref(claim), language, "risk")
            {
                push_unique(&mut uncertainty_items, item);
            }
        }
        for claim in &report.sections.limitations {
            for item in
                summary_claims_with_evidence(std::slice::from_ref(claim), language, "limitation")
            {
                push_unique(&mut uncertainty_items, item);
            }
        }
    }
    let mut unknowns_all = outcome.unknowns.clone();
    unknowns_all.extend(report.unknowns.iter().cloned());
    unknowns_all.sort();
    unknowns_all.dedup();
    uncertainty_items.extend(unknowns_all);
    if report.user_visible_changes.is_empty() && report.affected_users.is_empty() {
        let no_benefit = match language {
            "zh" => "用户可见收益尚未声明。",
            "ja" => "ユーザー向けの効果はまだ宣言されていません。",
            _ => "User-visible benefit has not been declared.",
        };
        push_unique(&mut uncertainty_items, no_benefit.to_string());
    }
    if uncertainty_items.is_empty() {
        uncertainty_items.push(localized_risk_absence(task_report, language));
    } else if !uncertainty_items.iter().any(|item| {
        item.starts_with("Risk findings:")
            || item.starts_with("风险评估：")
            || item.starts_with("リスク評価：")
    }) {
        push_unique(
            &mut uncertainty_items,
            localized_risk_absence(task_report, language),
        );
    }

    if input.archived_unclosed || input.finalization.state != "not_observed" {
        push_unique(
            &mut uncertainty_items,
            localized_finalization_status(&input.finalization, language),
        );
    }
    let next = localized_summary_next_action(
        language,
        outcome,
        &raw_lifecycle,
        historical,
        superseded,
        input.archived_unclosed,
        &input.finalization,
        &input.reason_keys,
        &decision_projection,
    );
    let decision_detail = match &decision_projection {
        HumanDecisionProjection::Missing => human_decision_status.clone(),
        HumanDecisionProjection::Valid {
            decision,
            assurance,
        } => render_human_decision(decision, assurance.as_deref(), language, not_recorded),
        HumanDecisionProjection::Invalid(reason) => {
            let label = match language {
                "zh" => "未知：结构化人工决定记录无效",
                "ja" => "不明：構造化された人間の判断記録が無効です",
                _ => "Unknown: structured human decision record is invalid",
            };
            format!("{label} ({reason})")
        }
    };
    let full_report_hint = match language {
        "zh" => {
            "完整证据报告：CLI 使用 ai-cockpit work-item outcome --repo <repository> --id <work-item> --view full；MCP 使用 work_item_outcome 的 view: full。"
        }
        "ja" => {
            "完全な evidence report：CLI は ai-cockpit work-item outcome --repo <repository> --id <work-item> --view full、MCP は work_item_outcome の view: full を使用します。"
        }
        _ => {
            "Full evidence report: use ai-cockpit work-item outcome --repo <repository> --id <work-item> --view full in CLI, or view: full with MCP work_item_outcome."
        }
    };
    let header = format!(
        "Outcome: {marker} {status} — {}\n{result_title}",
        outcome.work_item_id
    );
    let usage_items = format!(
        "\n{}",
        bullet_lines(
            &localized_report_usage_items(task_report, language),
            not_recorded
        )
    );
    append_delivery_continuity(
        format!(
            "{header}\n- {}\n- {}\n- {}\n- {}\n- {}\n- {}{usage_items}\n\n{key_changes}\n{}\n\n{uncertainty}\n{}\n\n{next_action}\n- {next}\n- {decision_detail}\n- {full_report_hint}",
            result_items[0],
            result_items[1],
            result_items[2],
            result_items[3],
            result_items[4],
            result_items[5],
            bullet_lines(&key_change_items, not_recorded),
            bullet_lines(&uncertainty_items, not_recorded),
        ),
        input.delivery_continuity.as_ref(),
        language,
    )
}

fn localized_usage_count(value: Option<u64>, language: &str) -> String {
    value.map_or_else(
        || match language {
            "zh" => "未知".into(),
            "ja" => "不明".into(),
            _ => "unknown".into(),
        },
        |value| value.to_string(),
    )
}

fn localized_usage_counts(counts: &UsageTokenCounts, language: &str) -> String {
    let labels = match language {
        "zh" => ["输入", "输出", "缓存输入", "推理"],
        "ja" => ["入力", "出力", "キャッシュ入力", "推論"],
        _ => ["input", "output", "cached input", "reasoning"],
    };
    [
        counts.input_tokens,
        counts.output_tokens,
        counts.cached_input_tokens,
        counts.reasoning_tokens,
    ]
    .into_iter()
    .enumerate()
    .map(|(index, count)| {
        format!(
            "{} {}",
            labels[index],
            localized_usage_count(count, language)
        )
    })
    .collect::<Vec<_>>()
    .join(", ")
}

fn localized_usage_assurance(value: UsageAssurance, language: &str) -> &'static str {
    match (language, value) {
        ("zh", UsageAssurance::CallerClaim) => "调用方声明",
        ("ja", UsageAssurance::CallerClaim) => "呼び出し元の申告",
        (_, UsageAssurance::CallerClaim) => "caller claim",
        ("zh", UsageAssurance::VerifiedAdapter) => "已验证适配器",
        ("ja", UsageAssurance::VerifiedAdapter) => "検証済みアダプター",
        (_, UsageAssurance::VerifiedAdapter) => "verified adapter",
        ("zh", UsageAssurance::Unknown) => "未知",
        ("ja", UsageAssurance::Unknown) => "不明",
        (_, UsageAssurance::Unknown) => "unknown",
    }
}

pub(super) fn localized_report_usage_items(
    report: Option<&TaskOutcomeReport>,
    language: &str,
) -> Vec<String> {
    let missing_reason = if report.is_some() {
        "historical_usage_not_recorded"
    } else {
        "task_report_unavailable"
    };
    localized_usage_items(
        report.and_then(|report| report.usage.as_ref()),
        language,
        missing_reason,
    )
}

fn localized_usage_items(
    usage: Option<&UsageSummary>,
    language: &str,
    missing_reason: &str,
) -> Vec<String> {
    let (
        coverage_label,
        cutoff_label,
        reasons_label,
        totals_label,
        subtotal_label,
        reported_label,
        configured_label,
        source_label,
        model_assurance_label,
        token_assurance_label,
        records_label,
        receipt_label,
    ) = match language {
        "zh" => (
            "用量覆盖",
            "截止时间",
            "未知原因",
            "用量小计",
            "分组小计",
            "报告模型",
            "配置模型",
            "来源标签（调用方声明）",
            "模型可信度",
            "令牌可信度",
            "记录数",
            "用量回执",
        ),
        "ja" => (
            "使用量の範囲",
            "締切時刻",
            "不明の理由",
            "使用量の小計",
            "グループ小計",
            "報告モデル",
            "設定モデル",
            "出所ラベル（申告）",
            "モデルの保証",
            "トークンの保証",
            "記録数",
            "使用量の記録",
        ),
        _ => (
            "Usage coverage",
            "cutoff",
            "unknown reasons",
            "Usage totals",
            "Usage subtotal",
            "reported model",
            "configured model",
            "source labels (caller declared)",
            "model assurance",
            "token assurance",
            "records",
            "Usage receipt",
        ),
    };
    let coverage = match (
        language,
        usage.map_or(UsageCoverage::Unknown, |usage| usage.coverage),
    ) {
        ("zh", UsageCoverage::Unknown) => "未知 (unknown)",
        ("zh", UsageCoverage::Partial) => "部分 (partial)",
        ("zh", UsageCoverage::Complete) => "完整 (complete)",
        ("ja", UsageCoverage::Unknown) => "不明 (unknown)",
        ("ja", UsageCoverage::Partial) => "一部 (partial)",
        ("ja", UsageCoverage::Complete) => "完全 (complete)",
        (_, UsageCoverage::Unknown) => "unknown",
        (_, UsageCoverage::Partial) => "partial",
        (_, UsageCoverage::Complete) => "complete",
    };
    let reasons = usage.map_or_else(
        || missing_reason.to_owned(),
        |usage| {
            if usage.unknown_reasons.is_empty() {
                match language {
                    "zh" => "无",
                    "ja" => "なし",
                    _ => "none",
                }
                .to_owned()
            } else {
                usage.unknown_reasons.join(", ")
            }
        },
    );
    let unknown = localized_usage_count(None, language);
    let cutoff = usage.map_or(unknown.as_str(), |usage| usage.cutoff.as_str());
    let records = usage.map_or_else(
        || unknown.clone(),
        |usage| usage.receipt_refs.len().to_string(),
    );
    let counts = usage.map(|usage| usage.totals.clone()).unwrap_or_default();
    let mut items = vec![format!(
        "{coverage_label}: {coverage}; {cutoff_label}: {cutoff}; {reasons_label}: {reasons}; {records_label}: {records}",
    )];
    items.push(format!(
        "{totals_label}: {}",
        localized_usage_counts(&counts, language)
    ));
    for estimate in usage.into_iter().flat_map(|usage| &usage.agent_estimates) {
        let label = match language {
            "zh" => "Agent 估算（不计入用量小计）",
            "ja" => "Agent の推定（使用量集計の対象外）",
            _ => "Agent estimate (excluded from usage totals)",
        };
        items.push(format!(
            "{label}: {}",
            localized_usage_counts(estimate, language)
        ));
    }
    for reference in usage.into_iter().flat_map(|usage| &usage.receipt_refs) {
        items.push(format!(
            "{receipt_label}: {} ({})",
            reference.path, reference.digest
        ));
    }
    for subtotal in usage.into_iter().flat_map(|usage| &usage.subtotals) {
        let missing = match language {
            "zh" => "未报告",
            "ja" => "未報告",
            _ => "not reported",
        };
        let reported = subtotal.reported_model.as_deref().unwrap_or(missing);
        let configured = if subtotal.configured_models.is_empty() {
            missing.to_owned()
        } else {
            subtotal.configured_models.join(", ")
        };
        let source_kinds = subtotal
            .source_kinds
            .iter()
            .map(|kind| match kind {
                UsageSourceKind::ProviderReported => "provider-reported",
                UsageSourceKind::HostReported => "host-reported",
                UsageSourceKind::AgentDeclared => "agent-declared",
                UsageSourceKind::AgentEstimate => "agent-estimate",
            })
            .collect::<Vec<_>>()
            .join(", ");
        items.push(format!(
            "{subtotal_label}: {reported_label} {reported}; {configured_label} {configured}; {source_label} {source_kinds}; {model_assurance_label} {}; {token_assurance_label} {}; role {}; phase {}; {records_label} {}; {}",
            localized_usage_assurance(subtotal.model_assurance, language),
            localized_usage_assurance(subtotal.token_assurance, language),
            subtotal.role,
            subtotal.phase,
            subtotal.record_count,
            localized_usage_counts(&subtotal.counts, language),
        ));
    }
    items
}

fn normalized_language(language: &str) -> &str {
    cockpit_protocol::normalize_work_item_outcome_language(language)
}

fn push_unique(items: &mut Vec<String>, item: String) {
    if !item.trim().is_empty() && !items.iter().any(|existing| existing == &item) {
        items.push(item);
    }
}

fn summary_claims_with_evidence(
    claims: &[OutcomeClaim],
    language: &str,
    kind: &str,
) -> Vec<String> {
    claims
        .iter()
        .filter(|claim| !claim.text.trim().is_empty())
        .map(|claim| {
            let text = if kind == "risk" {
                calibrated_risk_claims(std::slice::from_ref(claim), language)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| claim.text.clone())
            } else {
                format_claim(claim, language, kind)
            };
            if claim.evidence_refs.is_empty() {
                text
            } else {
                format!(
                    "{text} [{}]",
                    localized_evidence_refs(&claim.evidence_refs, language, "Not recorded")
                )
            }
        })
        .collect()
}

fn localized_evidence_refs(refs: &[String], language: &str, not_recorded: &str) -> String {
    let label = match language {
        "zh" => "证据引用",
        "ja" => "evidence 参照",
        _ => "Evidence refs",
    };
    if refs.is_empty() {
        format!("{label}: {not_recorded}")
    } else {
        format!("{label}: {}", refs.join(", "))
    }
}

fn localized_not_ready_status(
    outcome: &OutcomeV2,
    reason_keys: &[String],
    language: &str,
) -> String {
    if reason_keys
        .iter()
        .any(|key| key == "acceptance_evidence_insufficient")
    {
        return localized_governance_reason("acceptance_evidence_insufficient", language);
    }
    if reason_keys
        .iter()
        .any(|key| key == "intent_alignment_insufficient")
    {
        return localized_governance_reason("intent_alignment_insufficient", language);
    }
    if reason_keys
        .iter()
        .any(|key| key == "scenario_coverage_insufficient")
    {
        return localized_governance_reason("scenario_coverage_insufficient", language);
    }
    if reason_keys.iter().any(|key| key == "scope_out_of_range") {
        return localized_governance_reason("scope_out_of_range", language);
    }
    if reason_keys
        .iter()
        .any(|key| key == "authorization_insufficient")
    {
        return localized_governance_reason("authorization_insufficient", language);
    }
    let has = |code: &str| outcome.unknowns.iter().any(|unknown| unknown == code);
    if reason_keys.iter().any(|key| key == "evidence_expired") {
        return match language {
            "zh" => "当前 repository 快照中的验证证据已过期，不能宣称当前结果。".into(),
            "ja" => "現在の repository snapshot に対する検証 evidence が期限切れで、current result は主張できません。".into(),
            _ => "Verification evidence is stale for the current repository snapshot; a current result cannot be claimed.".into(),
        };
    }
    if has("resource_finalization_pending") {
        return match language {
            "zh" => "验证可能有效，但 provider finalization 证据缺失或无效；不能作为终态。".into(),
            "ja" => "検証は有効な可能性がありますが、provider finalization evidence が欠落または無効で、終端状態にはできません。".into(),
            _ => "Verification may be valid, but provider finalization evidence is missing or invalid; the outcome is not terminal.".into(),
        };
    }
    if has("close_decision_pending") || has("close_decision_invalid") {
        return match language {
            "zh" => "验证可能有效，但必需的人工 close 决定缺失或无效；不能作为已关闭。".into(),
            "ja" => "検証は有効な可能性がありますが、必要な人間の close 判断が欠落または無効で、closed とは言えません。".into(),
            _ => "Verification may be valid, but the required human close decision is missing or invalid; the item is not closed.".into(),
        };
    }
    if reason_keys.iter().any(|key| {
        matches!(
            key.as_str(),
            "evidence_invalid"
                | "verification_evidence_unknown"
                | "outcome_report_invalid"
                | "evidence_identity_mismatch"
        )
    }) {
        return match language {
            "zh" => "验证证据无法确认或与当前上下文不一致；结果已停止。".into(),
            "ja" => "検証 evidence を確認できないか現在の context と一致せず、結果は停止しています。".into(),
            _ => "Verification evidence could not be confirmed or does not match this context; the outcome is stopped.".into(),
        };
    }
    match language {
        "zh" => "必需的验证证据尚未生成，不能宣称完成。".into(),
        "ja" => "必須の検証 evidence がまだなく、完了とは言えません。".into(),
        _ => "Required verification evidence is not present; completion cannot be claimed.".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn localized_summary_next_action(
    language: &str,
    outcome: &OutcomeV2,
    lifecycle: &str,
    historical: bool,
    superseded: bool,
    archived_unclosed: bool,
    finalization: &FinalizationProjection,
    reason_keys: &[String],
    decision: &HumanDecisionProjection,
) -> String {
    if historical {
        return if superseded {
            match language {
                "zh" => "保留原始历史证据；后续工作由 successor Work Item 负责，不要重新解释为当前失败。".into(),
                "ja" => "元の履歴 evidence を保持し、後続作業は successor Work Item で行います。現在の失敗とは解釈しません。".into(),
                _ => "Preserve the historical evidence; the successor owns follow-up work, and this is not a current failure.".into(),
            }
        } else {
            match language {
                "zh" => "保留历史证据；如需当前结果，再用当前 Runtime 重新验证，不要将其解释为当前失败。".into(),
                "ja" => "履歴 evidence を保持し、current result が必要な場合だけ現在の Runtime で再検証してください。現在の失敗とは解釈しません。".into(),
                _ => "Preserve the historical evidence; reverify with the current Runtime only when a current result is needed, and do not treat it as a current failure.".into(),
            }
        };
    }
    if archived_unclosed {
        if matches!(finalization.state.as_str(), "not_observed" | "not_required") {
            return match language {
                "zh" => "审阅归档证据后记录明确的人工 close 决定；完成 close 前不得开始下一个 Work Item。".into(),
                "ja" => "アーカイブ evidence を確認して明示的な人間の close 判断を記録してください。close 完了前に次の Work Item を開始しないでください。".into(),
                _ => "Review the archive evidence and record the explicit human close decision; do not start another Work Item until close is complete.".into(),
            };
        }
        return localized_finalization_action(finalization, language);
    }
    if lifecycle == "closed" {
        return match language {
            "zh" => "该 Work Item 已关闭；本次交接不需要新的人工决定。不要把验证状态扩展解释为其他授权。".into(),
            "ja" => "この Work Item はクローズ済みです。この handoff で新たな人間の判断は不要です。検証状態を別の権限として解釈しないでください。".into(),
            _ => "This Work Item is closed; no new human decision is required by this handoff. Do not broaden verification into another authorization.".into(),
        };
    }
    if reason_keys.iter().any(|key| key == "evidence_expired") {
        return stale_verification_next_action(language).into();
    }
    if let HumanDecisionProjection::Valid { .. } = decision {
        return match language {
            "zh" => "人工决定已记录；仅按该决定的明确范围继续，不能从验证状态推导更高授权。".into(),
            "ja" => "人間の判断は記録済みです。その明示された範囲だけに従い、検証状態から上位の権限を推論しないでください。".into(),
            _ => "A human decision is recorded; follow only its explicit scope and do not infer broader authorization from verification.".into(),
        };
    }
    if let Some(key) = reason_keys.iter().find(|key| {
        matches!(
            key.as_str(),
            "acceptance_evidence_insufficient"
                | "intent_alignment_insufficient"
                | "scenario_coverage_insufficient"
                | "final_dimensions_insufficient"
                | "scope_out_of_range"
                | "authorization_insufficient"
        )
    }) {
        return localized_governance_next_action(key, language);
    }
    match (language, &outcome.state, outcome.decision_state.as_ref()) {
        ("zh", OutcomeState::Verified, _) => "审阅证据后再决定是否继续；🟢 不代表已授权合并或发布。".into(),
        ("zh", _, Some(DecisionState::Red)) => "修复无效证据并重新验证；在此之前保持停止。".into(),
        ("zh", _, _) => "补齐缺失证据并重新验证；在此之前保持停止。".into(),
        ("ja", OutcomeState::Verified, _) => "証拠を確認してから続行を判断してください。🟢 はマージやリリースの承認ではありません。".into(),
        ("ja", _, Some(DecisionState::Red)) => "無効な evidence を修復して再検証してください。それまでは停止します。".into(),
        ("ja", _, _) => "不足している evidence を補い、再検証してください。それまでは停止状態を維持します。".into(),
        (_, OutcomeState::Verified, _) => "Review the evidence before deciding whether to proceed; 🟢 does not authorize merge or release.".into(),
        (_, _, Some(DecisionState::Red)) => "Repair the invalid evidence and verify again; remain stopped until then.".into(),
        (_, _, _) => "Repair the missing evidence and verify again; remain stopped until then.".into(),
    }
}

fn stale_verification_next_action(language: &str) -> &'static str {
    match language {
        "zh" => "针对当前检出重新运行工作项已登记的验证，再用新回执复核；旧回执可保留作历史证据。",
        "ja" => {
            "現在のチェックアウトで Work Item に登録された検証を再実行し、新しい記録で確認してください。以前の記録は履歴として保持できます。"
        }
        _ => {
            "Rerun the Work Item's registered verification against the current checkout and recheck with the new receipt. Retain the previous receipt as historical evidence."
        }
    }
}

fn localized_governance_reason(key: &str, language: &str) -> String {
    match (language, key) {
        ("zh", "unmanaged_descendant_closure_unproved") => "验证仅覆盖本工作项登记并管理的进程；未登记的逃逸后代是否退出尚未证明。".into(),
        ("ja", "unmanaged_descendant_closure_unproved") => "検証はこの Work Item が登録・管理したプロセスに限られます。未登録の離脱した子孫プロセスの終了は証明されていません。".into(),
        (_, "unmanaged_descendant_closure_unproved") => "Verification covers only processes registered and managed by this Work Item; exit of unregistered escaped descendants is unproved.".into(),
        ("zh", "wi_process_cleanup_unknown") => "本工作项有未确认回收的进程记录；独立命令没有原监督器的进程句柄，不能凭旧 PID 安全终止或声明清理完成。".into(),
        ("ja", "wi_process_cleanup_unknown") => "この Work Item に回収未確認のプロセス記録があります。独立コマンドには元の Child ハンドルがないため、古い PID だけで終了や清理完了を判断できません。".into(),
        (_, "wi_process_cleanup_unknown") => "This Work Item has unconfirmed process records. A separate command has no original Child handle and cannot safely signal a historical PID or claim cleanup.".into(),
        ("zh", "mac_command_succeeded_cleanup_unknown") => "命令已观察到成功退出；受管理进程的回收未确认，工作项仍待正式验证。".into(),
        ("ja", "mac_command_succeeded_cleanup_unknown") => "コマンドの正常終了を確認しました。管理対象プロセスの回収は未確認で、Work Item は正式な検証待ちです。".into(),
        (_, "mac_command_succeeded_cleanup_unknown") => "The command exited successfully; managed-process reaping is unconfirmed, so the Work Item awaits formal verification.".into(),
        ("zh", "mac_command_failed_cleanup_unknown") => "命令已观察到失败；受管理进程的回收也未确认，工作项仍待正式验证。".into(),
        ("ja", "mac_command_failed_cleanup_unknown") => "コマンドの失敗を確認しました。管理対象プロセスの回収も未確認で、Work Item は正式な検証待ちです。".into(),
        (_, "mac_command_failed_cleanup_unknown") => "The command failed; managed-process reaping is also unconfirmed, so the Work Item awaits formal verification.".into(),
        ("zh", "mac_command_result_unknown_cleanup_unknown") => "命令结果与受管理进程回收均无法确认，工作项仍待正式验证。".into(),
        ("ja", "mac_command_result_unknown_cleanup_unknown") => "コマンドの結果と管理対象プロセスの回収を確認できず、Work Item は正式な検証待ちです。".into(),
        (_, "mac_command_result_unknown_cleanup_unknown") => "The command result and managed-process reaping are unconfirmed; the Work Item awaits formal verification.".into(),
        ("zh", "verification_failed") => "验证执行失败；当前结果已停止。".into(),
        ("ja", "verification_failed") => "検証の実行に失敗したため、現在の結果は停止しています。".into(),
        (_, "verification_failed") => "Verification execution failed; the current result is stopped.".into(),
        ("zh", "evidence_invalid") => "验证证据无效；当前结果已停止。".into(),
        ("ja", "evidence_invalid") => "検証 evidence が無効なため、現在の結果は停止しています。".into(),
        (_, "evidence_invalid") => "Verification evidence is invalid; the current result is stopped.".into(),
        ("zh", "evidence_identity_mismatch") => "验证证据身份与当前 Work Item 或 repository 不匹配；当前结果已停止。".into(),
        ("ja", "evidence_identity_mismatch") => "検証 evidence の identity が現在の Work Item または repository と一致せず、結果は停止しています。".into(),
        (_, "evidence_identity_mismatch") => "Verification evidence identity does not match the current Work Item or repository; the result is stopped.".into(),
        ("zh", "evidence_expired") => "验证证据相对于当前 repository 快照已过期；不能宣称当前结果。".into(),
        ("ja", "evidence_expired") => "検証 evidence は現在の repository snapshot に対して期限切れで、current result は主張できません。".into(),
        (_, "evidence_expired") => "Verification evidence is expired for the current repository snapshot; a current result cannot be claimed.".into(),
        ("zh", "verification_evidence_missing") => "验证证据缺失；当前结果尚未准备好。".into(),
        ("ja", "verification_evidence_missing") => "検証 evidence が欠落しており、現在の結果は準備できていません。".into(),
        (_, "verification_evidence_missing") => "Verification evidence is missing; the current result is not ready.".into(),
        ("zh", "verification_evidence_unknown") => "验证证据状态未知；在检查证据前不能继续。".into(),
        ("ja", "verification_evidence_unknown") => "検証 evidence の状態が不明で、evidence を確認するまで続行できません。".into(),
        (_, "verification_evidence_unknown") => "Verification evidence state is unknown; inspect the evidence before proceeding.".into(),
        ("zh", "acceptance_evidence_insufficient") => "验证可以通过，但验收证据不足；这不是验证证据无效。".into(),
        ("ja", "acceptance_evidence_insufficient") => "検証は通過できますが、受入れ evidence が不足しています。検証 evidence が無効という意味ではありません。".into(),
        (_, "acceptance_evidence_insufficient") => "Verification may have passed, but acceptance evidence is insufficient; this does not mean verification evidence is invalid.".into(),
        ("zh", "intent_alignment_insufficient") => "验证可以通过，但意图对齐证据不足；这不是验证证据无效。".into(),
        ("ja", "intent_alignment_insufficient") => "検証は通過できますが、intent alignment evidence が不足しています。検証 evidence が無効という意味ではありません。".into(),
        (_, "intent_alignment_insufficient") => "Verification may have passed, but intent-alignment evidence is insufficient; this does not mean verification evidence is invalid.".into(),
        ("zh", "scenario_coverage_insufficient") => "场景覆盖证据不足；当前治理条件未完成。".into(),
        ("ja", "scenario_coverage_insufficient") => "シナリオ coverage evidence が不足しており、現在の governance 条件は未完了です。".into(),
        (_, "scenario_coverage_insufficient") => "Scenario-coverage evidence is insufficient; the current governance condition is incomplete.".into(),
        ("zh", "final_dimensions_insufficient") => "最终维度证据不足；当前治理条件未完成。".into(),
        ("ja", "final_dimensions_insufficient") => "最終 dimension evidence が不足しており、現在の governance 条件は未完了です。".into(),
        (_, "final_dimensions_insufficient") => "Final-dimension evidence is insufficient; the current governance condition is incomplete.".into(),
        ("zh", "authorization_insufficient") => "适用授权不足或不可确认；验证状态不是授权。".into(),
        ("ja", "authorization_insufficient") => "適用可能な権限が不足または確認できません。検証状態は権限ではありません。".into(),
        (_, "authorization_insufficient") => "Applicable authorization is insufficient or unconfirmed; verification status is not authorization.".into(),
        ("zh", "scope_out_of_range") => "请求超出已声明范围；必须停止并重新检查范围。".into(),
        ("ja", "scope_out_of_range") => "要求が宣言された scope の範囲外で、停止して scope を再確認する必要があります。".into(),
        (_, "scope_out_of_range") => "The request is outside the declared scope; stop and recheck scope.".into(),
        ("zh", "governance_reason_unknown") => "治理阻断原因未知；先检查具体证据和 Runtime 状态，不猜测。".into(),
        ("ja", "governance_reason_unknown") => "governance の停止理由は不明です。推測せず、具体的な evidence と Runtime 状態を確認してください。".into(),
        (_, "governance_reason_unknown") => "The governance stop reason is unknown; inspect concrete evidence and Runtime state instead of guessing.".into(),
        ("zh", "outcome_report_invalid") => "Outcome 报告证据无效或损坏；必须先检查记录。".into(),
        ("ja", "outcome_report_invalid") => "Outcome report evidence が無効または破損しており、先に記録を確認する必要があります。".into(),
        (_, "outcome_report_invalid") => "Outcome report evidence is invalid or corrupt; inspect the record first.".into(),
        ("zh", "preflight_failed") => "preflight 失败；当前治理条件未满足。".into(),
        ("ja", "preflight_failed") => "preflight が失敗し、現在の governance 条件を満たしていません。".into(),
        (_, "preflight_failed") => "Preflight failed; the current governance condition is not satisfied.".into(),
        ("zh", "governance_failed") => "治理检查失败；当前结果已停止。".into(),
        ("ja", "governance_failed") => "governance check が失敗し、現在の結果は停止しています。".into(),
        (_, "governance_failed") => "Governance checks failed; the current result is stopped.".into(),
        ("zh", "lifecycle_failed") => "生命周期门槛失败；当前 Work Item 仍可恢复但未完成。".into(),
        ("ja", "lifecycle_failed") => "ライフサイクル gate が失敗しました。Work Item は復旧可能ですが未完了です。".into(),
        (_, "lifecycle_failed") => "A lifecycle gate failed; the Work Item remains recoverable but is not complete.".into(),
        ("zh", _) => format!("治理原因：{key}。"),
        ("ja", _) => format!("governance 理由：{key}。"),
        (_, _) => format!("Governance reason: {key}."),
    }
}

fn localized_governance_next_action(key: &str, language: &str) -> String {
    match (language, key) {
        ("zh", "acceptance_evidence_insufficient") => "补齐验收证据映射并重新运行对应检查；不需要仅因该缺口重做已通过的验证。".into(),
        ("ja", "acceptance_evidence_insufficient") => "受入れ evidence の mapping と対応する check を補い、検証済みの検査だけを理由なくやり直さず再評価します。".into(),
        (_, "acceptance_evidence_insufficient") => "Complete the acceptance-evidence mapping and rerun its checks; do not redo already-passed verification solely for this gap.".into(),
        ("zh", "intent_alignment_insufficient") => "补齐意图对齐证据并重新评估；不要把验证通过解释成意图已对齐。".into(),
        ("ja", "intent_alignment_insufficient") => "intent alignment evidence を補って再評価し、検証通過を intent alignment 済みとは解釈しません。".into(),
        (_, "intent_alignment_insufficient") => "Complete intent-alignment evidence and reassess; do not treat verification pass as intent alignment.".into(),
        ("zh", "scenario_coverage_insufficient") => "完成缺失场景检查并记录证据，然后重新评估治理条件。".into(),
        ("ja", "scenario_coverage_insufficient") => "不足しているシナリオ check を実行して evidence を記録し、governance 条件を再評価します。".into(),
        (_, "scenario_coverage_insufficient") => "Run the missing scenario checks, record their evidence, and reassess governance.".into(),
        ("zh", "final_dimensions_insufficient") => "补齐最终维度证据并重新评估，不从验证状态推导缺失决定。".into(),
        ("ja", "final_dimensions_insufficient") => "最終 dimension evidence を補って再評価し、検証状態から不足している判断を推論しません。".into(),
        (_, "final_dimensions_insufficient") => "Complete final-dimension evidence and reassess; do not infer the missing decision from verification status.".into(),
        ("zh", "scope_out_of_range") => "停止并让人检查或修订声明范围；没有新的范围授权前不要继续。".into(),
        ("ja", "scope_out_of_range") => "停止し、人間に宣言された scope の確認または修正を依頼します。新しい scope 権限なしに続行しません。".into(),
        (_, "scope_out_of_range") => "Stop and have the declared scope checked or amended; do not proceed without new scope authority.".into(),
        ("zh", "authorization_insufficient") => "检查适用授权及其新鲜度；在有效授权被确认前不要继续。".into(),
        ("ja", "authorization_insufficient") => "適用権限と freshness を確認し、有効な権限が確認されるまで続行しません。".into(),
        (_, "authorization_insufficient") => "Check applicable authorization and freshness; do not proceed until valid authorization is confirmed.".into(),
        _ => localized_governance_reason(key, language),
    }
}

fn localized_finalization_status(projection: &FinalizationProjection, language: &str) -> String {
    let disposition = projection
        .disposition
        .as_deref()
        .map(|value| format!(" ({value})"))
        .unwrap_or_default();
    match (language, projection.state.as_str()) {
        ("zh", "verified") => format!("provider finalization 已验证{disposition}；仍须遵守 Runtime 的 close 条件。"),
        ("ja", "verified") => format!("provider finalization は検証済みです{disposition}。Runtime の close 条件には引き続き従います。"),
        (_, "verified") => format!("Provider finalization is verified{disposition}; Runtime close conditions still apply."),
        ("zh", "receipt_missing") => "provider finalization receipt 缺失；资源事实未知，先重新观察并记录 receipt，不要重复删除。".into(),
        ("ja", "receipt_missing") => "provider finalization receipt が欠落しています。resource facts を再観測して receipt を記録し、削除を繰り返しません。".into(),
        (_, "receipt_missing") => "The provider finalization receipt is missing; re-observe resources and record the receipt, without repeating deletion.".into(),
        ("zh", "record_corrupt") => "provider finalization 记录损坏或无效；先检查并修复绑定证据，不执行未经支持的清理。".into(),
        ("ja", "record_corrupt") => "provider finalization 記録が破損または無効です。先に binding evidence を確認・修復し、未対応の cleanup は実行しません。".into(),
        (_, "record_corrupt") => "The provider finalization record is corrupt or invalid; inspect and repair its bindings before any unsupported cleanup.".into(),
        ("zh", "identity_mismatch") => "provider finalization 身份不匹配；先核对绑定并按恢复规则处理。".into(),
        ("ja", "identity_mismatch") => "provider finalization の identity が不一致です。binding を確認し、復旧ルールに従って処理します。".into(),
        (_, "identity_mismatch") => "Provider finalization identity mismatches; check the binding and follow the recovery rules.".into(),
        ("zh", "cleanup_pending") => "清理后置条件未满足；先重新观察资源，再根据有效计划决定清理。".into(),
        ("ja", "cleanup_pending") => "cleanup の事後条件を満たしていません。resource を再観測し、有効な plan に従って判断します。".into(),
        (_, "cleanup_pending") => "Cleanup postconditions are not satisfied; re-observe resources and act only under a valid plan.".into(),
        ("zh", "not_required") => "当前 Contract 未声明 provider finalization；继续遵守生命周期和人工决定门槛。".into(),
        ("ja", "not_required") => "現在の Contract は provider finalization を宣言していません。ライフサイクルと人間の判断 gate には従います。".into(),
        (_, "not_required") => "The current Contract does not declare provider finalization; lifecycle and human-decision gates still apply.".into(),
        ("zh", _) => format!("provider finalization 状态未知（{}）；先检查恢复条件，不猜测。", projection.state),
        ("ja", _) => format!("provider finalization の状態は不明です（{}）。推測せず復旧条件を確認します。", projection.state),
        (_, _) => format!("Provider finalization state is unknown ({}); inspect recovery conditions instead of guessing.", projection.state),
    }
}

fn localized_finalization_action(projection: &FinalizationProjection, language: &str) -> String {
    let action = projection.next_action.as_ref().map(|next| next.id);
    let state = projection
        .observation_state
        .unwrap_or(FinalizationObservationState::Unknown);
    match (language, action, state) {
        ("zh", Some(FinalizationActionId::PreserveHistoricalEvidence), _)
        | ("zh", _, FinalizationObservationState::VerifiedRetained) => "receipt 确认资源按计划保留；不要删除，记录或检查 Runtime 允许的 close 决定。".into(),
        ("ja", Some(FinalizationActionId::PreserveHistoricalEvidence), _)
        | ("ja", _, FinalizationObservationState::VerifiedRetained) => "receipt は plan に従う resource 保持を確認しています。削除せず、Runtime が許可する close 判断を記録または確認します。".into(),
        (_, Some(FinalizationActionId::PreserveHistoricalEvidence), _)
        | (_, _, FinalizationObservationState::VerifiedRetained) => "The receipt confirms resources are retained by plan; do not delete them, and record or check the Runtime-permitted close decision.".into(),
        ("zh", Some(FinalizationActionId::RecordCloseDecision), FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned)
        | ("zh", _, FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned) => "finalization 已验证；仅记录必需的人工 close 决定，不能把该建议当作授权。".into(),
        ("ja", Some(FinalizationActionId::RecordCloseDecision), FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned)
        | ("ja", _, FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned) => "finalization は検証済みです。必要な人間の close 判断だけを記録し、この案を権限として扱いません。".into(),
        (_, Some(FinalizationActionId::RecordCloseDecision), FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned)
        | (_, _, FinalizationObservationState::VerifiedDeleted | FinalizationObservationState::VerifiedAbandoned) => "Finalization is verified; record only the required human close decision, and do not treat this suggestion as authorization.".into(),
        ("zh", Some(FinalizationActionId::RecordFinalizationReceipt), _) => "先观察精确分支和工作树资源，再使用绑定路径的 work-item finalize 命令记录 receipt；不要再次删除，完成前不要 close。".into(),
        ("ja", Some(FinalizationActionId::RecordFinalizationReceipt), _) => "正確な branch と worktree resource を再観測し、binding 済みの work-item finalize コマンドで receipt を記録します。削除を繰り返さず、完了前に close しません。".into(),
        (_, Some(FinalizationActionId::RecordFinalizationReceipt), _) => "Re-observe the exact branch and worktree resources, then use the bound work-item finalize command to record the receipt; do not delete again or close before it is complete.".into(),
        ("zh", Some(FinalizationActionId::InspectRecoveryConditions), _) => "核对 receipt、Contract、Work Item 和 repository 绑定，再按 Runtime 恢复入口处理。".into(),
        ("ja", Some(FinalizationActionId::InspectRecoveryConditions), _) => "receipt、Contract、Work Item、repository の binding を確認し、Runtime の復旧入口に従います。".into(),
        (_, Some(FinalizationActionId::InspectRecoveryConditions), _) => "Check the receipt, Contract, Work Item, and repository bindings, then use the Runtime recovery entry point.".into(),
        ("zh", Some(FinalizationActionId::VerifyFinalizationReceipt), _) => "重新观察资源和清理后置条件；只有有效计划确认未清理时才执行精确清理。".into(),
        ("ja", Some(FinalizationActionId::VerifyFinalizationReceipt), _) => "resource と cleanup の事後条件を再観測します。有効な plan が未 cleanup を確認した場合だけ正確な cleanup を実行します。".into(),
        (_, Some(FinalizationActionId::VerifyFinalizationReceipt), _) => "Re-observe resources and cleanup postconditions; clean only when a valid plan confirms cleanup is still required.".into(),
        ("zh", Some(FinalizationActionId::RecordCloseDecision), _) => "审阅当前生命周期状态并记录必需的人工作业；验证状态不扩大为授权。".into(),
        ("ja", Some(FinalizationActionId::RecordCloseDecision), _) => "現在のライフサイクル状態を確認して必要な人間の判断を記録します。検証状態を権限に拡張しません。".into(),
        (_, Some(FinalizationActionId::RecordCloseDecision), _) => "Review the current lifecycle state and record any required human decision; verification status is not authorization.".into(),
        ("zh", _, _) => "先检查恢复证据和资源观察；原因不明时保持停止，不执行删除。".into(),
        ("ja", _, _) => "まず復旧 evidence と resource observation を確認します。理由が不明な場合は停止し、削除しません。".into(),
        (_, _, _) => "Inspect recovery evidence and resource observations first; when the reason is unknown, stop and do not delete.".into(),
    }
}

fn render_full_outcome(input: &OutcomeRenderInput, language: &str) -> String {
    let outcome = &input.outcome;
    let language = match language {
        "zh" | "ja" => language,
        _ => "en",
    };
    let historical_kind = outcome.historical_status.as_deref();
    let historical = historical_kind.is_some();
    let superseded = historical_kind == Some("superseded");
    let (marker, status) = if superseded {
        match language {
            "zh" => ("🟡", "历史已替代"),
            "ja" => ("🟡", "履歴として置換済み"),
            _ => ("🟡", "Superseded historical item"),
        }
    } else {
        outcome_status(&outcome.state, outcome.decision_state.as_ref(), language)
    };
    let report = &outcome.human_benefit_report;
    let task_report = outcome.task_outcome_report.as_ref();
    let not_recorded = match language {
        "zh" => "未记录",
        "ja" => "未記録",
        _ => "Not recorded",
    };
    let status_labels = match language {
        "zh" => ("验证状态", "生命周期状态", "人工决定状态", "治理信号"),
        "ja" => (
            "検証状態",
            "ライフサイクル状態",
            "人間の判断状態",
            "ガバナンスシグナル",
        ),
        _ => (
            "Verification",
            "Lifecycle",
            "Human decision",
            "Governance signal",
        ),
    };
    let (
        title,
        completed,
        problems,
        stops,
        resolved,
        avoided,
        remaining,
        unknowns,
        decisions,
        verification,
        impact,
        next_action,
        evidence,
    ) = match language {
        "zh" => (
            "结果",
            "已完成",
            "发现的问题",
            "触发的停止",
            "已解决的问题",
            "避免的风险",
            "剩余风险",
            "未知项",
            "人工决定",
            "验证",
            "影响",
            "下一步",
            "证据",
        ),
        "ja" => (
            "結果",
            "完了したこと",
            "発見された問題",
            "発動した停止",
            "解決した問題",
            "回避したリスク",
            "残存リスク",
            "不明点",
            "人間の判断",
            "検証",
            "影響",
            "次のアクション",
            "証拠",
        ),
        _ => (
            "Task Result",
            "What was completed",
            "Problems found",
            "Stops triggered",
            "Problems resolved",
            "Risks avoided",
            "Remaining risks",
            "Unknowns",
            "Human decisions",
            "Verification",
            "Impact",
            "Next action",
            "Evidence",
        ),
    };
    let not_ready = localized_not_ready_status(outcome, &input.reason_keys, language);
    let no_benefit = match language {
        "zh" => "用户可见收益尚未声明。",
        "ja" => "ユーザー向けの効果はまだ宣言されていません。",
        _ => "User-visible benefit has not been declared.",
    };
    let contract_language = match language {
        "zh" => "验收标准（Contract 原文） / Acceptance criteria (Contract language)",
        "ja" => "受入れ基準（Contract 原文） / Acceptance criteria (Contract language)",
        _ => "Acceptance criteria (Contract language)",
    };
    let lifecycle = localized_lifecycle_status(input.lifecycle_status.clone(), language);
    let human_decision_status = localized_human_decision_status(&input.human_decision, language);
    let governance_signal = localized_governance_signal(outcome.decision_state.as_ref(), language);
    let mut next = (if historical {
        if superseded {
            match language {
                "zh" => {
                    "保留原始历史证据；后续工作由 successor Work Item 负责，不要重新解释为当前失败。"
                }
                "ja" => {
                    "元の履歴 evidence を保持し、後続作業は successor Work Item で行います。現在の失敗とは解釈しません。"
                }
                _ => {
                    "Preserve the historical evidence; the successor owns follow-up work, and this is not a current failure."
                }
            }
        } else {
            match language {
                "zh" => {
                    "保留历史证据；如需当前结果，再用当前 Runtime 重新验证，不要将其解释为当前失败。"
                }
                "ja" => {
                    "履歴 evidence を保持し、current result が必要な場合だけ現在の Runtime で再検証してください。現在の失敗とは解釈しません。"
                }
                _ => {
                    "Preserve the historical evidence; reverify with the current Runtime only when a current result is needed, and do not treat it as a current failure."
                }
            }
        }
    } else if input.reason_keys.iter().any(|key| key == "evidence_expired") {
        stale_verification_next_action(language)
    } else {
        match (language, &outcome.state) {
            ("zh", OutcomeState::Verified) => {
                "审阅证据后再决定是否继续；🟢 不代表已授权合并或发布。"
            }
            ("zh", _) if outcome.decision_state == Some(DecisionState::Red) => {
                "修复无效证据并重新验证；在此之前保持停止。"
            }
            ("zh", _) => "补齐缺失证据并重新验证；在此之前保持停止。",
            ("ja", OutcomeState::Verified)
                if outcome.decision_state != Some(DecisionState::Red) =>
            {
                "証拠を確認してから続行を判断してください。🟢 はマージやリリースの承認ではありません。"
            }
            ("ja", _) if outcome.decision_state == Some(DecisionState::Red) => {
                "無効な evidence を修復して再検証してください。それまでは停止します。"
            }
            ("ja", _) => {
                "不足している証拠を補い、再検証してください。それまでは停止状態を維持します。"
            }
            (_, OutcomeState::Verified) if outcome.decision_state != Some(DecisionState::Red) => {
                "Review the evidence before deciding whether to proceed; 🟢 does not authorize merge or release."
            }
            (_, _) if outcome.decision_state == Some(DecisionState::Red) => {
                "Repair the invalid evidence and verify again; remain stopped until then."
            }
            (_, _) => "Repair the missing evidence and verify again; remain stopped until then.",
        }
    }).to_string();
    if let Some(key) = input.reason_keys.iter().find(|key| {
        matches!(
            key.as_str(),
            "acceptance_evidence_insufficient"
                | "intent_alignment_insufficient"
                | "scenario_coverage_insufficient"
                | "final_dimensions_insufficient"
                | "scope_out_of_range"
                | "authorization_insufficient"
        )
    }) {
        next = localized_governance_next_action(key, language);
    }
    if input.archived_unclosed {
        if matches!(
            input.finalization.state.as_str(),
            "not_observed" | "not_required"
        ) {
            next = match language {
                "zh" => "审阅归档证据后记录明确的人工 close 决定；完成 close 前不得开始下一个 Work Item。",
                "ja" => "アーカイブ evidence を確認して明示的な人間の close 判断を記録してください。close 完了前に次の Work Item を開始しないでください。",
                _ => "Review the archive evidence and record the explicit human close decision; do not start another Work Item until close is complete.",
            }
            .into();
        } else {
            next = localized_finalization_action(&input.finalization, language);
        }
    }
    let failed_gate = if historical {
        None
    } else {
        outcome
            .failed_gate
            .as_deref()
            .or_else(|| task_report.and_then(|report| report.failed_gate.as_deref()))
    };
    let recovery_label = match language {
        "zh" => "失败 gate",
        "ja" => "失敗した gate",
        _ => "Failed gate",
    };
    let recovery_action_label = match language {
        "zh" => "恢复条件",
        "ja" => "復旧条件",
        _ => "Recovery condition",
    };
    let failed_gate_item = failed_gate.map(|gate| format!("{recovery_label}: {gate}"));
    let recovery_action = failed_gate.map(|gate| localized_recovery_action(gate, language));
    let mut unknowns_all = outcome.unknowns.clone();
    unknowns_all.extend(report.unknowns.iter().cloned());
    unknowns_all.sort();
    unknowns_all.dedup();
    let mut remaining_risks = Vec::new();
    if let Some(task_report) = task_report {
        remaining_risks.extend(calibrated_risk_claims(
            &task_report.sections.risks,
            language,
        ));
        remaining_risks.extend(calibrated_risk_claims(
            &task_report.sections.warnings,
            language,
        ));
        remaining_risks.extend(calibrated_risk_claims(
            &task_report.sections.residual_risks,
            language,
        ));
        remaining_risks.extend(
            task_report
                .sections
                .limitations
                .iter()
                .map(|claim| format_claim(claim, language, "limitation")),
        );
    }
    if remaining_risks.is_empty() {
        remaining_risks.push(localized_risk_absence(task_report, language));
    }
    remaining_risks.sort();
    remaining_risks.dedup();
    let mut problems_found = task_report
        .map(|report| claim_texts(&report.sections.findings))
        .unwrap_or_default();
    if !historical {
        problems_found.extend(
            input
                .reason_keys
                .iter()
                .map(|key| localized_governance_reason(key, language)),
        );
    } else if matches!(
        outcome.state,
        OutcomeState::NotReady | OutcomeState::Unknown
    ) {
        problems_found.push(not_ready.to_string());
    }
    if let Some(item) = failed_gate_item.as_ref() {
        problems_found.push(item.clone());
    }
    let finalization_relevant =
        input.archived_unclosed || input.finalization.state.as_str() != "not_observed";
    if finalization_relevant {
        problems_found.push(localized_finalization_status(&input.finalization, language));
    }
    let acceptance_results = human_acceptance_results(&outcome.acceptance_results);
    let localized_summary = if historical {
        if superseded {
            match language {
                "zh" => {
                    "该 Work Item 已作为历史 predecessor 被显式替代；原始证据未被重写，也未按当前 Runtime 重验证。"
                }
                "ja" => {
                    "この Work Item は履歴 predecessor として明示的に置換されました。元の evidence は書き換えず、現在の Runtime では再検証していません。"
                }
                _ => {
                    "This Work Item was explicitly superseded as a historical predecessor; original evidence was not rewritten or revalidated under the current Runtime."
                }
            }
        } else {
            match language {
                "zh" => "历史验证证据未按当前 Runtime 重新验证；这不是当前失败。",
                "ja" => {
                    "履歴の検証 evidence は現在の Runtime で再検証されていません。現在の失敗ではありません。"
                }
                _ => {
                    "Historical verification evidence was not revalidated under the current Runtime; this is not a current failure."
                }
            }
        }
    } else {
        localized_outcome_summary(&outcome.state, outcome.decision_state.as_ref(), language)
    };
    let mut completed_items = vec![localized_summary.to_string()];
    if let Some(report) = task_report {
        completed_items.extend(claim_texts(&report.sections.delivered_changes));
        if let Some(release) = report.release.as_ref() {
            completed_items.push(localized_release_projection(release, language));
        }
    }
    if let Some(cleanup) = input.finalization.cleanup.as_ref() {
        completed_items.extend(localized_cleanup_items(
            cleanup,
            &input.finalization,
            language,
        ));
    }
    if completed_items.len() == 1 && !acceptance_results.is_empty() {
        completed_items.push(contract_language.to_string());
        completed_items.extend(acceptance_results.clone());
    }
    if !acceptance_results.is_empty()
        && !completed_items.iter().any(|item| item == contract_language)
    {
        completed_items.push(contract_language.to_string());
    }
    let impact_items = if report.user_visible_changes.is_empty() && report.affected_users.is_empty()
    {
        vec![no_benefit.to_string()]
    } else {
        report
            .user_visible_changes
            .iter()
            .chain(report.affected_users.iter())
            .cloned()
            .collect()
    };
    let verification_items = if outcome.evidence_refs.is_empty() {
        vec![status.to_string()]
    } else {
        outcome
            .evidence_refs
            .iter()
            .map(|reference| format!("{status}: {reference}"))
            .collect()
    };
    let decision_items = match &input.human_decision {
        HumanDecisionProjection::Missing => vec![human_decision_status.clone()],
        HumanDecisionProjection::Valid {
            decision,
            assurance,
        } => {
            vec![render_human_decision(
                decision,
                assurance.as_deref(),
                language,
                not_recorded,
            )]
        }
        HumanDecisionProjection::Invalid(reason) => {
            let label = match language {
                "zh" => "未知：结构化人工决定记录无效",
                "ja" => "不明：構造化された人間の判断記録が無効です",
                _ => "Unknown: structured human decision record is invalid",
            };
            vec![format!("{label} ({reason})")]
        }
    };
    let mut stop_items = task_report
        .map(|report| claim_texts(&report.sections.forced_stops))
        .unwrap_or_default();
    if historical {
        stop_items.clear();
    } else if stop_items.is_empty() && !input.reason_keys.is_empty() {
        stop_items = input
            .reason_keys
            .iter()
            .map(|key| localized_governance_reason(key, language))
            .collect();
    } else if matches!(
        outcome.state,
        OutcomeState::NotReady | OutcomeState::Unknown
    ) {
        stop_items = vec![not_ready.to_string()];
    }
    if let Some(action) = recovery_action.as_ref() {
        stop_items.push(format!("{recovery_action_label}: {action}"));
    }
    if finalization_relevant {
        stop_items.push(format!(
            "{recovery_action_label}: {}",
            localized_finalization_action(&input.finalization, language)
        ));
    }
    let resolved_items = task_report
        .map(|report| claim_texts(&report.sections.resolutions))
        .unwrap_or_default();
    let avoided_items = task_report
        .map(|report| claim_texts(&report.sections.avoided_impact))
        .unwrap_or_default();
    let header = format!(
        "Outcome: {marker} {status} — {}\n{title}\n- {}: {}\n- {}: {}\n- {}: {}\n- {}: {}",
        outcome.work_item_id,
        status_labels.0,
        status,
        status_labels.1,
        lifecycle,
        status_labels.2,
        human_decision_status,
        status_labels.3,
        governance_signal,
    );
    let usage_heading = match language {
        "zh" => "用量",
        "ja" => "使用量",
        _ => "Usage",
    };
    let usage_section = format!(
        "\n\n{usage_heading}\n{}",
        bullet_lines(
            &localized_report_usage_items(task_report, language),
            not_recorded
        )
    );
    append_delivery_continuity(
        format!(
            "{header}\n\n{completed}\n{}\n\n{problems}\n{}\n\n{stops}\n{}\n\n{resolved}\n{}\n\n{avoided}\n{}\n\n{remaining}\n{}\n\n{unknowns}\n{}\n\n{decisions}\n{}\n\n{verification}\n{}{usage_section}\n\n{impact}\n{}\n\n{next_action}\n- {next}\n\n{evidence}\n{}",
            bullet_lines(&completed_items, not_recorded),
            bullet_lines(&problems_found, not_recorded),
            bullet_lines(&stop_items, not_recorded),
            bullet_lines(&resolved_items, not_recorded),
            bullet_lines(&avoided_items, not_recorded),
            bullet_lines(&remaining_risks, not_recorded),
            bullet_lines(&unknowns_all, not_recorded),
            bullet_lines(&decision_items, not_recorded),
            bullet_lines(&verification_items, not_recorded),
            bullet_lines(&impact_items, not_recorded),
            bullet_lines(&outcome.evidence_refs, not_recorded),
        ),
        input.delivery_continuity.as_ref(),
        language,
    )
}

fn localized_cleanup_items(
    cleanup: &OutcomeFinalizationCleanupProjection,
    finalization: &FinalizationProjection,
    language: &str,
) -> Vec<String> {
    let (heading, deleted, retained, unknown, reason, evidence, action, state) = match language {
        "zh" => (
            "清理结果",
            "已删除",
            "保留",
            "未知",
            "receipt 绑定原因",
            "证据",
            "下一步动作",
            "状态",
        ),
        "ja" => (
            "クリーンアップ結果",
            "削除済み",
            "保持",
            "不明",
            "receipt に紐づく理由",
            "Evidence",
            "次のアクション",
            "状態",
        ),
        _ => (
            "Cleanup result",
            "Deleted",
            "Retained",
            "Unknown",
            "Receipt-bound reason",
            "Evidence",
            "Next action",
            "State",
        ),
    };
    let mut items = vec![format!(
        "{heading}: {deleted} {}, {retained} {}, {unknown} {}",
        cleanup.deleted_count, cleanup.retained_count, cleanup.unknown_count
    )];
    items.extend(cleanup.resources.iter().map(|resource| {
        format!(
            "{}: {} = {} ({}: {}; {})",
            cleanup_disposition_label(resource.disposition, language),
            resource.kind,
            resource.identity,
            state,
            resource.state,
            cleanup_disposition_name(resource.disposition),
        )
    }));
    items.push(format!("{reason}: {}", cleanup.reason));
    if !cleanup.evidence_refs.is_empty() {
        items.push(format!("{evidence}: {}", cleanup.evidence_refs.join(", ")));
    }
    if let Some(next_action) = finalization.next_action.as_ref() {
        let mut action_text = format!(
            "{action}: {} — {}",
            finalization_action_id_name(next_action.id),
            localized_finalization_action(finalization, language),
        );
        if let Some(argv) = next_action.argv.as_ref() {
            action_text.push_str(&format!("; command: {}", argv.join(" ")));
        }
        items.push(action_text);
    }
    items
}

fn cleanup_disposition_name(disposition: OutcomeFinalizationResourceDisposition) -> &'static str {
    match disposition {
        OutcomeFinalizationResourceDisposition::Deleted => "deleted",
        OutcomeFinalizationResourceDisposition::Retained => "retained",
        OutcomeFinalizationResourceDisposition::Unknown => "unknown",
    }
}

fn cleanup_disposition_label(
    disposition: OutcomeFinalizationResourceDisposition,
    language: &str,
) -> &'static str {
    match (language, disposition) {
        ("zh", OutcomeFinalizationResourceDisposition::Deleted) => "已删除",
        ("zh", OutcomeFinalizationResourceDisposition::Retained) => "保留",
        ("zh", OutcomeFinalizationResourceDisposition::Unknown) => "未知",
        ("ja", OutcomeFinalizationResourceDisposition::Deleted) => "削除済み",
        ("ja", OutcomeFinalizationResourceDisposition::Retained) => "保持",
        ("ja", OutcomeFinalizationResourceDisposition::Unknown) => "不明",
        (_, OutcomeFinalizationResourceDisposition::Deleted) => "Deleted",
        (_, OutcomeFinalizationResourceDisposition::Retained) => "Retained",
        (_, OutcomeFinalizationResourceDisposition::Unknown) => "Unknown",
    }
}

fn finalization_action_id_name(action: FinalizationActionId) -> &'static str {
    match action {
        FinalizationActionId::InspectCurrentObservation => "inspect_current_observation",
        FinalizationActionId::RecordFinalizationReceipt => "record_finalization_receipt",
        FinalizationActionId::VerifyFinalizationReceipt => "verify_finalization_receipt",
        FinalizationActionId::InspectRecoveryConditions => "inspect_recovery_conditions",
        FinalizationActionId::RecordHistoricalRecovery => "record_historical_recovery",
        FinalizationActionId::CleanupExternalResource => "cleanup_external_resource",
        FinalizationActionId::RecordCloseDecision => "record_close_decision",
        FinalizationActionId::PreserveHistoricalEvidence => "preserve_historical_evidence",
        FinalizationActionId::StopAndPreserveEvidence => "stop_and_preserve_evidence",
    }
}

fn localized_recovery_action(gate: &str, language: &str) -> String {
    match (language, gate) {
        ("zh", "finish.verification") => {
            "记录当前有效的验证证据，重新 preflight，然后重试 finish。".into()
        }
        ("ja", "finish.verification") => {
            "現在の有効な検証 evidence を記録し、preflight を再実行して finish を再試行します。"
                .into()
        }
        (_, "finish.verification") => {
            "Record valid current verification evidence, rerun preflight, and retry finish.".into()
        }
        ("zh", "finish.preflight") => "记录新的非红色 preflight 结果，然后重试 finish。".into(),
        ("ja", "finish.preflight") => {
            "新しい非 red の preflight 結果を記録してから finish を再試行します。".into()
        }
        (_, "finish.preflight") => {
            "Record a fresh non-red preflight result, then retry finish.".into()
        }
        ("zh", _) => "修复失败的治理条件，完成新的检查后重试 finish。".into(),
        ("ja", _) => {
            "失敗した governance 条件を修正し、新しい check 後に finish を再試行します。".into()
        }
        (_, _) => {
            "Repair the failed governance condition, complete fresh checks, and retry finish."
                .into()
        }
    }
}

fn claim_texts(claims: &[OutcomeClaim]) -> Vec<String> {
    claims
        .iter()
        .filter(|claim| !claim.text.trim().is_empty())
        .map(|claim| {
            if claim.inference {
                format!("Inference: {}", claim.text)
            } else {
                claim.text.clone()
            }
        })
        .collect()
}

fn format_claim(claim: &OutcomeClaim, language: &str, kind: &str) -> String {
    let text = if claim.inference {
        format!("Inference: {}", claim.text)
    } else {
        claim.text.clone()
    };
    if kind == "limitation" {
        match language {
            "zh" => format!("限制：{text}"),
            "ja" => format!("制限：{text}"),
            _ => format!("Limitation: {text}"),
        }
    } else {
        text
    }
}

fn localized_release_projection(projection: &OutcomeReleaseProjection, language: &str) -> String {
    let mut fields = Vec::new();
    let labels = match language {
        "zh" => ("版本", "发布链接", "安装验收", "升级验收", "清理状态"),
        "ja" => (
            "バージョン",
            "リリースリンク",
            "インストール受入れ",
            "アップグレード受入れ",
            "クリーンアップ状態",
        ),
        _ => (
            "Version",
            "Release link",
            "Install acceptance",
            "Upgrade acceptance",
            "Cleanup status",
        ),
    };
    if let Some(value) = projection.version.as_deref() {
        fields.push(format!("{}: {value}", labels.0));
    }
    if let Some(value) = projection.release_link.as_deref() {
        fields.push(format!("{}: {value}", labels.1));
    }
    if let Some(value) = projection.install_acceptance.as_deref() {
        fields.push(format!("{}: {value}", labels.2));
    }
    if let Some(value) = projection.upgrade_acceptance.as_deref() {
        fields.push(format!("{}: {value}", labels.3));
    }
    if let Some(value) = projection.cleanup_status.as_deref() {
        fields.push(format!("{}: {value}", labels.4));
    }
    let evidence = projection.evidence_refs.join(", ");
    if !evidence.is_empty() {
        let evidence_label = match language {
            "zh" => "证据",
            "ja" => "Evidence",
            _ => "Evidence",
        };
        fields.push(format!("{evidence_label}: {evidence}"));
    }
    let heading = match language {
        "zh" => "发布结果",
        "ja" => "リリース結果",
        _ => "Release result",
    };
    format!("{heading}: {}", fields.join("; "))
}

fn calibrated_risk_claims(claims: &[OutcomeClaim], language: &str) -> Vec<String> {
    claims
        .iter()
        .filter(|claim| !claim.text.trim().is_empty())
        .map(|claim| {
            let lower = claim.text.to_ascii_lowercase();
            if lower.contains("test")
                && lower.contains("weak")
                && (lower.contains("no ") || lower.contains("not "))
            {
                let scope = if claim.evidence_refs.is_empty() {
                    match language {
                        "zh" => "引用的检查范围未记录".into(),
                        "ja" => "参照された検査範囲は未記録".into(),
                        _ => "the referenced check scope is not recorded".into(),
                    }
                } else {
                    claim.evidence_refs.join(", ")
                };
                match language {
                    "zh" => format!(
                        "测试弱化扫描：在所引用的检查范围（{scope}）内未触发规则；这不等于证明测试未被弱化。"
                    ),
                    "ja" => format!(
                        "テスト弱化スキャン：参照された検査範囲（{scope}）ではルールは発動していません。テストが弱化されていないことの証明ではありません。"
                    ),
                    _ => format!(
                        "Test-weakening scan: no trigger was recorded for the referenced check scope ({scope}); this does not prove that tests were not weakened."
                    ),
                }
            } else {
                format_claim(claim, language, "risk")
            }
        })
        .collect()
}

fn localized_risk_absence(task_report: Option<&TaskOutcomeReport>, language: &str) -> String {
    if task_report.is_none() {
        return match language {
            "zh" => "风险评估：未记录。".into(),
            "ja" => "リスク評価：未記録。".into(),
            _ => "Risk findings: Not recorded.".into(),
        };
    }
    let has_evidence = task_report.is_some_and(|report| {
        report
            .bindings
            .evidence_refs
            .iter()
            .any(|reference| !reference.trim().is_empty())
    });
    if !has_evidence {
        return match language {
            "zh" => "风险评估：未评估；没有可用的证据范围。".into(),
            "ja" => "リスク評価：未評価。利用可能な evidence 範囲がありません。".into(),
            _ => "Risk findings: Not assessed; no usable evidence scope is recorded.".into(),
        };
    }
    match language {
        "zh" => "风险评估：未记录；现有证据未声明已完成风险检查。".into(),
        "ja" => "リスク評価：未記録。現存する evidence はリスク検査の完了を宣言していません。".into(),
        _ => "Risk findings: Not recorded; the available evidence does not declare that a risk check was completed.".into(),
    }
}

fn bullet_lines(items: &[String], none: &str) -> String {
    if items.is_empty() {
        format!("- {none}")
    } else {
        items
            .iter()
            .map(|item| format!("- {item}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn human_acceptance_results(results: &[String]) -> Vec<String> {
    let mut normalized: Vec<String> = Vec::new();
    for result in results {
        if result.starts_with(char::is_whitespace) && !normalized.is_empty() {
            if let Some(previous) = normalized.last_mut() {
                previous.push_str(result);
            }
        } else {
            normalized.push(result.clone());
        }
    }
    normalized
}

fn outcome_status(
    state: &OutcomeState,
    decision_state: Option<&DecisionState>,
    language: &str,
) -> (&'static str, &'static str) {
    let decision_state = decision_state.unwrap_or(match state {
        OutcomeState::Verified => &DecisionState::Green,
        OutcomeState::Partial | OutcomeState::NotReady | OutcomeState::Unknown => {
            &DecisionState::Yellow
        }
    });
    let marker = match decision_state {
        DecisionState::Green => "🟢",
        DecisionState::Yellow => "🟡",
        DecisionState::Red => "🔴",
    };
    let label = match (language, state) {
        ("zh", OutcomeState::Verified) => "已声明的验证通过",
        ("zh", OutcomeState::Partial) => "部分验证",
        ("zh", OutcomeState::NotReady) => "验证尚未就绪",
        ("zh", OutcomeState::Unknown) => "验证状态未知",
        ("ja", OutcomeState::Verified) => "宣言された検証済み",
        ("ja", OutcomeState::Partial) => "検証は一部のみ",
        ("ja", OutcomeState::NotReady) => "検証未準備",
        ("ja", OutcomeState::Unknown) => "検証状態不明",
        (_, OutcomeState::Verified) => "Declared verification passed",
        (_, OutcomeState::Partial) => "Partial verification",
        (_, OutcomeState::NotReady) => "Verification not ready",
        (_, OutcomeState::Unknown) => "Verification status unknown",
    };
    (marker, label)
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
        .is_some_and(|usage| {
            usage
                .unknown_reasons
                .iter()
                .any(|reason| reason == "frozen_usage_invalid")
        })
}

fn localized_lifecycle_status(status: String, language: &str) -> String {
    match (language, status.as_str()) {
        ("zh", "implementation_active") => "实施中".into(),
        ("zh", "checkpointed") => "已建立检查点".into(),
        ("zh", "finish_ready") => "已具备 finish 条件".into(),
        ("zh", "blocked") => "已阻断".into(),
        ("zh", "archived") => "已归档".into(),
        ("zh", "closed") => "已关闭".into(),
        ("zh", "historical") => "历史记录".into(),
        ("zh", "historical_superseded") => "历史记录（已替代）".into(),
        ("zh", _) => "状态未知".into(),
        ("ja", "implementation_active") => "実装中".into(),
        ("ja", "checkpointed") => "チェックポイント済み".into(),
        ("ja", "finish_ready") => "finish 準備完了".into(),
        ("ja", "blocked") => "ブロック中".into(),
        ("ja", "archived") => "アーカイブ済み".into(),
        ("ja", "closed") => "クローズ済み".into(),
        ("ja", "historical") => "履歴".into(),
        ("ja", "historical_superseded") => "履歴（置換済み）".into(),
        ("ja", _) => "状態不明".into(),
        (_, "implementation_active") => "Implementation active".into(),
        (_, "checkpointed") => "Checkpointed".into(),
        (_, "finish_ready") => "Ready to finish".into(),
        (_, "blocked") => "Blocked".into(),
        (_, "archived") => "Archived".into(),
        (_, "closed") => "Closed".into(),
        (_, "historical") => "Historical".into(),
        (_, "historical_superseded") => "Superseded historical record".into(),
        (_, _) => "Unknown".into(),
    }
}

fn localized_human_decision_status(decision: &HumanDecisionProjection, language: &str) -> String {
    match decision {
        HumanDecisionProjection::Missing => match language {
            "zh" => "未记录".into(),
            "ja" => "未記録".into(),
            _ => "Not recorded".into(),
        },
        HumanDecisionProjection::Valid { decision, .. } => match language {
            "zh" => format!("已记录：{}", decision.decision),
            "ja" => format!("記録済み：{}", decision.decision),
            _ => format!("Recorded: {}", decision.decision),
        },
        HumanDecisionProjection::Invalid(_) => match language {
            "zh" => "未知：结构化人工决定记录无效".into(),
            "ja" => "不明：構造化された人間の判断記録が無効".into(),
            _ => "Unknown: structured human decision record is invalid".into(),
        },
    }
}

fn localized_governance_signal(decision_state: Option<&DecisionState>, language: &str) -> String {
    match (language, decision_state) {
        ("zh", Some(DecisionState::Green)) => "绿色；不是人工批准".into(),
        ("zh", Some(DecisionState::Yellow)) => "黄色；需要关注，不是人工批准".into(),
        ("zh", Some(DecisionState::Red)) => "红色；必须停止，不是人工批准".into(),
        ("zh", None) => "未知".into(),
        ("ja", Some(DecisionState::Green)) => "緑。人間の承認ではありません".into(),
        ("ja", Some(DecisionState::Yellow)) => "黄。人間の承認ではありません".into(),
        ("ja", Some(DecisionState::Red)) => "赤。停止が必要で、人間の承認ではありません".into(),
        ("ja", None) => "不明".into(),
        (_, Some(DecisionState::Green)) => "Green; not a human approval".into(),
        (_, Some(DecisionState::Yellow)) => "Yellow; not a human approval".into(),
        (_, Some(DecisionState::Red)) => "Red; stop required, not a human approval".into(),
        (_, None) => "Unknown".into(),
    }
}

fn localized_outcome_summary(
    state: &OutcomeState,
    _decision_state: Option<&DecisionState>,
    language: &str,
) -> &'static str {
    match (language, state) {
        ("zh", OutcomeState::Verified) => "验证证据有效；用户可见收益尚未声明。",
        ("zh", OutcomeState::NotReady) => "结果尚未准备好；具体治理缺口见下方原因。",
        ("zh", OutcomeState::Partial) => "验证证据部分有效；结果仍需关注。",
        ("zh", OutcomeState::Unknown) => "结果状态未知；当前操作已停止，具体原因见下方。",
        ("ja", OutcomeState::Verified) => {
            "検証 evidence は有効ですが、ユーザー向けの効果はまだ宣言されていません。"
        }
        ("ja", OutcomeState::NotReady) => {
            "結果はまだ準備できていません。具体的な governance の不足は下記の理由を参照してください。"
        }
        ("ja", OutcomeState::Partial) => {
            "検証 evidence は一部有効ですが、結果にはまだ確認が必要です。"
        }
        ("ja", OutcomeState::Unknown) => {
            "結果の状態は不明です。現在の操作は停止し、具体的な理由は下記を参照してください。"
        }
        (_, OutcomeState::Verified) => {
            "Verification evidence is valid; user-visible benefit remains explicitly unknown."
        }
        (_, OutcomeState::NotReady) => {
            "The outcome is not ready; see the reasons below for the specific governance gap."
        }
        (_, OutcomeState::Partial) => {
            "Verification evidence is partially valid; the outcome still needs attention."
        }
        (_, OutcomeState::Unknown) => {
            "The outcome state is unknown; the current operation is stopped and the specific reason is listed below."
        }
    }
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

fn render_human_decision(
    decision: &HumanDecision,
    assurance: Option<&str>,
    language: &str,
    not_recorded: &str,
) -> String {
    let (
        decision_label,
        actor_label,
        authority_label,
        assurance_label,
        reason_label,
        evidence_label,
        policy_label,
        decided_label,
        resume_label,
    ) = match language {
        "zh" => (
            "决定",
            "执行人",
            "授权来源",
            "保证级别",
            "理由",
            "证据引用",
            "策略引用",
            "决定时间",
            "恢复条件",
        ),
        "ja" => (
            "判断",
            "実行者",
            "権限の出所",
            "保証レベル",
            "理由",
            "evidence 参照",
            "policy 参照",
            "判断日時",
            "再開条件",
        ),
        _ => (
            "Decision",
            "Actor",
            "Authority source",
            "Assurance level",
            "Reason",
            "Evidence refs",
            "Policy refs",
            "Decided at",
            "Resume condition",
        ),
    };
    let evidence_refs = if decision.evidence_refs.is_empty() {
        not_recorded.to_string()
    } else {
        decision.evidence_refs.join(", ")
    };
    let policy_refs = if decision.policy_refs.is_empty() {
        not_recorded.to_string()
    } else {
        decision.policy_refs.join(", ")
    };
    let resume_condition = decision.resume_condition.as_deref().unwrap_or(not_recorded);
    let unknown_assurance = match language {
        "zh" => "未知",
        "ja" => "不明",
        _ => "Unknown",
    };
    let assurance = assurance.unwrap_or(unknown_assurance);
    format!(
        "{decision_label}: {}\n  {actor_label}: {}\n  {authority_label}: {}\n  {assurance_label}: {assurance}\n  {reason_label}: {}\n  {evidence_label}: {evidence_refs}\n  {policy_label}: {policy_refs}\n  {decided_label}: {}\n  {resume_label}: {resume_condition}",
        decision.decision,
        decision.actor,
        decision.authority_source,
        decision.reason,
        decision.decided_at,
    )
}

#[cfg(test)]
mod render_tests {
    use super::{
        FinalizationProjection, HumanDecisionProjection, ObservationLedger, OutcomeRenderInput,
        assemble_outcome_render_input_with_hook, finalization_action_projection,
        finalization_action_projection_for_context, register_json_path_references,
        render_human_outcome,
    };
    use crate::{
        WorkItemStartOptions, attach, checkpoint_work_item, preflight_work_item,
        record_verification, start_work_item_with_options,
    };
    use cockpit_core::{DecisionState, Digest};
    use cockpit_protocol::{
        FinalizationActionId, FinalizationActionProjection, FinalizationAuthorization,
        FinalizationObservationState, FinalizationSafety, HumanBenefitReport, HumanDecision,
        OutcomeFinalizationCleanupProjection, OutcomeFinalizationResource,
        OutcomeFinalizationResourceDisposition, OutcomeState, OutcomeV2, RuntimeContext,
    };
    use std::{fs, path::Path, process::Command};

    fn base_outcome() -> OutcomeV2 {
        OutcomeV2 {
            schema_version: 2,
            repository_id: "sha256:aaaa".into(),
            work_item_id: "WI-RENDER-TEST".into(),
            state: OutcomeState::Verified,
            decision_state: Some(DecisionState::Green),
            summary: "verified".into(),
            acceptance_results: vec![],
            unknowns: vec![],
            evidence_refs: vec![".ai/evidence/WI-RENDER-TEST.verification.json".into()],
            human_benefit_report: HumanBenefitReport {
                state: OutcomeState::Verified,
                user_visible_changes: vec![],
                affected_users: vec![],
                unknowns: vec![],
                evidence_refs: vec![],
            },
            task_outcome_report: None,
            failed_gate: None,
            recovery_condition: None,
            recovery_decision: None,
            historical_status: None,
            governance_reasons: Vec::new(),
            finalization: None,
        }
    }

    #[test]
    fn json_scope_globs_are_not_treated_as_file_references() {
        let root = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(root.path().join(".ai/evidence")).expect("create evidence directory");
        fs::write(root.path().join(".ai/evidence/proof.json"), b"proof bytes")
            .expect("write referenced evidence");

        let source = root.path().join(".ai/work-items/active/WI-A.contract.json");
        let value = serde_json::json!({
            "scope": [".ai/**"],
            "evidenceRefs": [".ai/evidence/proof.json"]
        });
        let mut ledger = ObservationLedger::new(root.path());
        register_json_path_references(&mut ledger, root.path(), &value, &source)
            .expect("register concrete file references without treating scope globs as paths");

        assert_eq!(
            ledger
                .cached_file_bytes(&root.path().join(".ai/evidence/proof.json"))
                .expect("concrete evidence reference was registered"),
            Some(b"proof bytes".as_slice())
        );
        assert!(
            ledger
                .cached_file_bytes(&root.path().join(".ai/**"))
                .is_err(),
            "a scope glob must not be registered as a repository file dependency"
        );
    }

    fn input(
        human_decision: HumanDecisionProjection,
        archived_unclosed: bool,
    ) -> OutcomeRenderInput {
        OutcomeRenderInput {
            outcome: base_outcome(),
            delivery_continuity: None,
            legacy_outcome: None,
            human_decision,
            archived_unclosed,
            lifecycle_status: "implementation_active".into(),
            finalization: FinalizationProjection {
                state: "not_observed".into(),
                error_code: None,
                disposition: None,
                action: "use_current_runtime_observation".into(),
                reliable: false,
                observation_state: Some(FinalizationObservationState::NotObserved),
                error: None,
                next_action: Some(finalization_action_projection(
                    "use_current_runtime_observation",
                )),
                cleanup: None,
            },
            reason_keys: Vec::new(),
            assembly: None,
        }
    }

    fn decision() -> HumanDecision {
        HumanDecision {
            decision: "approved".into(),
            actor: "human:owner".into(),
            authority_source: "explicit-test".into(),
            reason: "reviewed the evidence".into(),
            evidence_refs: vec![],
            policy_refs: vec![],
            decided_at: "2026-09-08T00:00:00Z".into(),
            resume_condition: None,
        }
    }

    fn observed_repository() -> tempfile::TempDir {
        let directory = tempfile::tempdir().expect("tempdir");
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(directory.path())
                .status()
                .expect("git init")
                .success()
        );
        attach(directory.path()).expect("attach");
        let id = "WI-OBSERVATION-BOUNDARY";
        start_work_item_with_options(
            directory.path(),
            id,
            "test observation-bound Outcome assembly",
            "detect deterministic lifecycle fact changes",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect("start");
        let contract = directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.json"));
        preflight_work_item(directory.path(), &contract).expect("preflight");
        checkpoint_work_item(directory.path(), id).expect("checkpoint");
        record_verification(
            directory.path(),
            id,
            &serde_json::json!({"passed": true}),
            "0.2.89",
            &Digest::sha256_bytes(b"test-runtime"),
        )
        .expect("verification");
        directory
    }

    #[test]
    fn outcome_assembly_retries_once_after_deterministic_record_change() {
        let directory = observed_repository();
        let id = "WI-OBSERVATION-BOUNDARY";
        let summary = directory
            .path()
            .join(format!(".ai/work-items/active/{id}.summary.json"));
        let mut hook = |attempt| {
            if attempt == 1 {
                fs::write(
                    &summary,
                    serde_json::to_vec_pretty(&serde_json::json!({
                        "state": "checkpointed",
                        "deterministicMutation": true
                    }))
                    .expect("summary JSON"),
                )
                .expect("mutate summary");
            }
        };
        let input =
            assemble_outcome_render_input_with_hook(directory.path(), id, None, Some(&mut hook))
                .expect("bounded retry succeeds on stable second observation");
        assert_eq!(input.assembly.expect("assembly metadata").attempts, 2);
        assert_eq!(input.outcome.finalization, Some(input.finalization.clone()));
        assert_eq!(input.outcome.governance_reasons, input.reason_keys);
    }

    #[cfg(unix)]
    #[test]
    fn outcome_assembly_rejects_a_symlinked_active_contract() {
        use std::os::unix::fs::symlink;

        let directory = observed_repository();
        let id = "WI-OBSERVATION-BOUNDARY";
        let contract = directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.json"));
        let target = directory
            .path()
            .join(format!(".ai/work-items/active/{id}.contract.target.json"));
        fs::rename(&contract, &target).expect("move contract target");
        symlink(&target, &contract).expect("symlink contract");

        let error =
            super::assemble_outcome_render_input_with_hook(directory.path(), id, None, None)
                .expect_err("active Contract symlink must fail closed");
        assert!(error.to_string().contains("regular non-symlink"), "{error}");
    }

    #[test]
    fn resource_facts_are_read_once_and_reused_by_boundary_digests() {
        let mut git_queries = 0;
        let external = super::resource_observation_facts_with(|args| {
            git_queries += 1;
            Some(if args[0] == "branch" {
                "main".into()
            } else {
                "worktree".into()
            })
        });
        assert_eq!(git_queries, 2, "one branch and one worktree query");
        let ledger = ObservationLedger::new(Path::new("/tmp/request-local-ledger"));
        let first = ledger.digest(&external);
        let second = ledger.digest(&external);
        assert_eq!(first, second);
        assert_eq!(
            git_queries, 2,
            "digest consumers must not re-query Git facts"
        );
    }

    #[test]
    fn outcome_assembly_registers_event_stream_drift() {
        let directory = observed_repository();
        let id = "WI-OBSERVATION-BOUNDARY";
        let events = directory
            .path()
            .join(format!(".ai/work-items/active/{id}.events.jsonl"));
        let mut hook = |attempt| {
            if attempt == 1 {
                fs::write(&events, b"observation mutation\n").expect("mutate event stream");
            }
        };
        let input =
            assemble_outcome_render_input_with_hook(directory.path(), id, None, Some(&mut hook))
                .expect("bounded retry succeeds after event drift");
        assert_eq!(input.assembly.expect("assembly metadata").attempts, 2);
    }

    #[test]
    fn outcome_assembly_stops_after_bounded_record_changes() {
        let directory = observed_repository();
        let id = "WI-OBSERVATION-BOUNDARY";
        let summary = directory
            .path()
            .join(format!(".ai/work-items/active/{id}.summary.json"));
        let mut hook = |attempt| {
            fs::write(
                &summary,
                serde_json::to_vec_pretty(&serde_json::json!({
                    "state": "checkpointed",
                    "deterministicMutation": attempt
                }))
                .expect("summary JSON"),
            )
            .expect("mutate summary");
        };
        let error =
            assemble_outcome_render_input_with_hook(directory.path(), id, None, Some(&mut hook))
                .expect_err("continuous mutation must fail closed");
        assert!(error.to_string().contains("bounded assembly"));
        assert!(error.to_string().contains("result is unknown"));
    }

    #[test]
    fn timezone_handoff_rejects_lifecycle_drift_between_guard_and_audit_read() {
        let directory = observed_repository();
        let id = "WI-OBSERVATION-BOUNDARY";
        let input = assemble_outcome_render_input_with_hook(directory.path(), id, None, None)
            .expect("guarded Outcome assembly");
        let summary = directory
            .path()
            .join(format!(".ai/work-items/active/{id}.summary.json"));
        let mut drift = || {
            let mut changed: serde_json::Value =
                serde_json::from_slice(&fs::read(&summary).expect("summary")).expect("JSON");
            changed["lifecycleFacts"]["close"] = serde_json::json!({
                "eventType":"work_item_closed",
                "occurredAt":"2026-10-07T08:00:00Z",
                "recordedAt":"2026-10-07T08:00:00Z",
                "actorProvenance":"unknown"
            });
            fs::write(&summary, serde_json::to_vec_pretty(&changed).expect("JSON"))
                .expect("lifecycle drift");
        };
        let runtime = RuntimeContext {
            runtime_version: "1.0.1-test".into(),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
            runtime_digest: Digest::sha256_bytes(b"timezone-drift-test"),
        };
        let error = super::render_human_outcome_with_timezone_with_hook(
            directory.path(),
            &input,
            &runtime,
            "en",
            super::OutcomeRenderView::Summary,
            "Asia/Tokyo",
            Some(&mut drift),
        )
        .expect_err("a timezone line must not mix lifecycle generations");
        assert!(error.to_string().contains("changed"), "{error}");
    }

    #[test]
    fn renderer_is_driven_by_in_memory_facts_for_missing_decision() {
        let text = render_human_outcome(&input(HumanDecisionProjection::Missing, false), "en");
        assert!(text.contains("Human decisions\n- Not recorded"), "{text}");
    }

    #[test]
    fn renderer_preserves_valid_decision_and_assurance() {
        let text = render_human_outcome(
            &input(
                HumanDecisionProjection::Valid {
                    decision: decision(),
                    assurance: Some("repository_verified".into()),
                },
                false,
            ),
            "en",
        );
        assert!(text.contains("Decision: approved"), "{text}");
        assert!(text.contains("Actor: human:owner"), "{text}");
        assert!(
            text.contains("Assurance level: repository_verified"),
            "{text}"
        );
    }

    #[test]
    fn invalid_decision_is_visible_as_unknown() {
        let text = render_human_outcome(
            &input(
                HumanDecisionProjection::Invalid("decision record is not closed"),
                false,
            ),
            "en",
        );
        assert!(
            text.contains("Unknown: structured human decision record is invalid"),
            "{text}"
        );
        assert!(text.contains("decision record is not closed"), "{text}");
    }

    #[test]
    fn archived_unclosed_recommends_close_decision() {
        let text = render_human_outcome(&input(HumanDecisionProjection::Missing, true), "en");
        assert!(
            text.contains("record the explicit human close decision"),
            "{text}"
        );
    }

    #[test]
    fn finalization_recovery_actions_follow_classified_facts() {
        let mut missing = input(HumanDecisionProjection::Missing, true);
        missing.finalization.state = "receipt_missing".into();
        missing.finalization.action = "inspect_resources_and_record_receipt".into();
        missing.finalization.observation_state = Some(FinalizationObservationState::ReceiptMissing);
        missing.finalization.next_action = Some(finalization_action_projection(
            "inspect_resources_and_record_receipt",
        ));
        let missing_text = render_human_outcome(&missing, "en");
        let missing_summary = super::render_human_outcome_with_view(
            &missing,
            "en",
            super::OutcomeRenderView::Summary,
        );
        assert!(missing_text.contains("Re-observe"), "{missing_text}");
        assert!(missing_summary.contains("Re-observe"), "{missing_summary}");
        assert!(!missing_text.contains("delete the exact"), "{missing_text}");
        assert!(
            !missing_summary.contains("delete the exact"),
            "{missing_summary}"
        );

        let mut retained = input(HumanDecisionProjection::Missing, true);
        retained.finalization.state = "verified".into();
        retained.finalization.disposition = Some("retained".into());
        retained.finalization.observation_state =
            Some(FinalizationObservationState::VerifiedRetained);
        retained.finalization.next_action = Some(finalization_action_projection(
            "retain_resources_and_follow_close_rules",
        ));
        let retained_text = render_human_outcome(&retained, "en");
        let retained_summary = super::render_human_outcome_with_view(
            &retained,
            "en",
            super::OutcomeRenderView::Summary,
        );
        assert!(retained_text.contains("do not delete"), "{retained_text}");
        assert!(
            retained_text.contains("retained by plan"),
            "{retained_text}"
        );
        assert!(
            retained_summary.contains("do not delete"),
            "{retained_summary}"
        );
        assert!(
            retained_summary.contains("retained by plan"),
            "{retained_summary}"
        );

        let mut deleted = input(HumanDecisionProjection::Missing, true);
        deleted.finalization.state = "verified".into();
        deleted.finalization.disposition = Some("deleted".into());
        deleted.finalization.observation_state =
            Some(FinalizationObservationState::VerifiedDeleted);
        deleted.finalization.next_action = Some(finalization_action_projection(
            "record_close_decision_if_required",
        ));
        let deleted_text = render_human_outcome(&deleted, "en");
        let deleted_summary = super::render_human_outcome_with_view(
            &deleted,
            "en",
            super::OutcomeRenderView::Summary,
        );
        assert!(
            deleted_text.contains("required human close decision"),
            "{deleted_text}"
        );
        assert!(
            deleted_summary.contains("required human close decision"),
            "{deleted_summary}"
        );
        assert!(!deleted_text.contains("delete the exact"), "{deleted_text}");
        assert!(
            !deleted_summary.contains("delete the exact"),
            "{deleted_summary}"
        );

        for (state, action, marker) in [
            (
                "identity_mismatch",
                "inspect_binding_and_recovery_evidence",
                "identity mismatches",
            ),
            (
                "record_corrupt",
                "inspect_binding_and_recovery_evidence",
                "corrupt or invalid",
            ),
        ] {
            let mut classified = input(HumanDecisionProjection::Missing, true);
            classified.finalization.state = state.into();
            classified.finalization.action = action.into();
            classified.finalization.observation_state = Some(match state {
                "identity_mismatch" => FinalizationObservationState::IdentityMismatch,
                _ => FinalizationObservationState::RecordCorrupt,
            });
            classified.finalization.next_action = Some(finalization_action_projection(action));
            for language in ["en", "zh", "ja"] {
                let summary = super::render_human_outcome_with_view(
                    &classified,
                    language,
                    super::OutcomeRenderView::Summary,
                );
                let full = super::render_human_outcome_with_view(
                    &classified,
                    language,
                    super::OutcomeRenderView::Full,
                );
                assert!(
                    summary.contains(marker) || language != "en",
                    "{language}: {summary}"
                );
                assert!(
                    full.contains(marker) || language != "en",
                    "{language}: {full}"
                );
                assert!(
                    summary.contains("inspect")
                        || summary.contains("Inspect")
                        || summary.contains("Check")
                        || summary.contains("检查")
                        || summary.contains("核对")
                        || summary.contains("確認"),
                    "{language}: {summary}"
                );
                assert!(
                    full.contains("inspect")
                        || full.contains("Inspect")
                        || full.contains("Check")
                        || full.contains("检查")
                        || full.contains("核对")
                        || full.contains("確認"),
                    "{language}: {full}"
                );
            }
        }
    }

    #[test]
    fn receipt_next_action_is_executable_and_retained_action_is_non_destructive() {
        let receipt = finalization_action_projection_for_context(
            "record_finalization_receipt",
            Path::new("/repo"),
            "WI-42",
        );
        let receipt_args = receipt.argv.as_ref().expect("receipt command");
        let expected_receipt_prefix = vec![
            "ai-cockpit",
            "work-item",
            "finalize",
            "--repo",
            "/repo",
            "--id",
            "WI-42",
            "--input",
        ];
        let expected_receipt_path = Path::new("/repo")
            .join(".ai")
            .join("decisions")
            .join("WI-42.finalize.json");
        assert_eq!(receipt_args.len(), expected_receipt_prefix.len() + 1);
        assert_eq!(
            &receipt_args[..expected_receipt_prefix.len()],
            expected_receipt_prefix
        );
        assert_eq!(
            Path::new(receipt_args.last().expect("receipt input path")),
            expected_receipt_path.as_path()
        );
        let retained = finalization_action_projection_for_context(
            "retain_resources_and_follow_close_rules",
            Path::new("/repo"),
            "WI-42",
        );
        assert_eq!(
            retained.id,
            FinalizationActionId::PreserveHistoricalEvidence
        );
        assert_eq!(
            retained.safety,
            cockpit_protocol::FinalizationSafety::StopAndPreserveEvidence
        );
        assert_eq!(
            retained.authorization,
            cockpit_protocol::FinalizationAuthorization::None
        );
    }

    #[test]
    fn cleanup_summary_lists_evidence_bound_objects_counts_reason_and_action_in_all_languages() {
        let mut input = input(HumanDecisionProjection::Missing, true);
        input.finalization.state = "verified".into();
        input.finalization.disposition = Some("deleted".into());
        input.finalization.observation_state = Some(FinalizationObservationState::VerifiedDeleted);
        input.finalization.next_action = Some(FinalizationActionProjection {
            id: FinalizationActionId::RecordCloseDecision,
            authorization: FinalizationAuthorization::HumanRequired,
            safety: FinalizationSafety::HumanDecisionOnly,
            argv: None,
            evidence_refs: vec![],
        });
        input.finalization.cleanup = Some(OutcomeFinalizationCleanupProjection {
            deleted_count: 2,
            retained_count: 1,
            unknown_count: 0,
            resources: vec![
                OutcomeFinalizationResource {
                    kind: "branch".into(),
                    identity: "codex/wi-42".into(),
                    state: "deleted".into(),
                    disposition: OutcomeFinalizationResourceDisposition::Deleted,
                },
                OutcomeFinalizationResource {
                    kind: "worktree".into(),
                    identity: "/tmp/wi-42".into(),
                    state: "removed".into(),
                    disposition: OutcomeFinalizationResourceDisposition::Deleted,
                },
                OutcomeFinalizationResource {
                    kind: "pull_request".into(),
                    identity: "#42 https://github.com/example/repo/pull/42".into(),
                    state: "merged".into(),
                    disposition: OutcomeFinalizationResourceDisposition::Retained,
                },
            ],
            reason: "provider branch and worktree were cleaned after merge".into(),
            evidence_refs: vec![
                ".ai/decisions/WI-42.finalize.json".into(),
                "sha256:receipt".into(),
            ],
        });

        for language in ["en", "zh", "ja"] {
            let summary = super::render_human_outcome_with_view(
                &input,
                language,
                super::OutcomeRenderView::Summary,
            );
            let full = super::render_human_outcome_with_view(
                &input,
                language,
                super::OutcomeRenderView::Full,
            );
            for text in [&summary, &full] {
                assert!(text.contains("codex/wi-42"), "{language}: {text}");
                assert!(text.contains("/tmp/wi-42"), "{language}: {text}");
                assert!(text.contains("#42"), "{language}: {text}");
                assert!(
                    text.contains("provider branch and worktree were cleaned after merge"),
                    "{language}: {text}"
                );
                assert!(
                    text.contains("2") && text.contains("1"),
                    "{language}: {text}"
                );
                assert!(text.contains("record_close_decision"), "{language}: {text}");
            }
        }
    }

    #[test]
    fn validated_receipt_projection_classifies_deleted_retained_and_unknown_without_guessing() {
        let value = serde_json::json!({
            "headPath": ".ai/decisions/WI-42.finalize.json",
            "headDigest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "receipt": {
                "schemaVersion": 1,
                "receiptId": "receipt-42",
                "operationId": "operation-42",
                "repositoryId": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "workItemId": "WI-42",
                "runtimeVersion": "0.2.105",
                "runtimeDigest": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
                "provider": "github",
                "pullRequest": {
                    "number": 42,
                    "url": "https://github.com/example/repo/pull/42",
                    "headRevision": "abcdef1",
                    "baseBranch": "main",
                    "baseRemote": "origin",
                    "baseRevision": "1234567",
                    "mergeCommit": "7654321"
                },
                "branch": {
                    "name": "codex/wi-42",
                    "remote": "origin",
                    "headRevision": "abcdef1"
                },
                "worktree": {
                    "worktreeId": "wt-42",
                    "path": "/tmp/wi-42",
                    "branch": "codex/wi-42",
                    "headRevision": "abcdef1"
                },
                "before": {
                    "pullRequest": "merged",
                    "branch": "present",
                    "worktree": "clean"
                },
                "after": {
                    "pullRequest": "merged",
                    "branch": "deleted",
                    "worktree": "unknown"
                },
                "result": {
                    "disposition": "deleted",
                    "failureCodes": [],
                    "unknownCodes": []
                },
                "actor": "human:test",
                "authoritySource": "test-policy",
                "reason": "provider cleanup receipt",
                "timestamp": "2026-09-22T00:00:00Z"
            }
        });
        let cleanup = super::finalization_cleanup_projection(&value).expect("cleanup projection");
        assert_eq!(cleanup.deleted_count, 1);
        assert_eq!(cleanup.retained_count, 1);
        assert_eq!(cleanup.unknown_count, 1);
        assert_eq!(cleanup.reason, "provider cleanup receipt");
        assert_eq!(
            cleanup.evidence_refs,
            vec![
                ".ai/decisions/WI-42.finalize.json",
                "receiptDigest:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            ]
        );
    }

    #[test]
    fn reobserve_action_is_executable_and_repository_bound() {
        let reobserve = finalization_action_projection_for_context(
            "reobserve_resources_before_cleanup",
            Path::new("/repo"),
            "WI-42",
        );
        assert_eq!(
            reobserve.argv,
            Some(vec![
                "ai-cockpit".into(),
                "work-item".into(),
                "finalize-verify".into(),
                "--repo".into(),
                "/repo".into(),
                "--id".into(),
                "WI-42".into(),
            ])
        );
        assert_eq!(
            reobserve.safety,
            cockpit_protocol::FinalizationSafety::ObserveOnly
        );
        assert_eq!(
            reobserve.authorization,
            cockpit_protocol::FinalizationAuthorization::None
        );
    }

    #[test]
    fn human_renderer_preserves_blockers_and_unknowns_in_summary() {
        let mut input = input(HumanDecisionProjection::Missing, false);
        input.outcome.state = OutcomeState::Unknown;
        input.outcome.decision_state = Some(DecisionState::Red);
        input.outcome.failed_gate = Some("finish.governance".into());
        input.outcome.recovery_condition = Some("repair governance evidence".into());
        input.outcome.unknowns = vec![
            "acceptance_evidence_missing".into(),
            "intent_alignment_missing".into(),
            "user_visible_benefit_not_declared".into(),
        ];
        input.reason_keys = vec![
            "acceptance_evidence_insufficient".into(),
            "intent_alignment_insufficient".into(),
        ];
        let summary =
            super::render_human_outcome_with_view(&input, "en", super::OutcomeRenderView::Summary);
        assert!(summary.contains("acceptance evidence"), "{summary}");
        assert!(summary.contains("intent-alignment"), "{summary}");
        assert!(
            summary.contains("Failed gate: finish.governance"),
            "{summary}"
        );
        assert!(summary.contains("Recovery condition:"), "{summary}");
        assert!(
            summary.contains("User-visible benefit has not been declared"),
            "{summary}"
        );
    }

    #[test]
    fn superseded_history_is_not_rendered_as_current_failure() {
        let mut input = input(HumanDecisionProjection::Missing, false);
        input.outcome.historical_status = Some("superseded".into());
        let text = render_human_outcome(&input, "en");
        assert!(
            text.starts_with("Outcome: 🟡 Superseded historical item"),
            "{text}"
        );
        assert!(text.contains("this is not a current failure"), "{text}");
    }

    #[test]
    fn archive_delivery_segments_reassemble_without_truncation() {
        let body = "x".repeat(super::OUTCOME_DELIVERY_MAX_SEGMENT_CHARS * 2 + 17);
        let delivery_id = Digest::sha256_bytes(b"delivery");
        let archive_id = Digest::sha256_bytes(b"archive");
        let segments =
            super::segment_outcome_delivery_body(&delivery_id, "WI-LONG", &archive_id, "en", &body);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].part, 1);
        assert_eq!(segments[2].part, 3);
        assert_eq!(segments[0].total_parts, 3);
        assert_eq!(
            segments.iter().map(|part| part.body.len()).sum::<usize>(),
            body.len()
        );
        assert_eq!(
            segments
                .iter()
                .map(|part| part.body.as_str())
                .collect::<String>(),
            body
        );
    }
}

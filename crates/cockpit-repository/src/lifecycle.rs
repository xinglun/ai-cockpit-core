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

pub fn start_work_item(
    root: &Path,
    work_item_id: &str,
    intent: &str,
    goal: &str,
    scope: &[String],
) -> Result<LifecycleReceipt, ObserverError> {
    start_work_item_with_options(
        root,
        work_item_id,
        intent,
        goal,
        scope,
        &WorkItemStartOptions {
            risk: "normal".into(),
            authority: "missing".into(),
            ..WorkItemStartOptions::default()
        },
    )
}

pub fn start_work_item_with_options(
    root: &Path,
    work_item_id: &str,
    intent: &str,
    goal: &str,
    scope: &[String],
    options: &WorkItemStartOptions,
) -> Result<LifecycleReceipt, ObserverError> {
    start_work_item_with_options_internal(root, work_item_id, intent, goal, scope, options, None)
}

pub fn start_work_item_with_options_and_runtime(
    root: &Path,
    work_item_id: &str,
    intent: &str,
    goal: &str,
    scope: &[String],
    options: &WorkItemStartOptions,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    start_work_item_with_options_internal(
        root,
        work_item_id,
        intent,
        goal,
        scope,
        options,
        Some(runtime),
    )
}

fn start_work_item_with_options_internal(
    root: &Path,
    work_item_id: &str,
    intent: &str,
    goal: &str,
    scope: &[String],
    options: &WorkItemStartOptions,
    runtime: Option<&RuntimeContext>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_initial_scenarios(root, options)?;
    if !matches!(options.authority.as_str(), "authorized" | "missing") {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: format!(
                "authority must be `authorized` or `missing`, got {:?}",
                options.authority
            ),
        });
    }
    validate_required_evidence_classes(&options.required_evidence_classes).map_err(|message| {
        ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message,
        }
    })?;
    let recovery_continuation = recovery_scaffold_exists(root, work_item_id);
    let mut start_advisory =
        work_item_start_advisory_with_mode(root, work_item_id, recovery_continuation)?;
    let development_base = validate_start_entry(
        root,
        work_item_id,
        scope,
        recovery_continuation,
        &start_advisory.conflicts,
    )?;
    let scaffold = ContractScaffoldInput {
        work_item_id,
        mode: "implementation",
        intent,
        goal,
        scope,
        options,
        state: "implementation_active",
        development_base: development_base.as_ref(),
        runtime,
    };
    let activation = activate_not_ready_scaffold(root, &scaffold)?;
    if activation.is_none() {
        create_work_item_scaffold(root, &scaffold)?;
    }
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    start_advisory.execution_checklist = Some(
        super::execution_checklist::read_execution_checklist(root, &contract_path),
    );
    if let Some(receipt) = activation {
        return Ok(LifecycleReceipt {
            start_advisory: Some(start_advisory),
            ..receipt
        });
    }
    let timestamp = now();
    Ok(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "implementation_active".into(),
        timestamp,
        start_advisory: Some(start_advisory),
    })
}

fn validate_initial_scenarios(
    root: &Path,
    options: &WorkItemStartOptions,
) -> Result<(), ObserverError> {
    if let Some(policy) = &options.task_authorization {
        policy.validate().map_err(|message| ObserverError::State {
            path: root.into(),
            message,
        })?;
        if let Some(deadline) = &policy.expires_at {
            chrono::DateTime::parse_from_rfc3339(deadline).map_err(|e| ObserverError::State {
                path: root.into(),
                message: format!("invalid task authorization deadline: {e}"),
            })?;
        }
    }
    if let Some(policy) = &options.development_review {
        policy.validate().map_err(|message| ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message,
        })?;
    }
    let mut names = std::collections::BTreeSet::new();
    for (index, entry) in options.scenario_coverage.iter().enumerate() {
        let mut errors = Vec::new();
        entry.validate_initial_plan(index, &mut errors);
        if !names.insert(&entry.scenario) {
            errors.push("duplicate initial scenario".into());
        }
        if !errors.is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items/active"),
                message: errors.join("; "),
            });
        }
    }
    Ok(())
}

fn apply_initial_scenarios(
    contract: &mut serde_json::Value,
    summary: &mut serde_json::Value,
    options: &WorkItemStartOptions,
) {
    if let Some(policy) = &options.task_authorization {
        contract["governanceProfile"]["taskAuthorization"] =
            serde_json::to_value(policy).expect("typed task policy");
        let caps = contract
            .as_object_mut()
            .expect("Contract object")
            .entry("requiredRuntimeCapabilities")
            .or_insert_with(|| serde_json::json!([]))
            .as_array_mut()
            .expect("capability list");
        let capability = serde_json::json!(cockpit_protocol::TASK_AUTHORIZATION_CAPABILITY);
        if !caps.contains(&capability) {
            caps.push(capability);
            caps.sort_by_key(|v| v.as_str().unwrap_or_default().to_owned());
        }
    }
    if let Some(policy) = &options.development_review {
        contract["governanceProfile"]["developmentReview"] =
            serde_json::to_value(policy).expect("typed review policy");
        let caps = contract
            .as_object_mut()
            .expect("Contract object")
            .entry("requiredRuntimeCapabilities")
            .or_insert_with(|| serde_json::json!([]));
        let caps = caps.as_array_mut().expect("capability list");
        let cap = serde_json::json!(cockpit_protocol::DELEGATED_DEVELOPMENT_REVIEW_CAPABILITY);
        if !caps.contains(&cap) {
            caps.push(cap);
            caps.sort_by_key(|v| v.as_str().unwrap_or_default().to_owned());
        }
    }
    if !options.scenario_coverage.is_empty() {
        let value = serde_json::to_value(&options.scenario_coverage)
            .expect("serializable typed scenario plan");
        contract["scenarioCoverage"] = value.clone();
        summary["scenarioCoverage"] = value;
    }
}

fn start_lifecycle_fact(
    timestamp: &str,
    runtime: Option<&RuntimeContext>,
    development_base: Option<&TrackedDevelopmentBase>,
) -> serde_json::Value {
    let mut fact = serde_json::json!({
        "eventType": "work_item_started",
        "occurredAt": timestamp,
        "recordedAt": timestamp,
        "actorProvenance": "unknown",
    });
    if let Some(runtime) = runtime {
        fact["runtimeVersion"] = runtime.runtime_version.clone().into();
        fact["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    }
    if let Some(development_base) = development_base {
        fact["trackedDevelopmentBase"] = serde_json::json!(development_base);
    }
    fact
}

pub fn work_item_start_advisory(
    root: &Path,
    work_item_id: &str,
) -> Result<WorkItemStartAdvisory, ObserverError> {
    work_item_start_advisory_with_mode(root, work_item_id, false)
}

fn work_item_start_advisory_with_mode(
    root: &Path,
    work_item_id: &str,
    recovery_continuation: bool,
) -> Result<WorkItemStartAdvisory, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let (readiness, development_base) =
        super::status_projection::repository_readiness_for_start(&root)?;
    let records = git_worktree_records(&root)?;
    let primary = records
        .first()
        .and_then(|record| record.path.as_ref())
        .and_then(|path| fs::canonicalize(path).ok());
    let current_branch = readiness.current_branch.clone();
    let remote_branches = git_remote_branch_records(
        &root,
        readiness.default_remote.as_deref(),
        readiness.default_branch.as_deref(),
    )?;
    let worktrees = records
        .iter()
        .map(|record| {
            let path = record.path.as_ref().map(|path| {
                fs::canonicalize(path)
                    .unwrap_or_else(|_| path.clone())
                    .to_string_lossy()
                    .into_owned()
            });
            let is_current = path.as_deref() == Some(root.to_string_lossy().as_ref());
            let is_primary = primary
                .as_ref()
                .is_some_and(|primary| path.as_deref() == Some(primary.to_string_lossy().as_ref()));
            WorkItemStartWorktree {
                path: path.unwrap_or_else(|| "<unknown>".into()),
                branch: record.branch_ref.as_deref().map(branch_name),
                head: record.head.clone(),
                is_primary,
                is_current,
            }
        })
        .collect::<Vec<_>>();
    let active_work_items = load_start_obligations(&root, "active", true)?;
    let archived_work_items = load_start_obligations(&root, "archive", false)?;
    let recovery_predecessors = if recovery_continuation {
        super::recovery_predecessor_lineage_for_candidate(&root, work_item_id)?
    } else {
        BTreeSet::new()
    };
    let pending_cleanup = active_work_items
        .iter()
        .filter(|item| item.cleanup_required)
        .cloned()
        .chain(
            archived_work_items
                .iter()
                .filter(|item| item.cleanup_required)
                .cloned(),
        )
        .collect::<Vec<_>>();
    let all_resource_obligations = active_work_items
        .iter()
        .chain(archived_work_items.iter())
        .filter(|item| item.cleanup_required)
        .collect::<Vec<_>>();
    let mut warnings = Vec::new();
    let mut conflicts = Vec::new();
    let mut unknowns = Vec::new();

    if !recovery_continuation
        && active_work_items
            .iter()
            .any(|item| item.work_item_id == work_item_id && item.state != "not_ready")
    {
        conflicts.push(format!("active_work_item_exists:{work_item_id}"));
    }
    let current_path = root.to_string_lossy();
    for item in &all_resource_obligations {
        if item.work_item_id == work_item_id {
            continue;
        }
        if recovery_predecessors.contains(&item.work_item_id) {
            continue;
        }
        if item.worktree.as_deref() == Some(current_path.as_ref()) {
            conflicts.push(format!(
                "current_worktree_bound_to_active_work_item:{}",
                item.work_item_id
            ));
        }
        if item.branch.is_some() && item.branch == current_branch {
            conflicts.push(format!(
                "current_branch_bound_to_active_work_item:{}",
                item.work_item_id
            ));
        }
    }
    let primary_checkout_is_current = worktrees
        .iter()
        .any(|worktree| worktree.is_primary && worktree.is_current);
    if !recovery_continuation
        && primary_checkout_is_current
        && (development_base.is_some() || readiness.reserves_primary_checkout(worktrees.len()))
    {
        conflicts.push("current_checkout_is_primary_resource".into());
    }
    let extra_worktrees = worktrees
        .iter()
        .filter(|worktree| !worktree.is_primary && !worktree.is_current)
        .count();
    if extra_worktrees > 0 {
        warnings.push(format!(
            "uncleaned_linked_worktrees_present:{extra_worktrees}"
        ));
    }
    if !remote_branches.is_empty() {
        warnings.push(format!(
            "non_default_remote_branches_present:{}",
            remote_branches.len()
        ));
    }
    if !active_work_items.is_empty() {
        warnings.push(format!(
            "active_work_items_require_lifecycle_or_cleanup:{}",
            active_work_items.len()
        ));
    }
    let archived_resource_count = archived_work_items
        .iter()
        .filter(|item| item.cleanup_required)
        .count();
    if archived_resource_count > 0 {
        warnings.push(format!(
            "archived_resource_obligations_present:{}",
            archived_resource_count
        ));
    }
    if !readiness.unclosed_archived_work_items.is_empty() {
        warnings.push(format!(
            "archived_work_items_pending_close:{}",
            readiness.unclosed_archived_work_items.join(",")
        ));
    }
    if !readiness.orphaned_active_artifacts.is_empty() {
        warnings.push(format!(
            "orphaned_active_artifacts_present:{}",
            readiness.orphaned_active_artifacts.len()
        ));
    }
    if !readiness.historical_finalization.is_empty() {
        warnings.push(format!(
            "historical_finalization_obligations_present:{}",
            readiness.historical_finalization.len()
        ));
    }
    if worktrees
        .iter()
        .any(|worktree| worktree.path == "<unknown>")
    {
        unknowns.push("worktree_path_unknown".into());
    }
    if current_branch.is_none() {
        unknowns.push("current_branch_unknown".into());
    }
    let mut next_actions = Vec::new();
    if !conflicts.is_empty() {
        next_actions.push("resolve_exact_start_resource_conflicts".into());
    } else if !warnings.is_empty() {
        next_actions.push("review_start_cleanup_advisory_and_continue_if_unrelated".into());
    }
    if conflicts.is_empty() {
        next_actions.push("proceed_with_start_entry_checks".into());
    }
    let classification = if !conflicts.is_empty() {
        "blocked"
    } else if !unknowns.is_empty() {
        "unknown"
    } else if !warnings.is_empty() {
        "advisory"
    } else {
        "clear"
    };
    warnings.sort();
    warnings.dedup();
    conflicts.sort();
    conflicts.dedup();
    unknowns.sort();
    unknowns.dedup();
    Ok(WorkItemStartAdvisory {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        execution_checklist: None,
        current_work_item_state: if recovery_continuation {
            "not_ready_recovery".into()
        } else {
            "not_started".into()
        },
        classification: classification.into(),
        current_worktree: worktrees
            .iter()
            .find(|worktree| worktree.is_current)
            .cloned(),
        worktrees,
        remote_branches,
        active_work_items,
        pending_cleanup,
        warnings,
        conflicts,
        unknowns,
        next_actions,
    })
}

fn branch_name(value: &str) -> String {
    value.strip_prefix("refs/heads/").unwrap_or(value).into()
}

fn git_remote_branch_records(
    root: &Path,
    default_remote: Option<&str>,
    default_branch: Option<&str>,
) -> Result<Vec<WorkItemStartRemoteBranch>, ObserverError> {
    let output = git_text(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)\t%(objectname)",
            "refs/remotes",
        ],
    )
    .ok_or_else(|| ObserverError::State {
        path: root.into(),
        message: "start advisory cannot inspect remote-tracking branches".into(),
    })?;
    let default_ref = default_remote
        .zip(default_branch)
        .map(|(remote, branch)| format!("{remote}/{branch}"));
    let mut branches = Vec::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let Some((ref_name, head)) = line.split_once('\t') else {
            return Err(ObserverError::State {
                path: root.into(),
                message: "remote-tracking branch observation has an invalid format".into(),
            });
        };
        let Some(name) = ref_name.strip_prefix("refs/remotes/") else {
            return Err(ObserverError::State {
                path: root.into(),
                message: "remote-tracking branch observation has an invalid ref".into(),
            });
        };
        if name.ends_with("/HEAD") || default_ref.as_deref() == Some(name) {
            continue;
        }
        branches.push(WorkItemStartRemoteBranch {
            name: name.into(),
            head: head.into(),
        });
    }
    branches.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(branches)
}

fn load_start_obligations(
    root: &Path,
    directory: &str,
    active: bool,
) -> Result<Vec<WorkItemStartObligation>, ObserverError> {
    let directory_path = root.join(".ai/work-items").join(directory);
    let entries = match fs::read_dir(&directory_path) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new());
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: directory_path.clone(),
                source,
            });
        }
    };
    let mut paths = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".contract.json"))
        })
        .collect::<Vec<_>>();
    paths.sort();
    let mut obligations = Vec::new();
    for path in paths {
        let value = read_json(&path)?;
        let Some(work_item_id) = value.get("workItemId").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let resource = value.get("resourceContext");
        let branch = resource
            .and_then(|resource| resource.get("branch"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let worktree = resource
            .and_then(|resource| resource.get("worktree"))
            .and_then(serde_json::Value::as_str)
            .map(|path| {
                fs::canonicalize(path)
                    .unwrap_or_else(|_| PathBuf::from(path))
                    .to_string_lossy()
                    .into_owned()
            });
        obligations.push(WorkItemStartObligation {
            work_item_id: work_item_id.into(),
            state: value
                .get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("unknown")
                .into(),
            contract_path: repository_relative_path(root, &path),
            branch,
            worktree,
            cleanup_required: active || resource.is_some(),
        });
    }
    Ok(obligations)
}

#[allow(clippy::too_many_arguments)]
pub fn start_work_item_prepared(
    root: &Path,
    work_item_id: &str,
    intent: &str,
    goal: &str,
    scope: &[String],
    options: &WorkItemStartOptions,
    sources: &[String],
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    start_work_item_with_preparation(
        root,
        &super::WorkItemStartDeclaration {
            work_item_id,
            intent,
            goal,
            scope,
            options,
            sources,
            prepare: true,
        },
        runtime,
    )
}

pub fn start_work_item_with_preparation(
    root: &Path,
    declaration: &super::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    let super::WorkItemStartDeclaration {
        work_item_id,
        intent,
        goal,
        scope,
        options,
        sources,
        prepare,
    } = declaration;
    let start = start_work_item_with_options_and_runtime(
        root,
        work_item_id,
        intent,
        goal,
        scope,
        options,
        runtime,
    )?;
    let source_amendment = if sources.is_empty() {
        None
    } else {
        Some(amend_work_item_contract_with_runtime(
            root,
            work_item_id,
            &serde_json::json!({"sourcesAppend": sources}),
            "record source references supplied with the prepared Work Item start",
            runtime,
        )?)
    };
    let usage_tracking = serde_json::json!({
        "workItemId": work_item_id,
        "recordingRequired": false,
        "recordVia": ["work-item usage record", "work_item_usage_record"],
        "preferredSourceKind": "host-reported",
        "fallbackSourceKind": "agent-estimate",
        "instruction": "Track usage only for this Work Item. Discover whether the current host exposes usage through its documented tools or capability listing. Check how to call it, whether counters are per-event or cumulative, and whether they can be assigned to this Work Item. Prefer attributable host or provider counters; do not use an unassigned session total. If unavailable, give an optional Agent estimate near finish and describe which turns or inputs it covers in the evidence. Leave unavailable counts null."
    });
    if !*prepare {
        return Ok(serde_json::json!({
            "state":"implementation_active", "start":start,
            "usageTracking":usage_tracking,
            "sourceAmendment":source_amendment, "preflight":null, "checkpoint":null,
        }));
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut preflight =
        super::preflight_work_item_with_runtime_report(root, &contract_path, runtime)?;
    let requires_human_confirmation =
        preflight.decision.review_state.as_deref() == Some("needs_human_confirmation");
    let may_checkpoint = matches!(
        &preflight.decision.state,
        cockpit_core::DecisionState::Green | cockpit_core::DecisionState::Yellow
    ) && preflight.decision.blockers.is_empty()
        && !requires_human_confirmation;
    let (state, checkpoint, checkpoint_error) = if may_checkpoint {
        match checkpoint_work_item(root, work_item_id) {
            Ok(receipt) => (
                "checkpointed",
                Some(
                    serde_json::to_value(receipt).map_err(|error| ObserverError::State {
                        path: root.to_path_buf(),
                        message: format!("serialize prepared-start checkpoint: {error}"),
                    })?,
                ),
                None,
            ),
            Err(error) => ("checkpoint_blocked", None, Some(error.to_string())),
        }
    } else if requires_human_confirmation {
        ("review_required", None, None)
    } else {
        ("blocked", None, None)
    };
    if state == "checkpointed" {
        preflight.action_admission = Some(super::work_item_status_snapshot_with_runtime(
            root,
            work_item_id,
            runtime,
        )?);
    }
    let preflight_value =
        serde_json::to_value(&preflight).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: format!("serialize prepared-start preflight: {error}"),
        })?;
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "workItemId": work_item_id,
        "state": state,
        "start": start,
        "sourceAmendment": source_amendment,
        "preflight": preflight_value,
        "checkpoint": checkpoint,
        "checkpointError": checkpoint_error,
        "usageTracking": if state == "checkpointed" { Some(usage_tracking) } else { None },
        "nextActions": if state == "checkpointed" {
            vec!["implement_within_contract_scope".to_owned(), "verify".to_owned()]
        } else if requires_human_confirmation {
            vec!["present_preflight_review_and_wait_for_human_decision".to_owned()]
        } else {
            preflight.decision.safe_actions.clone()
        },
    }))
}

fn activate_not_ready_scaffold(
    root: &Path,
    input: &ContractScaffoldInput<'_>,
) -> Result<Option<LifecycleReceipt>, ObserverError> {
    let ContractScaffoldInput {
        work_item_id,
        intent,
        goal,
        scope,
        options,
        development_base,
        runtime,
        ..
    } = *input;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    if !contract_path.is_file() || !summary_path.is_file() {
        return Ok(None);
    }
    let _lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let mut contract = read_json(&contract_path)?;
    let mut summary = read_json(&summary_path)?;
    if contract["state"] != serde_json::json!("not_ready")
        || summary["state"] != serde_json::json!("not_ready")
    {
        return Ok(None);
    }
    let previous_contract = contract.clone();
    let previous_summary = summary.clone();
    if contract["workItemId"] != serde_json::json!(work_item_id)
        || summary["workItemId"] != serde_json::json!(work_item_id)
        || contract["repositoryId"] != serde_json::json!(repository_id(&root).to_string())
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "recovery scaffold identity does not match this repository or Work Item"
                .into(),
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
    if let Some(base) = development_base {
        base.require_current_at_start(&root, &snapshot)?;
    }
    let profile_path = root.join(".ai/project.json");
    let profile: AttachedProfile = read_json(&profile_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: profile_path.clone(),
            message: error.to_string(),
        })
    })?;
    let profile_digest = attached_profile_digest(&profile, &profile_path)?;
    let current_snapshot_digest = snapshot_digest(&snapshot)?;
    contract["repositoryId"] = serde_json::json!(profile.repository_id);
    let base_revision = if let Some(base) = development_base {
        base.revision.clone()
    } else {
        super::status_projection::status(&root)
            .ok()
            .and_then(|status| status.readiness.default_revision)
            .or_else(|| snapshot.head.clone())
            .unwrap_or_else(|| "unborn".into())
    };
    contract["baseRevision"] = serde_json::json!(base_revision);
    contract["projectProfileDigest"] = serde_json::json!(profile_digest);
    contract["repositorySnapshotDigest"] = serde_json::json!(current_snapshot_digest);
    contract["state"] = serde_json::json!("implementation_active");
    contract["intent"] = serde_json::json!(intent);
    contract["goal"] = serde_json::json!(goal);
    contract["scope"] = serde_json::to_value(scope).map_err(|error| ObserverError::State {
        path: contract_path.clone(),
        message: error.to_string(),
    })?;
    contract["outOfScope"] =
        serde_json::to_value(&options.out_of_scope).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    contract["risk"] = serde_json::json!(options.risk);
    contract["authority"] = serde_json::json!(options.authority);
    contract["acceptanceCriteria"] =
        serde_json::to_value(&options.acceptance_criteria).map_err(|error| {
            ObserverError::State {
                path: contract_path.clone(),
                message: error.to_string(),
            }
        })?;
    contract["requiredEvidenceClasses"] = serde_json::to_value(&options.required_evidence_classes)
        .map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    contract["verification"] = serde_json::to_value(verification_commands(&root, options))
        .map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    apply_initial_scenarios(&mut contract, &mut summary, options);
    summary["state"] = serde_json::json!("implementation_active");
    summary["repositoryId"] = serde_json::json!(profile.repository_id);
    summary["changedPaths"] = serde_json::json!(snapshot.changed_paths);
    summary["checkpointCount"] = serde_json::json!(0);
    summary["preflightState"] = serde_json::json!("not_run");
    let timestamp = super::usage::lifecycle_now();
    summary["updatedAt"] = serde_json::json!(timestamp);
    summary["lifecycleFacts"]["start"] =
        start_lifecycle_fact(&timestamp, runtime, development_base);
    if !super::contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?
        .is_empty()
    {
        summary["activationContinuity"] = serde_json::json!({
            "capability":cockpit_protocol::ACTIVATION_CONTINUITY_CAPABILITY,
            "journalRelevant":true,
        });
    }
    let transition = super::contract_amendment::prepare_activation_transition(
        &root,
        work_item_id,
        &previous_contract,
        &contract,
        &previous_summary,
        &summary,
        runtime,
    )?;
    atomic_json(&contract_path, &contract)?;
    atomic_json(&summary_path, &summary)?;
    if let Some(transition) = transition {
        super::contract_amendment::commit_activation_transition(&root, work_item_id, &transition)?;
    }
    Ok(Some(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "implementation_active".into(),
        timestamp,
        start_advisory: None,
    }))
}

fn default_verification_commands(root: &Path) -> Vec<String> {
    let cargo_manifest = root.join("Cargo.toml");
    if !cargo_manifest.is_file() {
        return Vec::new();
    }
    if root.join("Cargo.lock").is_file() {
        vec!["cargo test --locked --workspace".into()]
    } else {
        vec!["cargo test --workspace".into()]
    }
}

fn verification_commands(root: &Path, options: &WorkItemStartOptions) -> Vec<String> {
    if options.verification_commands.is_empty() {
        default_verification_commands(root)
    } else {
        options.verification_commands.clone()
    }
}

pub fn scaffold_work_item(
    root: &Path,
    work_item_id: &str,
    mode: &str,
) -> Result<WorkItemScaffoldReceipt, ObserverError> {
    let start_advisory = work_item_start_advisory(root, work_item_id)?;
    let development_base =
        validate_start_entry(root, work_item_id, &[], false, &start_advisory.conflicts)?;
    let mut receipt =
        scaffold_work_item_internal(root, work_item_id, mode, development_base.as_ref())?;
    receipt.start_advisory = Some(start_advisory);
    Ok(receipt)
}

fn scaffold_work_item_for_recovery(
    root: &Path,
    work_item_id: &str,
    mode: &str,
) -> Result<WorkItemScaffoldReceipt, ObserverError> {
    scaffold_work_item_internal(root, work_item_id, mode, None)
}

fn scaffold_work_item_internal(
    root: &Path,
    work_item_id: &str,
    mode: &str,
    development_base: Option<&TrackedDevelopmentBase>,
) -> Result<WorkItemScaffoldReceipt, ObserverError> {
    let mode = mode.trim();
    if mode.is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "work item mode must not be empty".into(),
        });
    }
    let options = WorkItemStartOptions {
        out_of_scope: Vec::new(),
        risk: "unknown".into(),
        authority: "unknown".into(),
        acceptance_criteria: Vec::new(),
        required_evidence_classes: Vec::new(),
        verification_commands: Vec::new(),
        ..Default::default()
    };
    let scaffold = create_work_item_scaffold(
        root,
        &ContractScaffoldInput {
            work_item_id,
            mode,
            intent: "",
            goal: "",
            scope: &[],
            options: &options,
            state: "not_ready",
            development_base,
            runtime: None,
        },
    )?;
    Ok(WorkItemScaffoldReceipt {
        work_item_id: work_item_id.into(),
        mode: mode.into(),
        contract_path: scaffold.contract_path,
        state: "not_ready".into(),
        known_facts: scaffold.facts,
        human_input_required: vec![
            "intent".into(),
            "scope".into(),
            "acceptanceCriteria".into(),
            "authority".into(),
        ],
        start_advisory: None,
    })
}

struct CreatedWorkItemScaffold {
    contract_path: String,
    facts: WorkItemScaffoldFacts,
}

struct ContractScaffoldInput<'a> {
    work_item_id: &'a str,
    mode: &'a str,
    intent: &'a str,
    goal: &'a str,
    scope: &'a [String],
    options: &'a WorkItemStartOptions,
    state: &'a str,
    development_base: Option<&'a TrackedDevelopmentBase>,
    runtime: Option<&'a RuntimeContext>,
}

struct WorkItemScaffoldReservation {
    reservation_path: PathBuf,
    contract_path: PathBuf,
    summary_path: PathBuf,
    contract_created: bool,
    summary_created: bool,
    committed: bool,
}

impl WorkItemScaffoldReservation {
    fn mark_contract_created(&mut self) {
        self.contract_created = true;
    }

    fn mark_summary_created(&mut self) {
        self.summary_created = true;
    }

    fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for WorkItemScaffoldReservation {
    fn drop(&mut self) {
        if !self.committed {
            if self.summary_created {
                let _ = fs::remove_file(&self.summary_path);
            }
            if self.contract_created {
                let _ = fs::remove_file(&self.contract_path);
            }
        }
        let _ = fs::remove_file(&self.reservation_path);
    }
}

fn create_work_item_scaffold(
    root: &Path,
    input: &ContractScaffoldInput<'_>,
) -> Result<CreatedWorkItemScaffold, ObserverError> {
    validate_work_item_id(input.work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let ai = root.join(".ai");
    if !ai.join("cockpit.toml").exists() {
        attach(&root)?;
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
    if let Some(base) = input.development_base {
        base.require_current_at_start(&root, &snapshot)?;
    }
    let profile_path = ai.join("project.json");
    let profile: AttachedProfile = read_json(&profile_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: profile_path.clone(),
            message: error.to_string(),
        })
    })?;
    let profile_digest = attached_profile_digest(&profile, &profile_path)?;
    let facts = WorkItemScaffoldFacts {
        repository_id: profile.repository_id.clone(),
        base_revision: snapshot.head.clone().unwrap_or_else(|| "unborn".into()),
        project_profile_digest: profile_digest,
        repository_snapshot_digest: snapshot_digest(&snapshot)?,
    };
    let now = now();
    let mut contract = serde_json::json!({
        "protocolVersion": 1,
        "repositoryId": facts.repository_id,
        "workItemId": input.work_item_id,
        "mode": input.mode,
        "state": input.state,
        "intent": input.intent,
        "goal": input.goal,
        "scope": input.scope,
        "outOfScope": input.options.out_of_scope.clone(),
        "risk": input.options.risk.clone(),
        "authority": input.options.authority.clone(),
        "acceptanceCriteria": input.options.acceptance_criteria.clone(),
        "requiredEvidenceClasses": input.options.required_evidence_classes.clone(),
        "sources": [],
        "verification": verification_commands(&root, input.options),
        "baseRevision": facts.base_revision,
        "projectProfileDigest": facts.project_profile_digest,
        "repositorySnapshotDigest": facts.repository_snapshot_digest,
        "createdAt": now,
    });
    let mut summary = serde_json::json!({
        "protocolVersion": 1,
        "repositoryId": facts.repository_id,
        "workItemId": input.work_item_id,
        "mode": input.mode,
        "state": input.state,
        "changedPaths": snapshot.changed_paths,
        "checkpointCount": 0,
        "preflightState": "not_run",
        "createdAt": now,
        "updatedAt": now,
    });
    apply_initial_scenarios(&mut contract, &mut summary, input.options);
    if input.state == "implementation_active" {
        summary["lifecycleFacts"]["start"] = start_lifecycle_fact(
            &super::usage::lifecycle_now(),
            input.runtime,
            input.development_base,
        );
    }
    let active = ai.join("work-items/active");
    let archive = ai.join("work-items/archive");
    for directory in [&active, &archive] {
        fs::create_dir_all(directory).map_err(|source| ObserverError::Read {
            path: directory.clone(),
            source,
        })?;
    }
    let contract_path = active.join(format!("{}.contract.json", input.work_item_id));
    let summary_path = active.join(format!("{}.summary.json", input.work_item_id));
    let archive_path = archive.join(format!("{}.archive.json", input.work_item_id));
    let reservation_path = active.join(format!(".{}.scaffold.reserve", input.work_item_id));
    let mut reservation_file = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&reservation_path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ObserverError::State {
                path: reservation_path,
                message: "work item already exists or scaffold reservation is active".into(),
            });
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: reservation_path,
                source,
            });
        }
    };
    if let Err(source) = reservation_file
        .write_all(b"ai-cockpit work-item scaffold reservation\n")
        .and_then(|()| reservation_file.sync_all())
    {
        drop(reservation_file);
        let _ = fs::remove_file(&reservation_path);
        return Err(ObserverError::Read {
            path: reservation_path,
            source,
        });
    }
    drop(reservation_file);
    let mut reservation = WorkItemScaffoldReservation {
        reservation_path,
        contract_path: contract_path.clone(),
        summary_path: summary_path.clone(),
        contract_created: false,
        summary_created: false,
        committed: false,
    };
    if [contract_path.clone(), summary_path.clone(), archive_path]
        .iter()
        .any(|path| path.exists())
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "work item already exists".into(),
        });
    }
    atomic_json(&contract_path, &contract)?;
    reservation.mark_contract_created();
    atomic_json(&summary_path, &summary)?;
    reservation.mark_summary_created();
    reservation.commit();
    Ok(CreatedWorkItemScaffold {
        contract_path: contract_path.to_string_lossy().into_owned(),
        facts,
    })
}

struct CheckpointObservation {
    contract_path: PathBuf,
    contract: Contract,
    snapshot: RepositorySnapshot,
    current_snapshot_digest: String,
    current_contract_digest: String,
}

fn checkpoint_observe(
    root: &Path,
    work_item_id: &str,
) -> Result<CheckpointObservation, ObserverError> {
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let git = cockpit_git::GitRepository::discover(root).map_err(|error| ObserverError::State {
        path: root.to_path_buf(),
        message: error.to_string(),
    })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.to_path_buf(),
        message: error.to_string(),
    })?;
    let current_snapshot_digest = snapshot_digest(&snapshot)?.to_string();
    let current_contract_digest = contract_digest(&contract_path)?.to_string();
    Ok(CheckpointObservation {
        contract_path,
        contract,
        snapshot,
        current_snapshot_digest,
        current_contract_digest,
    })
}

fn checkpoint_governance_checks(
    root: &Path,
    summary_path: &Path,
    summary: &serde_json::Value,
    preflight_state: &str,
    observation: &CheckpointObservation,
) -> Result<(), ObserverError> {
    if summary["preflightRepositorySnapshotDigest"]
        .as_str()
        .is_none_or(|value| value != observation.current_snapshot_digest)
    {
        return Err(ObserverError::State {
            path: summary_path.to_path_buf(),
            message: "checkpoint requires a preflight result for the current repository snapshot"
                .into(),
        });
    }
    if summary["preflightContractDigest"]
        .as_str()
        .is_none_or(|value| value != observation.current_contract_digest)
    {
        return Err(ObserverError::State {
            path: summary_path.to_path_buf(),
            message: "checkpoint requires a preflight result for the current contract".into(),
        });
    }
    require_green_or_yellow_preflight_governance(
        root,
        &observation.contract_path,
        &observation.contract,
        &observation.snapshot,
        preflight_state,
    )?;
    if summary
        .get("verification")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|entries| !entries.is_empty())
    {
        return Err(ObserverError::State {
            path: summary_path.to_path_buf(),
            message: "before_edit checkpoint must be recorded before required verification".into(),
        });
    }
    Ok(())
}

pub fn checkpoint_work_item(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    checkpoint_work_item_with_context(root, work_item_id, None, None)
}

pub fn checkpoint_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    checkpoint_work_item_with_context(root, work_item_id, Some(runtime), caller)
}

fn checkpoint_work_item_with_context(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle = acquire_lifecycle_lock(&root, work_item_id)?;
    if let Some(runtime) = runtime {
        super::task_authorization::require_task_caller(
            &root,
            work_item_id,
            "checkpoint",
            runtime,
            caller,
        )?;
    } else {
        super::task_authorization::reject_legacy_task_write(&root, work_item_id)?;
    }
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value = read_json(&path)?;
    let count = summary["checkpointCount"].as_u64().unwrap_or(0);
    if count != 0 {
        return Err(ObserverError::State {
            path: path.clone(),
            message: "work item already has a checkpoint; duplicate checkpoint is not allowed"
                .into(),
        });
    }
    let state = summary["state"].as_str().unwrap_or("");
    if state != "implementation_active" {
        return Err(ObserverError::State {
            path: path.clone(),
            message: format!(
                "checkpoint is invalid from state {state:?}; expected implementation_active"
            ),
        });
    }
    let preflight_state = summary["preflightState"].as_str().unwrap_or("").to_string();
    if !matches!(preflight_state.as_str(), "green" | "yellow") {
        return Err(ObserverError::State {
            path: path.clone(),
            message: format!(
                "checkpoint requires a recorded non-red preflight result (state={preflight_state:?})"
            ),
        });
    }
    let observation = checkpoint_observe(&root, work_item_id)?;
    checkpoint_governance_checks(&root, &path, &summary, &preflight_state, &observation)?;
    let timestamp = now();
    if observation.contract.checkpoint_policy.is_some() {
        append_checkpoint_evidence(
            &mut summary,
            &root,
            &observation.contract,
            "before_edit",
            &observation.snapshot,
            &observation.current_contract_digest,
            0,
            &timestamp,
        )?;
    }
    summary["checkpointCount"] = 1.into();
    summary["state"] = "checkpointed".into();
    summary["checkpointAt"] = timestamp.clone().into();
    summary["checkpointContractDigest"] = observation.current_contract_digest.into();
    summary["checkpointRepositorySnapshotDigest"] = observation.current_snapshot_digest.into();
    summary["updatedAt"] = timestamp.clone().into();
    atomic_json(&path, &summary)?;
    Ok(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "checkpointed".into(),
        timestamp,
        start_advisory: None,
    })
}

fn checkpoint_required_check_names(contract: &Contract) -> Vec<String> {
    let mut checks = required_verification_checks(contract);
    if let Some(policy) = contract.checkpoint_policy.as_ref() {
        checks.extend(policy.required_checks.iter().cloned());
    }
    checks.sort();
    checks.dedup();
    checks
}

fn checkpoint_passed_check_count(contract: &Contract, summary: &serde_json::Value) -> u64 {
    let names = checkpoint_required_check_names(contract);
    names
        .iter()
        .filter(|name| {
            summary
                .get("verification")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|items| {
                    items.iter().any(|item| {
                        item.get("check").and_then(serde_json::Value::as_str) == Some(name.as_str())
                            && item.get("result").and_then(serde_json::Value::as_str)
                                == Some("passed")
                    })
                })
        })
        .count() as u64
}

#[allow(clippy::too_many_arguments)]
fn append_checkpoint_evidence(
    summary: &mut serde_json::Value,
    root: &Path,
    contract: &Contract,
    stage: &str,
    snapshot: &RepositorySnapshot,
    contract_hash: &str,
    required_checks_passed: u64,
    recorded_at: &str,
) -> Result<(), ObserverError> {
    let evidence = summary
        .as_object_mut()
        .expect("Work Item Summary is an object")
        .entry("checkpointEvidence")
        .or_insert_with(|| serde_json::json!([]));
    let entries = evidence
        .as_array_mut()
        .ok_or_else(|| ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "checkpointEvidence must be an array".into(),
        })?;
    if entries
        .iter()
        .any(|item| item.get("stage").and_then(serde_json::Value::as_str) == Some(stage))
    {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: format!("checkpointEvidence stage {stage} is already recorded"),
        });
    }
    let required_checks = checkpoint_required_check_names(contract);
    entries.push(serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": repository_id(root),
        "workItemId": contract.work_item_id,
        "stage": stage,
        "recorded": true,
        "contractHash": contract_hash,
        "repositorySnapshotDigest": snapshot_digest(snapshot)?,
        "acceptanceCount": contract.acceptance_criteria.len(),
        "unknownCount": contract.unknowns.len(),
        "requiredChecks": required_checks.len(),
        "requiredChecksPassed": required_checks_passed,
        "recordedAt": recorded_at,
    }));
    Ok(())
}

fn synchronize_scenario_coverage_projection(
    contract: &Contract,
    summary: &mut serde_json::Value,
) -> bool {
    let Some(contract_entries) = contract
        .scenario_coverage
        .as_ref()
        .and_then(serde_json::Value::as_array)
    else {
        return false;
    };
    let existing_entries = summary
        .get("scenarioCoverage")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default();
    let projected = contract_entries
        .iter()
        .map(|contract_entry| {
            let name = contract_entry
                .get("scenario")
                .and_then(serde_json::Value::as_str);
            existing_entries
                .iter()
                .find(|summary_entry| {
                    summary_entry
                        .get("scenario")
                        .and_then(serde_json::Value::as_str)
                        == name
                })
                .cloned()
                .unwrap_or_else(|| {
                    let mut entry = contract_entry.clone();
                    entry["status"] = serde_json::json!("unverified");
                    entry["evidence"] = serde_json::json!([]);
                    entry
                })
        })
        .collect();
    let projected = serde_json::Value::Array(projected);
    if summary.get("scenarioCoverage") == Some(&projected) {
        return false;
    }
    summary["scenarioCoverage"] = projected;
    true
}

pub(crate) fn validate_contract_amendment_revalidation_ready(
    root: &Path,
    work_item_id: &str,
    summary: &serde_json::Value,
) -> Result<(), ObserverError> {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let checkpoint_count = summary
        .get("checkpointCount")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_default();
    if checkpoint_count == 0 {
        return Ok(());
    }
    let Some(evidence) = summary
        .get("checkpointEvidence")
        .and_then(serde_json::Value::as_array)
    else {
        for (field, message) in [
            (
                "checkpointContractDigest",
                "contract amendment requires a legacy checkpoint Contract digest",
            ),
            (
                "checkpointRepositorySnapshotDigest",
                "contract amendment requires a legacy checkpoint snapshot digest",
            ),
            (
                "checkpointAt",
                "contract amendment requires a legacy checkpoint timestamp",
            ),
        ] {
            if summary
                .get(field)
                .and_then(serde_json::Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
            {
                return Err(ObserverError::State {
                    path: summary_path,
                    message: message.into(),
                });
            }
        }
        if checkpoint_count != 1 {
            return Err(ObserverError::State {
                path: summary_path,
                message: "contract amendment requires exactly one legacy checkpoint".into(),
            });
        }
        return Ok(());
    };
    let before_edit = evidence
        .iter()
        .find(|entry| entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_edit"))
        .cloned()
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "contract amendment requires a before_edit checkpoint".into(),
        })?;
    serde_json::from_value::<CheckpointEvidence>(before_edit).map_err(|error| {
        ObserverError::State {
            path: summary_path.clone(),
            message: format!("before_edit checkpoint is malformed: {error}"),
        }
    })?;
    if evidence.iter().any(|entry| {
        entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_finish")
    }) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "contract amendment after before_finish requires a recovery Work Item".into(),
        });
    }
    Ok(())
}

pub fn revalidate_contract_amendment(
    root: &Path,
    work_item_id: &str,
    reason: &str,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if reason.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "contract amendment reason must not be empty".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let contract = read_contract(&contract_path)?;
    let mut summary = read_json(&summary_path)?;
    let scenario_projection_repaired =
        synchronize_scenario_coverage_projection(&contract, &mut summary);
    if !summary
        .get("checkpointEvidence")
        .is_some_and(serde_json::Value::is_array)
    {
        let legacy_contract_hash = summary
            .get("checkpointContractDigest")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires a legacy checkpoint Contract digest".into(),
            })?;
        let legacy_snapshot_digest = summary
            .get("checkpointRepositorySnapshotDigest")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires a legacy checkpoint snapshot digest".into(),
            })?;
        let recorded_at = summary
            .get("checkpointAt")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires a legacy checkpoint timestamp".into(),
            })?;
        if summary["checkpointCount"] != serde_json::json!(1) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires exactly one legacy checkpoint".into(),
            });
        }
        summary["checkpointEvidence"] = serde_json::json!([{
            "schemaVersion": 1,
            "repositoryId": repository_id(&root),
            "workItemId": work_item_id,
            "stage": "before_edit",
            "recorded": true,
            "contractHash": legacy_contract_hash,
            "repositorySnapshotDigest": legacy_snapshot_digest,
            "acceptanceCount": contract.acceptance_criteria.len(),
            "unknownCount": contract.unknowns.len(),
            "requiredChecks": 0,
            "requiredChecksPassed": 0,
            "recordedAt": recorded_at,
        }]);
    }
    let evidence = summary
        .get("checkpointEvidence")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "contract amendment requires typed checkpointEvidence".into(),
        })?;
    let before_edit = evidence
        .iter()
        .find(|entry| entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_edit"))
        .cloned()
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "contract amendment requires a before_edit checkpoint".into(),
        })?;
    let before_edit: CheckpointEvidence =
        serde_json::from_value(before_edit).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: format!("before_edit checkpoint is malformed: {error}"),
        })?;
    if evidence.iter().any(|entry| {
        entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_finish")
    }) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "contract amendment after before_finish requires a recovery Work Item".into(),
        });
    }
    let amendment_hashes = evidence
        .iter()
        .filter(|entry| {
            entry.get("stage").and_then(serde_json::Value::as_str)
                == Some("contract_amendment_revalidation")
        })
        .map(|entry| {
            serde_json::from_value::<CheckpointEvidence>(entry.clone()).map_err(|error| {
                ObserverError::State {
                    path: summary_path.clone(),
                    message: format!("contract amendment checkpoint is malformed: {error}"),
                }
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let previous_contract_hash = amendment_hashes
        .last()
        .map(|entry| entry.contract_hash.clone())
        .unwrap_or_else(|| before_edit.contract_hash.clone());
    let current_contract_hash = contract_digest(&contract_path)?.to_string();
    if current_contract_hash == previous_contract_hash {
        if scenario_projection_repaired {
            atomic_json(&summary_path, &summary)?;
            return Ok(serde_json::json!({
                "schemaVersion": 1,
                "repositoryId": repository_id(&root),
                "workItemId": work_item_id,
                "stage": "contract_amendment_projection_reconciliation",
                "recorded": true,
                "contractHash": current_contract_hash,
                "reason": reason.trim(),
                "recordedAt": now(),
            }));
        }
        return Err(ObserverError::State {
            path: contract_path,
            message: "contract amendment must change Contract bytes".into(),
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
    let required_checks = checkpoint_required_check_names(&contract);
    let required_checks_passed = checkpoint_passed_check_count(&contract, &summary);
    let verification_started =
        contract_amendment_verification_started(&root, work_item_id, &summary);
    let record = serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": repository_id(&root),
        "workItemId": work_item_id,
        "stage": "contract_amendment_revalidation",
        "recorded": true,
        "contractHash": current_contract_hash.clone(),
        "repositorySnapshotDigest": snapshot_digest(&snapshot)?,
        "acceptanceCount": contract.acceptance_criteria.len(),
        "unknownCount": contract.unknowns.len(),
        "requiredChecks": required_checks.len(),
        "requiredChecksPassed": 0,
        "originalBeforeEditContractHash": before_edit.contract_hash,
        "previousContractHash": previous_contract_hash,
        "reason": reason.trim(),
        "verificationStarted": verification_started,
        "invalidatedRequiredChecks": if verification_started { required_checks.clone() } else { Vec::new() },
        "requiredChecksPassedAtAmendment": if verification_started { Some(required_checks_passed) } else { None },
        "recordedAt": now(),
    });
    let entries = summary
        .get_mut("checkpointEvidence")
        .and_then(serde_json::Value::as_array_mut)
        .expect("checkpointEvidence was validated as an array");
    entries.push(record.clone());
    if summary["state"] == serde_json::json!("finish_ready") {
        preserve_task_outcome_projection_predecessor(&root, work_item_id, &mut summary)?;
        summary["state"] = "checkpointed".into();
        if let Some(object) = summary.as_object_mut() {
            object.remove("failedGate");
            object.remove("recoveryCondition");
            object.remove("outcomeState");
        }
    }
    summary["preflightState"] = "not_run".into();
    summary["verificationInvalidatedByContractAmendment"] = serde_json::json!({
        "contractHash": current_contract_hash,
        "invalidatedRequiredChecks": if verification_started { required_checks } else { Vec::new() },
        "recordedAt": now(),
    });
    if summary["recoveryRetryPending"] == serde_json::json!(true) {
        summary["recoveryRetryContractDigest"] = serde_json::json!(current_contract_hash);
    }
    atomic_json(&summary_path, &summary)?;
    Ok(record)
}

pub(crate) fn contract_amendment_verification_started(
    root: &Path,
    work_item_id: &str,
    summary: &serde_json::Value,
) -> bool {
    let formal_evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    summary
        .get("verification")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                matches!(
                    entry.get("result").and_then(serde_json::Value::as_str),
                    Some("passed" | "failed" | "warning" | "blocked")
                )
            })
        })
        || fs::symlink_metadata(&formal_evidence_path).is_ok()
}

pub fn amend_work_item_contract(
    root: &Path,
    work_item_id: &str,
    input: &serde_json::Value,
    reason: &str,
) -> Result<serde_json::Value, ObserverError> {
    let executable = std::env::current_exe().map_err(|source| ObserverError::Read {
        path: PathBuf::from("current-executable"),
        source,
    })?;
    let executable_bytes =
        super::read_governance_bytes(&executable).map_err(|source| ObserverError::Read {
            path: executable.clone(),
            source,
        })?;
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(&executable_bytes),
    };
    amend_work_item_contract_with_runtime(root, work_item_id, input, reason, &runtime)
}

pub fn amend_work_item_contract_with_runtime(
    root: &Path,
    work_item_id: &str,
    input: &serde_json::Value,
    reason: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let typed_request =
        crate::contract_amendment::typed_request_from_value(input).map_err(|error| {
            ObserverError::State {
                path: root.join(".ai/work-items/active"),
                message: format!("invalid typed Contract amendment request: {error}"),
            }
        })?;
    let effective_reason = typed_request
        .as_ref()
        .map_or_else(|| reason.to_owned(), |request| request.reason.clone());
    if effective_reason.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "contract amendment reason must not be empty".into(),
        });
    }
    if typed_request
        .as_ref()
        .is_some_and(|request| !reason.trim().is_empty() && reason.trim() != request.reason.trim())
    {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "typed request reason conflicts with the amendment reason argument".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_json(&path)?;
    let is_legacy = typed_request.is_none();
    let request = match typed_request {
        Some(request) => request,
        None => crate::contract_amendment::legacy_request_from_value(
            &contract,
            input,
            &effective_reason,
        )
        .map_err(|message| ObserverError::State {
            path: path.clone(),
            message,
        })?,
    };
    let legacy_input_digest = if is_legacy {
        Some(
            cockpit_protocol::digest_json(&serde_json::json!({
                "input": input,
                "reason": effective_reason,
            }))
            .map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?,
        )
    } else {
        None
    };
    let receipt = crate::contract_amendment::apply_work_item_contract_amendment_with_legacy_input(
        &root,
        work_item_id,
        &request,
        runtime,
        legacy_input_digest,
    )?;
    let mut value = serde_json::to_value(receipt).map_err(|error| ObserverError::State {
        path,
        message: error.to_string(),
    })?;
    value["stage"] = serde_json::json!(if value["checkpointed"] == serde_json::json!(true) {
        "contract_amendment_revalidation"
    } else {
        "pre_checkpoint_contract_declaration"
    });
    value["recorded"] = serde_json::json!(true);
    value["contractHash"] = value["newContractDigest"].clone();
    Ok(value)
}

pub fn apply_work_item_contract_amendment(
    root: &Path,
    work_item_id: &str,
    request: &cockpit_protocol::ContractAmendmentRequest,
    runtime: &RuntimeContext,
) -> Result<crate::contract_amendment::ContractAmendmentReceipt, ObserverError> {
    crate::contract_amendment::apply_work_item_contract_amendment(
        root,
        work_item_id,
        request,
        runtime,
    )
}

pub fn preflight_work_item(
    root: &Path,
    contract_path: &Path,
) -> Result<GovernanceDecision, ObserverError> {
    Ok(preflight_work_item_report(root, contract_path)?.decision)
}

pub fn preflight_work_item_report(
    root: &Path,
    contract_path: &Path,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_internal(root, contract_path, None, None)
}

pub fn preflight_work_item_with_runtime(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
) -> Result<GovernanceDecision, ObserverError> {
    Ok(preflight_work_item_with_runtime_report(root, contract_path, runtime)?.decision)
}

pub fn preflight_work_item_with_runtime_report(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_with_caller(root, contract_path, runtime, None)
}

pub fn preflight_work_item_with_task_authorization(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
    caller: &cockpit_protocol::TaskAuthorizationCaller,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_with_caller(root, contract_path, runtime, Some(caller))
}

pub fn preflight_work_item_with_caller(
    root: &Path,
    contract_path: &Path,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<PreflightResult, ObserverError> {
    preflight_work_item_internal(root, contract_path, Some(runtime), caller)
}

pub fn preflight_activation_recovery_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<PreflightResult, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let unavailable = || {
        ObserverError::State {
        path: contract_path.clone(),
        message: "Work Item ID preflight requires a current, exact activation recovery awaiting Contract review".into(),
    }
    };
    let paths_available = || -> Result<bool, ObserverError> {
        Ok(is_regular_non_symlink(&contract_path)?
            && is_regular_non_symlink(&summary_path)?
            && fs::canonicalize(&contract_path)
                .as_ref()
                .is_ok_and(|path| path == &contract_path)
            && fs::canonicalize(&summary_path)
                .as_ref()
                .is_ok_and(|path| path == &summary_path))
    };
    if !paths_available()? {
        return Err(unavailable());
    }
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    if !paths_available()? {
        return Err(unavailable());
    }
    let contract = read_json(&contract_path)?;
    let digest =
        cockpit_protocol::digest_json(&contract).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    let summary = read_json(&summary_path)?;
    let Some((request, _)) = super::contract_amendment::activation_recovery_needs_fresh_review(
        &root,
        work_item_id,
        &digest,
        &summary,
    )?
    else {
        return Err(unavailable());
    };
    if request.work_item_id != work_item_id
        || request.contract_digest != digest
        || request.repository_id != repository_id(&root).to_string()
        || request.runtime != *runtime
        || request.owner != super::contract_amendment::observed_activation_owner(&root)?
    {
        return Err(unavailable());
    }
    preflight_work_item_internal_unlocked(
        &root,
        &contract_path,
        work_item_id,
        Some(runtime),
        caller,
    )
}

fn preflight_work_item_internal(
    root: &Path,
    contract_path: &Path,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<PreflightResult, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract_path = if contract_path.is_absolute() {
        contract_path.to_path_buf()
    } else {
        root.join(contract_path)
    };
    let requested_contract = read_contract(&contract_path)?;
    let work_item_id = requested_contract.work_item_id.clone();
    let active = root.join(".ai/work-items/active");
    let active_contract = active.join(format!("{work_item_id}.contract.json"));
    let active_summary = active.join(format!("{work_item_id}.summary.json"));
    let _lifecycle_lock = if active_contract.is_file() && active_summary.is_file() {
        Some(acquire_lifecycle_lock(&root, &work_item_id)?)
    } else {
        None
    };
    if current_runtime.is_none() {
        super::task_authorization::reject_legacy_task_write(&root, &work_item_id)?;
    }
    preflight_work_item_internal_unlocked(
        &root,
        &contract_path,
        &work_item_id,
        current_runtime,
        caller,
    )
}

fn preflight_work_item_internal_unlocked(
    root: &Path,
    contract_path: &Path,
    expected_work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<PreflightResult, ObserverError> {
    let contract = read_contract(contract_path)?;
    if contract.work_item_id != expected_work_item_id {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: "preflight Contract identity changed while waiting for the lifecycle lock"
                .into(),
        });
    }
    validate_required_evidence_classes(&contract.required_evidence_classes).map_err(|message| {
        ObserverError::State {
            path: contract_path.to_path_buf(),
            message,
        }
    })?;
    let repository_context = RepositoryExecutionContext::capture(root)?;
    let observation_context = repository_context.observe_phase_with_contract_uncached(
        ObservationPhase::BeforeGovernance,
        current_runtime,
        contract_path,
    )?;
    let snapshot = observation_context.snapshot().clone();
    let mut raw_decision = governance_decision_for_pre_execution_boundary(
        root,
        &contract,
        &snapshot,
        current_runtime,
        Some(&observation_context),
    )?;
    let material_summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{}.summary.json", contract.work_item_id));
    super::material_review::apply_material_review_gate_to_decision(
        root,
        &contract,
        &material_summary_path,
        &mut raw_decision,
    );
    let decision = super::apply_current_preflight_review_evidence(
        root,
        &contract,
        raw_decision.clone(),
        false,
        current_runtime,
    )?;
    let execution_checklist = super::execution_checklist::observed_execution_checklist(
        root,
        &contract,
        &snapshot,
        current_runtime,
    );
    observation_context.validate_current()?;

    let mut changed_paths = Vec::new();
    let active = root.join(".ai/work-items/active");
    let active_contract = active.join(format!("{}.contract.json", contract.work_item_id));
    let summary_path = active.join(format!("{}.summary.json", contract.work_item_id));
    if active_contract.is_file() && summary_path.is_file() {
        let active_contract =
            fs::canonicalize(&active_contract).map_err(|source| ObserverError::Read {
                path: active_contract.clone(),
                source,
            })?;
        let requested_contract =
            fs::canonicalize(contract_path).map_err(|source| ObserverError::Read {
                path: contract_path.to_path_buf(),
                source,
            })?;
        if active_contract != requested_contract {
            return Err(ObserverError::State {
                path: contract_path.to_path_buf(),
                message: "preflight contract is not the active Work Item contract".into(),
            });
        }
        let mut summary: serde_json::Value = read_json(&summary_path)?;
        if let Some(runtime) = current_runtime {
            super::require_current_action_admission_with_caller(
                root,
                &contract.work_item_id,
                "run_preflight",
                runtime,
                caller,
            )?;
        }
        require_current_retry_recovery_binding(
            root,
            &contract.work_item_id,
            &summary,
            current_runtime,
        )?;
        let current_state = summary["state"].as_str().unwrap_or("");
        if current_state == "not_ready" {
            if update_preflight_summary(
                &summary_path,
                &active_contract,
                &mut summary,
                &decision,
                &raw_decision,
                &snapshot,
            )? {
                changed_paths.push(format!(
                    ".ai/work-items/active/{}.summary.json",
                    contract.work_item_id
                ));
            }
            return Ok(PreflightResult {
                decision,
                changed_paths,
                execution_checklist,
                action_admission: current_runtime
                    .map(|runtime| {
                        super::work_item_status_snapshot_with_runtime(
                            root,
                            &contract.work_item_id,
                            runtime,
                        )
                    })
                    .transpose()?,
            });
        }
        if !matches!(
            current_state,
            "implementation_active" | "checkpointed" | "finish_ready"
        ) {
            return Err(ObserverError::State {
                path: summary_path,
                message: format!(
                    "preflight is invalid from state {current_state:?}; expected implementation_active, checkpointed, or finish_ready"
                ),
            });
        }
        if update_preflight_summary(
            &summary_path,
            &active_contract,
            &mut summary,
            &decision,
            &raw_decision,
            &snapshot,
        )? {
            changed_paths.push(format!(
                ".ai/work-items/active/{}.summary.json",
                contract.work_item_id
            ));
        }
    }
    Ok(PreflightResult {
        decision,
        changed_paths,
        execution_checklist,
        action_admission: if active_contract.is_file() && summary_path.is_file() {
            current_runtime
                .map(|runtime| {
                    super::work_item_status_snapshot_with_runtime(
                        root,
                        &contract.work_item_id,
                        runtime,
                    )
                })
                .transpose()?
        } else {
            None
        },
    })
}

fn update_preflight_summary(
    summary_path: &Path,
    active_contract: &Path,
    summary: &mut serde_json::Value,
    decision: &GovernanceDecision,
    raw_decision: &GovernanceDecision,
    snapshot: &RepositorySnapshot,
) -> Result<bool, ObserverError> {
    let mut decision_value =
        serde_json::to_value(raw_decision).map_err(|error| ObserverError::State {
            path: active_contract.to_path_buf(),
            message: error.to_string(),
        })?;
    if let Some(request_digest) = summary["activationRecovery"]["requestDigest"].as_str() {
        decision_value = serde_json::json!({
            "governanceDecision":decision_value,
            "activationRecoveryRequestDigest":request_digest,
        });
    }
    let root = active_contract
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(|| ObserverError::State {
            path: active_contract.into(),
            message: "invalid active Contract path".into(),
        })?;
    let contract = read_contract(active_contract)?;
    let digest = contract_digest(active_contract)?;
    if let Some(binding) =
        super::contract_amendment::resource_transition_resource_preflight_binding(
            root,
            &contract.work_item_id,
            &digest,
        )?
    {
        decision_value =
            serde_json::json!({"governanceDecision":decision_value,"resourceTransition":binding});
        super::contract_amendment::resource_transition_record_preflight_proof(
            root,
            &contract.work_item_id,
            &digest,
            &snapshot_digest(snapshot)?,
            &decision_value,
        )?;
    }
    let next_fields = [
        (
            "preflightState",
            serde_json::Value::String(decision_state_name(decision.state.clone()).into()),
        ),
        (
            "preflightDecisionDigest",
            serde_json::Value::String(
                cockpit_protocol::digest_json(&decision_value)
                    .map_err(|error| ObserverError::State {
                        path: active_contract.to_path_buf(),
                        message: error.to_string(),
                    })?
                    .to_string(),
            ),
        ),
        (
            "preflightRepositorySnapshotDigest",
            serde_json::Value::String(snapshot_digest(snapshot)?.to_string()),
        ),
        (
            "preflightContractDigest",
            serde_json::Value::String(contract_digest(active_contract)?.to_string()),
        ),
    ];
    let mut changed = next_fields
        .iter()
        .any(|(key, value)| summary.get(*key) != Some(value));
    if summary["activationRecovery"]["requestDigest"].is_string()
        && decision.review_state.as_deref() == Some("needs_human_confirmation")
    {
        let binding = serde_json::json!({
            "contractDigest":contract_digest(active_contract)?,
            "preflightDecisionDigest":cockpit_protocol::digest_json(&decision_value)
                .map_err(|error| ObserverError::State { path: summary_path.into(), message: error.to_string() })?,
            "repositorySnapshotDigest":snapshot_digest(snapshot)?,
        });
        changed |= summary["activationRecovery"]["reviewRequest"] != binding;
        summary["activationRecovery"]["reviewRequest"] = binding;
    }
    if !changed {
        return Ok(false);
    }
    for (key, value) in next_fields {
        summary[key] = value;
    }
    summary["preflightAt"] = now().into();
    atomic_json(summary_path, summary)?;
    Ok(true)
}

pub(super) fn decision_state_name(state: DecisionState) -> &'static str {
    match state {
        DecisionState::Green => "green",
        DecisionState::Yellow => "yellow",
        DecisionState::Red => "red",
    }
}

pub(super) fn contract_digest(path: &Path) -> Result<Digest, ObserverError> {
    let contract: serde_json::Value = read_json(path)?;
    super::canonical_contract_digest(&contract).map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

pub(super) fn contract_digest_for_evidence(
    root: &Path,
    contract: &cockpit_protocol::Contract,
) -> Result<Digest, ObserverError> {
    let active = root
        .join(".ai/work-items/active")
        .join(format!("{}.contract.json", contract.work_item_id));
    let path = if active.is_file() {
        active
    } else {
        root.join(".ai/work-items/archive")
            .join(format!("{}.contract.json", contract.work_item_id))
    };
    contract_digest(&path)
}

fn require_green_or_yellow_preflight_governance(
    root: &Path,
    contract_path: &Path,
    contract: &cockpit_protocol::Contract,
    snapshot: &RepositorySnapshot,
    preflight_state: &str,
) -> Result<(), ObserverError> {
    let decision =
        governance_decision_for_pre_execution_boundary(root, contract, snapshot, None, None)?;
    let decision =
        super::apply_current_preflight_review_evidence(root, contract, decision, false, None)?;
    if decision
        .unknowns
        .iter()
        .any(|code| code == "preflight_decision_evidence_corrected")
    {
        return Err(ObserverError::State {
            path: contract_path.into(),
            message: "preflight_decision_evidence_corrected: run preflight and record a fresh decision before checkpoint".into(),
        });
    }
    let current_state = decision_state_name(decision.state.clone());
    if current_state == "red" || preflight_state == "red" {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!(
                "checkpoint requires a non-red governance result (preflight={preflight_state}, current={})",
                current_state
            ),
        });
    }
    if preflight_state == "yellow"
        && matches!(
            decision.review_state.as_deref(),
            Some("needs_human_confirmation")
        )
    {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message:
                "checkpoint requires human confirmation for an incomplete or uncertain Contract"
                    .into(),
        });
    }
    Ok(())
}

pub fn finish_work_item(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    finish_work_item_internal(root, work_item_id, None, None)
}

pub fn finish_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    finish_work_item_internal(root, work_item_id, Some(runtime), None)
}

pub fn finish_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    finish_work_item_internal(root, work_item_id, Some(runtime), caller)
}

fn snapshot_finish_artifact(path: &Path) -> Result<Option<Vec<u8>>, ObserverError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
            super::read_governance_bytes(path)
                .map(Some)
                .map_err(|source| ObserverError::Read {
                    path: path.into(),
                    source,
                })
        }
        Ok(_) => Err(ObserverError::State {
            path: path.into(),
            message: "existing finish artifact is not a regular file".into(),
        }),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ObserverError::Read {
            path: path.into(),
            source,
        }),
    }
}

fn restore_finish_artifacts(artifacts: &[(PathBuf, Option<Vec<u8>>)]) -> Result<(), ObserverError> {
    for (path, original) in artifacts.iter().rev() {
        if let Some(bytes) = original {
            atomic_write(path, bytes)?;
        } else if let Err(source) = fs::remove_file(path)
            && source.kind() != std::io::ErrorKind::NotFound
        {
            return Err(ObserverError::Read {
                path: path.clone(),
                source,
            });
        }
    }
    Ok(())
}

fn finish_work_item_internal(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let canonical_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&canonical_root, work_item_id)?;
    if let Some(runtime) = current_runtime {
        super::task_authorization::require_task_caller(
            &canonical_root,
            work_item_id,
            "finish",
            runtime,
            caller,
        )?;
    } else {
        super::task_authorization::reject_legacy_task_write(&canonical_root, work_item_id)?;
    }
    let result =
        finish_work_item_internal_unlocked(&canonical_root, work_item_id, current_runtime, caller);
    if let Err(error) = &result
        && let Err(persist_error) =
            persist_blocked_lifecycle_outcome(&canonical_root, work_item_id, error)
    {
        return Err(ObserverError::State {
            path: canonical_root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.outcome.json")),
            message: format!(
                "lifecycle gate failed: {error}; blocked Outcome persistence failed: {persist_error}"
            ),
        });
    }
    result
}

fn finish_work_item_internal_unlocked(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let mut summary: serde_json::Value = read_json(&summary_path)?;
    let summary_state = summary["state"].as_str().unwrap_or("");
    let retry_recovery_pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    let verification_recovery_reconciled =
        summary["verificationRecoveryReconciled"].as_str().is_some();
    require_current_retry_recovery_binding(&root, work_item_id, &summary, current_runtime)?;
    if summary_state != "checkpointed" {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: format!(
                "finish is invalid from state {summary_state:?}; expected checkpointed"
            ),
        });
    }
    if summary["checkpointCount"] != serde_json::json!(1) {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "finish requires exactly one checkpoint".into(),
        });
    }
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    super::material_review::require_material_review_gate(
        &root,
        &contract,
        &summary_path,
        "finish",
    )?;
    if let Some(runtime) = current_runtime {
        super::require_current_action_admission_with_caller(
            &root,
            work_item_id,
            "finish",
            runtime,
            caller,
        )?;
    }
    if contract.checkpoint_policy.is_some() {
        let current_contract_hash = contract_digest(&contract_path)?.to_string();
        if summary["checkpointContractDigest"] != serde_json::json!(current_contract_hash) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "finish requires a checkpoint for the current Contract".into(),
            });
        }
        let checkpoint_snapshot = summary["checkpointRepositorySnapshotDigest"]
            .as_str()
            .unwrap_or_default();
        let preflight_snapshot = summary["preflightRepositorySnapshotDigest"]
            .as_str()
            .unwrap_or_default();
        if checkpoint_snapshot.is_empty() || checkpoint_snapshot != preflight_snapshot {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "finish requires a checkpoint for the current repository snapshot".into(),
            });
        }
    }
    require_explicit_resource_finalization_plan(&contract, &contract_path, "finish")?;
    let original_summary = summary.clone();
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence = read_json(&evidence_path).map_err(|_| ObserverError::State {
        path: evidence_path.clone(),
        message: "finish requires a recorded verification receipt".into(),
    })?;
    if evidence["workItemId"].as_str() != Some(work_item_id)
        || evidence["passed"] != serde_json::Value::Bool(true)
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "verification receipt is not a passed receipt for this work item".into(),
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
    let current_digest = snapshot_digest(&snapshot)?;
    if summary["preflightRepositorySnapshotDigest"]
        .as_str()
        .is_none_or(|value| value != current_digest.as_str())
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "finish requires a green preflight result for the current repository snapshot"
                .into(),
        });
    }
    if evidence["repositorySnapshotDigest"] != serde_json::Value::String(current_digest.to_string())
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "verification receipt is stale for the current repository snapshot".into(),
        });
    }
    let projection_policy: cockpit_protocol::TaskOutcomeProjectionPolicy = serde_json::from_value(
        summary["taskOutcomeProjectionPolicy"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!(
            "finish requires a strict Task Outcome projection policy from verification: {error}"
        ),
    })?;
    let contract_hash = contract_digest(&contract_path)?;
    super::validate_task_outcome_projection_policy(
        &projection_policy,
        &contract.repository_id,
        work_item_id,
        &contract_hash,
        &current_digest,
    )
    .map_err(|message| ObserverError::State {
        path: summary_path.clone(),
        message,
    })?;
    if evidence["runtimeVersion"].as_str()
        != Some(projection_policy.producer_runtime_version.as_str())
        || serde_json::from_value::<Digest>(evidence["runtimeDigest"].clone()).ok()
            != Some(projection_policy.producer_runtime_digest.clone())
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "Task Outcome projection policy producer Runtime does not match the fixed verification receipt".into(),
        });
    }
    let controls = if let Some(runtime) = current_runtime {
        validate_work_item_governance_controls_with_runtime(&root, work_item_id, runtime)?
    } else {
        validate_work_item_governance_controls(&root, work_item_id)?
    };
    let governance_control_gaps = governance_controls_gaps_for_finish(&controls);
    if !governance_control_gaps.is_empty() {
        return Err(ObserverError::State {
            path: contract_path,
            message: format!(
                "Contract/Summary governance controls do not admit finish: {}",
                governance_control_gaps.join(", ")
            ),
        });
    }
    if verification_evidence_state(&root, &contract, &snapshot, false, current_runtime)?
        != EvidenceState::Complete
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "verification evidence is not a valid current receipt".into(),
        });
    }
    if summary["preflightState"] != serde_json::json!("green") {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "finish requires a green preflight result after verification".into(),
        });
    }
    if contract.checkpoint_policy.is_some() {
        let current_contract_hash = contract_digest(&contract_path)?.to_string();
        let has_before_finish = summary
            .get("checkpointEvidence")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|entries| {
                entries.iter().any(|entry| {
                    entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_finish")
                })
            });
        if !has_before_finish {
            let passed = checkpoint_passed_check_count(&contract, &summary);
            append_checkpoint_evidence(
                &mut summary,
                &root,
                &contract,
                "before_finish",
                &snapshot,
                &current_contract_hash,
                passed,
                &now(),
            )?;
            atomic_json(&summary_path, &summary)?;
        }
        if let Err(errors) = validate_checkpoint_evidence_bindings(
            &contract,
            &summary,
            &repository_id(&root).to_string(),
            &current_digest.to_string(),
            &current_contract_hash,
        ) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: format!("checkpoint evidence is invalid: {}", errors.join(", ")),
            });
        }
    }
    if let Some(runtime) = current_runtime {
        require_green_governance_with_runtime(
            &root,
            &contract_path,
            &contract,
            &snapshot,
            "finish",
            runtime,
        )?;
    } else {
        require_green_governance(&root, &contract_path, &contract, &snapshot, "finish")?;
    }
    let timestamp = super::usage::lifecycle_now();
    if let Some(object) = summary.as_object_mut() {
        object.remove("failedGate");
        object.remove("recoveryCondition");
        object.remove("outcomeState");
        object.remove("verificationRecoveryReconciled");
    }
    summary["state"] = "finish_ready".into();
    summary["updatedAt"] = timestamp.clone().into();
    summary["lifecycleFacts"]["finish"] = serde_json::json!({
        "eventType": "work_item_finished",
        "occurredAt": timestamp,
        "recordedAt": timestamp,
        "actorProvenance": "unknown",
    });
    if let Some(runtime) = current_runtime {
        summary["lifecycleFacts"]["finish"]["runtimeVersion"] =
            runtime.runtime_version.clone().into();
        summary["lifecycleFacts"]["finish"]["runtimeDigest"] =
            runtime.runtime_digest.to_string().into();
    }
    let evidence_ref = format!(".ai/evidence/{work_item_id}.verification.json");
    let task_report = task_outcome_report(TaskOutcomeReportInput {
        root: &root,
        contract_path: &contract_path,
        contract: &contract,
        summary: Some(&summary),
        snapshot_digest: snapshot_digest(&snapshot).ok(),
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        summary_text: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.",
        unknowns: &["user_visible_benefit_not_declared".into()],
        evidence_ref: &evidence_ref,
        failed_gate_override: None,
        recovery_condition_override: None,
        historical: false,
        usage_cutoff: Some(&timestamp),
        closed_usage_validation: None,
    })?;
    let replace_reports = retry_recovery_pending || verification_recovery_reconciled;
    let report_json_path = active.join(format!("{work_item_id}.task-report.json"));
    let report_markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let events_path = active.join(format!("{work_item_id}.events.jsonl"));
    let prior_artifacts = [
        report_json_path,
        report_markdown_path,
        outcome_path,
        events_path,
    ]
    .into_iter()
    .map(|path| snapshot_finish_artifact(&path).map(|bytes| (path, bytes)))
    .collect::<Result<Vec<_>, _>>()?;
    if !replace_reports
        && prior_artifacts[..2]
            .iter()
            .any(|(_, bytes)| bytes.is_some())
    {
        return Err(ObserverError::State {
            path: active,
            message: "Task Outcome report artifact already exists".into(),
        });
    }
    let (task_report_digest, task_report_markdown_digest) =
        match write_task_outcome_artifacts(&root, work_item_id, &task_report, replace_reports) {
            Ok(digests) => digests,
            Err(error) => {
                restore_finish_artifacts(&prior_artifacts)?;
                return Err(error);
            }
        };
    let projection_binding = cockpit_protocol::TaskOutcomeProjectionFinishBinding {
        schema_version: 1,
        projection_policy_digest: cockpit_protocol::digest_json(&projection_policy).map_err(
            |error| ObserverError::State {
                path: summary_path.clone(),
                message: error.to_string(),
            },
        )?,
        task_report_json_digest: task_report_digest.clone(),
        task_report_markdown_digest: task_report_markdown_digest.clone(),
    };
    summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"] =
        serde_json::to_value(&projection_binding).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    if let Err(error) = atomic_json(&summary_path, &summary) {
        restore_finish_artifacts(&prior_artifacts)?;
        return Err(error);
    }
    if retry_recovery_pending {
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryPending");
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryDecisionPath");
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryDecisionDigest");
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryContractDigest");
        if let Err(error) = atomic_json(&summary_path, &summary) {
            atomic_json(&summary_path, &original_summary)?;
            restore_finish_artifacts(&prior_artifacts)?;
            return Err(error);
        }
    }
    let outcome_v2 = OutcomeV2 {
        schema_version: 2,
        repository_id: contract.repository_id.clone(),
        work_item_id: work_item_id.into(),
        state: OutcomeState::Verified,
        decision_state: Some(DecisionState::Green),
        summary: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.".into(),
        acceptance_results: contract.acceptance_criteria.clone(),
        unknowns: vec!["user_visible_benefit_not_declared".into()],
        evidence_refs: vec![evidence_ref],
        human_benefit_report: HumanBenefitReport {
            state: OutcomeState::Unknown,
            user_visible_changes: Vec::new(),
            affected_users: Vec::new(),
            unknowns: vec!["user_visible_benefit_not_declared".into()],
            evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
        },
        task_outcome_report: Some(task_report.clone()),
        failed_gate: None,
        recovery_condition: None,
        recovery_decision: None,
        historical_status: None,
        governance_reasons: Vec::new(),
        finalization: None,
    };
    let mut outcome = serde_json::to_value(&outcome_v2).map_err(|error| ObserverError::State {
        path: active.join(format!("{work_item_id}.outcome.json")),
        message: error.to_string(),
    })?;
    outcome["protocolVersion"] = serde_json::json!(1);
    outcome["workItemId"] = serde_json::json!(work_item_id);
    outcome["state"] = serde_json::json!("finish_ready");
    outcome["verification"] = serde_json::json!({
        "status": "verified",
        "required": true,
        "evidencePath": format!(".ai/evidence/{work_item_id}.verification.json"),
    });
    outcome["evidenceDigest"] = cockpit_protocol::digest_json(&evidence)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?
        .to_string()
        .into();
    outcome["taskReportDigest"] = task_report_digest.to_string().into();
    outcome["taskReportMarkdownDigest"] = task_report_markdown_digest.to_string().into();
    outcome["createdAt"] = timestamp.clone().into();
    if let Err(error) = atomic_json(&prior_artifacts[2].0, &outcome) {
        atomic_json(&summary_path, &original_summary)?;
        restore_finish_artifacts(&prior_artifacts)?;
        return Err(error);
    }
    if let Err(error) = super::append_task_outcome_events_with_binding(
        &root,
        &contract,
        &task_report,
        retry_recovery_pending || verification_recovery_reconciled,
        Some(projection_binding),
    ) {
        atomic_json(&summary_path, &original_summary)?;
        restore_finish_artifacts(&prior_artifacts)?;
        return Err(error);
    }
    Ok(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "finish_ready".into(),
        timestamp,
        start_advisory: None,
    })
}

pub fn record_verification(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime_version: &str,
    runtime_digest: &Digest,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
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
    record_verification_with_snapshot(
        &root,
        work_item_id,
        receipt,
        runtime_version,
        runtime_digest,
        &snapshot,
    )
}

pub(super) const RECOVERY_DECISION_INVALID: &str = "recovery_decision_invalid";

pub(super) fn recovery_decision_error(
    path: impl Into<PathBuf>,
    code: &str,
    detail: impl std::fmt::Display,
) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: format!("{RECOVERY_DECISION_INVALID}:{code}: {detail}"),
    }
}

pub(super) fn validate_archived_revalidation_evidence(
    root: &Path,
    work_item_id: &str,
    historical_contract_digest: &Digest,
    expected_evidence_digest: &Digest,
) -> Result<(), ObserverError> {
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    if !is_regular_non_symlink(&path)? {
        return Err(recovery_decision_error(
            path,
            "revalidation_evidence_invalid",
            "historical verification evidence must be a regular non-symlink file",
        ));
    }
    let bytes = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    if Digest::sha256_bytes(&bytes) != *expected_evidence_digest {
        return Err(recovery_decision_error(
            path,
            "revalidation_evidence_digest_mismatch",
            "historical verification evidence bytes do not match the recovery binding",
        ));
    }
    reject_duplicate_json_keys(&bytes).map_err(|message| {
        recovery_decision_error(
            path.clone(),
            "revalidation_evidence_invalid",
            format!("historical verification evidence JSON is invalid: {message}"),
        )
    })?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        recovery_decision_error(
            path.clone(),
            "revalidation_evidence_invalid",
            format!("historical verification evidence JSON is invalid: {error}"),
        )
    })?;
    let envelope: VerificationEvidenceEnvelope =
        serde_json::from_value(value.clone()).map_err(|error| {
            recovery_decision_error(
                path.clone(),
                "revalidation_evidence_invalid",
                format!("historical verification evidence schema is invalid: {error}"),
            )
        })?;
    let expected_repository_id = repository_id(root).to_string();
    if envelope.protocol_version != 1
        || envelope.evidence_schema_version != 2
        || envelope.work_item_id != work_item_id
        || envelope.repository_id != expected_repository_id
        || !envelope.passed
        || envelope.contract_digest.as_ref() != Some(historical_contract_digest)
        || envelope.runtime_version.trim().is_empty()
        || !valid_sha256_digest(&envelope.runtime_digest.to_string())
        || !valid_sha256_digest(&envelope.repository_snapshot_digest.to_string())
        || !valid_sha256_digest(&envelope.receipt_digest.to_string())
        || chrono::DateTime::parse_from_rfc3339(&envelope.created_at).is_err()
    {
        return Err(recovery_decision_error(
            path,
            "revalidation_evidence_invalid",
            "historical verification evidence is missing a strict predecessor binding",
        ));
    }
    match envelope.capture_mode {
        VerificationCaptureMode::DigestOnly => {
            if envelope.receipt.is_some() {
                return Err(recovery_decision_error(
                    path,
                    "revalidation_evidence_invalid",
                    "digest-only historical verification evidence must not contain a receipt",
                ));
            }
        }
        VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture => {
            let Some(receipt) = envelope.receipt.as_ref() else {
                return Err(recovery_decision_error(
                    path,
                    "revalidation_evidence_invalid",
                    "historical verification evidence is missing its captured receipt",
                ));
            };
            let typed: cockpit_verification::VerificationReceipt =
                serde_json::from_value(receipt.clone()).map_err(|error| {
                    recovery_decision_error(
                        path.clone(),
                        "revalidation_evidence_invalid",
                        format!("historical verification receipt schema is invalid: {error}"),
                    )
                })?;
            if !typed.passed
                || typed.work_item_id.as_deref() != Some(work_item_id)
                || typed.repository_id.as_deref() != Some(expected_repository_id.as_str())
                || typed.runtime_version.as_deref() != Some(envelope.runtime_version.as_str())
                || typed.runtime_digest.as_deref()
                    != Some(envelope.runtime_digest.to_string().as_str())
            {
                return Err(recovery_decision_error(
                    path,
                    "revalidation_evidence_invalid",
                    "historical verification receipt identity is not repository-bound",
                ));
            }
            let receipt_digest = cockpit_protocol::digest_json(receipt).map_err(|error| {
                recovery_decision_error(path.clone(), "revalidation_evidence_invalid", error)
            })?;
            if receipt_digest != envelope.receipt_digest {
                return Err(recovery_decision_error(
                    path,
                    "revalidation_evidence_digest_mismatch",
                    "historical verification receipt digest does not match its envelope",
                ));
            }
        }
        VerificationCaptureMode::LegacyUntyped => {
            return Err(recovery_decision_error(
                path,
                "revalidation_evidence_invalid",
                "legacy untyped verification evidence cannot authorize revalidation",
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_recovery_predecessor_bindings(
    root: &Path,
    work_item_id: &str,
    receipt: &RecoveryDecisionReceipt,
    current_runtime: Option<&RuntimeContext>,
    contract_path: &Path,
    summary_path: &Path,
    candidate_path: Option<&Path>,
) -> Result<(), ObserverError> {
    validate_recovery_bindings(
        root,
        work_item_id,
        receipt,
        current_runtime,
        contract_path,
        RecoveryPredecessor::Current {
            path: summary_path,
            candidate_path,
        },
    )
}

enum RecoveryPredecessor<'a> {
    Current {
        path: &'a Path,
        candidate_path: Option<&'a Path>,
    },
    Admitted {
        path: &'a Path,
        summary: serde_json::Value,
    },
}

fn validate_recovery_bindings(
    root: &Path,
    work_item_id: &str,
    receipt: &RecoveryDecisionReceipt,
    current_runtime: Option<&RuntimeContext>,
    contract_path: &Path,
    predecessor: RecoveryPredecessor<'_>,
) -> Result<(), ObserverError> {
    let decisions = root.join(".ai/decisions");
    let amendment_revalidation =
        receipt.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation");
    if receipt.schema_version != 1
        || receipt.decision_id != "work-item-recovery"
        || !matches!(
            receipt.decision.as_str(),
            "retry" | "successor" | "supersede"
        )
        || receipt.work_item_id != work_item_id
        || receipt.predecessor_work_item_id != work_item_id
        || receipt.repository_id != repository_id(root).to_string()
        || receipt.actor.trim().is_empty()
        || receipt.authority_source.trim().is_empty()
        || receipt.reason.trim().is_empty()
        || receipt.resume_condition.trim().is_empty()
    {
        return Err(recovery_decision_error(
            decisions,
            "identity_mismatch",
            "repository, Work Item, decision, or authority identity is invalid",
        ));
    }
    if receipt.predecessor_archive_manifest_digest.is_some() {
        validate_recovery_archive_manifest_binding(root, work_item_id, receipt)?;
    }
    if amendment_revalidation {
        if receipt.decision != "successor"
            || receipt.current_contract_digest.is_none()
            || receipt.predecessor_archive_manifest_digest.is_none()
            || receipt.predecessor_verification_evidence_digest.is_none()
        {
            return Err(recovery_decision_error(
                decisions,
                "revalidation_binding_invalid",
                "contract amendment revalidation requires successor, current Contract, archive manifest, and historical verification bindings",
            ));
        }
    } else if receipt.current_contract_digest.is_some()
        || receipt.predecessor_verification_evidence_digest.is_some()
    {
        return Err(recovery_decision_error(
            decisions,
            "revalidation_binding_invalid",
            "current Contract and historical verification bindings require contract_amendment_revalidation",
        ));
    }
    match receipt.decision.as_str() {
        "retry" if receipt.successor_work_item_id.is_some() => {
            return Err(recovery_decision_error(
                decisions,
                "successor_identity_invalid",
                "retry recovery decision must not include successorWorkItemId",
            ));
        }
        "successor" | "supersede" => {
            let Some(successor_id) = receipt.successor_work_item_id.as_deref() else {
                return Err(recovery_decision_error(
                    decisions,
                    "successor_identity_invalid",
                    "successor recovery decision requires successorWorkItemId",
                ));
            };
            validate_work_item_id(successor_id).map_err(|_| {
                recovery_decision_error(
                    root.join(".ai/work-items"),
                    "successor_identity_invalid",
                    "successor Work Item identity is invalid",
                )
            })?;
            if successor_id == work_item_id {
                return Err(recovery_decision_error(
                    root.join(".ai/work-items"),
                    "successor_identity_invalid",
                    "successor Work Item equals predecessor",
                ));
            }
        }
        _ => {}
    }
    if chrono::DateTime::parse_from_rfc3339(&receipt.decided_at).is_err() {
        return Err(recovery_decision_error(
            decisions,
            "timestamp_invalid",
            "decidedAt must be RFC3339",
        ));
    }
    let (summary_path, summary, retry_binding) = match predecessor {
        RecoveryPredecessor::Current {
            path,
            candidate_path,
        } => {
            let summary = read_json(path)?;
            let bound = retry_recovery_binding_matches(
                root,
                work_item_id,
                &summary,
                receipt,
                candidate_path,
                contract_path,
            )?;
            (path, summary, bound)
        }
        RecoveryPredecessor::Admitted { path, summary } => (path, summary, false),
    };
    let same_version_existing_successor = receipt.decision == "successor"
        && receipt.successor_binding_mode.as_deref() == Some("existing_active_successor");
    if let Some(runtime) = current_runtime
        && (receipt.runtime_version != runtime.runtime_version
            || receipt.runtime_digest != runtime.runtime_digest)
        && !(receipt.runtime_version == runtime.runtime_version
            && (retry_binding || same_version_existing_successor))
    {
        return Err(recovery_decision_error(
            decisions,
            "runtime_mismatch",
            "recovery decision Runtime identity does not match the current Runtime",
        ));
    }

    let expected_contract_digest = contract_digest(contract_path)?;
    let contract_binding = receipt
        .current_contract_digest
        .as_ref()
        .unwrap_or(&receipt.predecessor_contract_digest);
    let supersede_uses_checkpoint_binding = receipt.decision == "supersede"
        && receipt.current_contract_digest.is_none()
        && receipt.predecessor_contract_digest != expected_contract_digest
        && summary["checkpointContractDigest"].as_str()
            == Some(receipt.predecessor_contract_digest.to_string().as_str());
    if contract_binding != &expected_contract_digest
        && !retry_binding
        && !supersede_uses_checkpoint_binding
    {
        return Err(recovery_decision_error(
            contract_path,
            "predecessor_contract_mismatch",
            "predecessor Contract digest mismatch",
        ));
    }
    if amendment_revalidation {
        if receipt.predecessor_contract_digest == expected_contract_digest {
            return Err(recovery_decision_error(
                contract_path,
                "revalidation_binding_invalid",
                "contract amendment revalidation requires a historical Contract digest distinct from the current Contract",
            ));
        }
        validate_archived_revalidation_evidence(
            root,
            work_item_id,
            &receipt.predecessor_contract_digest,
            receipt
                .predecessor_verification_evidence_digest
                .as_ref()
                .expect("revalidation evidence binding validated"),
        )?;
    }
    let expected_summary_digest =
        cockpit_protocol::digest_json(&summary).map_err(|error| ObserverError::State {
            path: summary_path.into(),
            message: error.to_string(),
        })?;
    if receipt.predecessor_summary_digest != expected_summary_digest && !retry_binding {
        return Err(recovery_decision_error(
            summary_path,
            "predecessor_summary_mismatch",
            "predecessor Summary digest mismatch",
        ));
    }

    let outcome_path = work_item_artifact_path_optional(root, work_item_id, "outcome.json")?;
    match (&receipt.predecessor_outcome_digest, outcome_path.as_ref()) {
        (Some(expected), Some(path)) => {
            let actual = cockpit_protocol::digest_json(&read_json(path)?).map_err(|error| {
                ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                }
            })?;
            if expected != &actual && !retry_binding {
                return Err(recovery_decision_error(
                    path,
                    "predecessor_outcome_mismatch",
                    "predecessor Outcome digest mismatch",
                ));
            }
        }
        (None, Some(path))
            if replacement_retirement_outcome_is_bound(root, work_item_id, receipt, path)? => {}
        (Some(_), None) | (None, Some(_)) => {
            return Err(recovery_decision_error(
                root.join(".ai/work-items"),
                "predecessor_outcome_presence_mismatch",
                "predecessor Outcome presence does not match the recovery decision",
            ));
        }
        (None, None) => {}
    }

    let events_path = work_item_artifact_path_optional(root, work_item_id, "events.jsonl")?;
    match (&receipt.predecessor_events_digest, events_path.as_ref()) {
        (Some(expected), Some(path)) => {
            let actual =
                Digest::sha256_bytes(&super::read_governance_bytes(path).map_err(|source| {
                    ObserverError::Read {
                        path: path.clone(),
                        source,
                    }
                })?);
            if expected != &actual && !retry_binding {
                return Err(recovery_decision_error(
                    path,
                    "predecessor_events_mismatch",
                    "predecessor Events digest mismatch",
                ));
            }
        }
        (Some(_), None) | (None, Some(_)) => {
            return Err(recovery_decision_error(
                root.join(".ai/work-items"),
                "predecessor_events_presence_mismatch",
                "predecessor Events presence does not match the recovery decision",
            ));
        }
        (None, None) => {}
    }
    Ok(())
}

fn replacement_retirement_outcome_is_bound(
    root: &Path,
    work_item_id: &str,
    recovery: &RecoveryDecisionReceipt,
    outcome_path: &Path,
) -> Result<bool, ObserverError> {
    let Some(successor_id) = recovery.successor_work_item_id.as_deref() else {
        return Ok(false);
    };
    if recovery.decision != "successor" {
        return Ok(false);
    }
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let receipt_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.retirement.json"));
    if !is_regular_non_symlink(&manifest_path)? || !is_regular_non_symlink(&receipt_path)? {
        return Ok(false);
    }
    let manifest = read_json(&manifest_path)?;
    let retirement = read_json(&receipt_path)?;
    let outcome_digest = Digest::sha256_bytes(
        &super::read_governance_bytes(outcome_path).map_err(|source| ObserverError::Read {
            path: outcome_path.into(),
            source,
        })?,
    );
    Ok(manifest["state"] == serde_json::json!("replaced")
        && manifest["retirementDisposition"] == serde_json::json!("replaced")
        && manifest["workItemId"] == serde_json::json!(work_item_id)
        && manifest["successorWorkItemId"] == serde_json::json!(successor_id)
        && manifest
            .pointer("/files/outcomeDigest")
            .and_then(serde_json::Value::as_str)
            == Some(outcome_digest.to_string().as_str())
        && retirement["workItemId"] == serde_json::json!(work_item_id)
        && retirement["disposition"] == serde_json::json!("replaced")
        && retirement["successorWorkItemId"] == serde_json::json!(successor_id)
        && retirement["contractDigest"]
            == serde_json::json!(recovery.predecessor_contract_digest.to_string())
        && retirement["summaryDigest"]
            == serde_json::json!(recovery.predecessor_summary_digest.to_string())
        && retirement["verificationClaim"] == serde_json::json!("not_verified"))
}

fn retry_recovery_binding_matches(
    root: &Path,
    work_item_id: &str,
    summary: &serde_json::Value,
    receipt: &RecoveryDecisionReceipt,
    candidate_path: Option<&Path>,
    contract_path: &Path,
) -> Result<bool, ObserverError> {
    let pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    let consumed = summary
        .get("recoveryRetryConsumed")
        .filter(|value| value.is_object());
    if receipt.decision != "retry"
        || summary["state"] != serde_json::json!("checkpointed")
        || (!pending && consumed.is_none())
    {
        return Ok(false);
    }
    let (expected_relative_path, expected_decision_digest) = if pending {
        (
            summary["recoveryRetryDecisionPath"].as_str(),
            summary["recoveryRetryDecisionDigest"].as_str(),
        )
    } else {
        let consumed = consumed.expect("consumed retry object checked above");
        let Some(object) = consumed.as_object() else {
            return Ok(false);
        };
        const CONSUMED_FIELDS: [&str; 9] = [
            "schemaVersion",
            "decisionPath",
            "decisionDigest",
            "contractDigest",
            "verificationEvidenceDigest",
            "repositorySnapshotDigest",
            "runtimeVersion",
            "runtimeDigest",
            "consumedAt",
        ];
        if object.len() != CONSUMED_FIELDS.len()
            || CONSUMED_FIELDS
                .iter()
                .any(|field| !object.contains_key(*field))
            || consumed["schemaVersion"] != serde_json::json!(1)
        {
            return Ok(false);
        }
        let Some(consumed_at) = consumed["consumedAt"].as_str() else {
            return Ok(false);
        };
        if chrono::DateTime::parse_from_rfc3339(consumed_at).is_err() {
            return Ok(false);
        }
        let evidence_path = root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json"));
        if !is_regular_non_symlink(&evidence_path).is_ok_and(|is_file| is_file) {
            return Ok(false);
        }
        let evidence = read_json(&evidence_path)?;
        let evidence_digest =
            cockpit_protocol::digest_json(&evidence).map_err(|error| ObserverError::State {
                path: evidence_path.clone(),
                message: error.to_string(),
            })?;
        let current_contract_digest = contract_digest(contract_path)?;
        if summary["verificationRecoveryReconciled"]
            != serde_json::json!(evidence_digest.to_string())
            || consumed["verificationEvidenceDigest"]
                != serde_json::json!(evidence_digest.to_string())
            || consumed["contractDigest"] != serde_json::json!(current_contract_digest.to_string())
            || consumed["repositorySnapshotDigest"] != evidence["repositorySnapshotDigest"]
            || consumed["runtimeVersion"] != evidence["runtimeVersion"]
            || consumed["runtimeDigest"] != evidence["runtimeDigest"]
            || evidence["workItemId"] != serde_json::json!(work_item_id)
            || evidence["repositoryId"] != serde_json::json!(repository_id(root).to_string())
            || evidence["contractDigest"] != serde_json::json!(current_contract_digest.to_string())
            || evidence["passed"] != serde_json::json!(true)
        {
            return Ok(false);
        }
        (
            consumed["decisionPath"].as_str(),
            consumed["decisionDigest"].as_str(),
        )
    };
    let Some(expected_relative_path) = expected_relative_path else {
        return Ok(false);
    };
    let Some(expected_decision_digest) = expected_decision_digest else {
        return Ok(false);
    };
    let relative = Path::new(expected_relative_path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Ok(false);
    }
    let candidate_path = match candidate_path {
        Some(path) => path.to_path_buf(),
        None => root.join(relative),
    };
    if !candidate_path.starts_with(root) {
        return Ok(false);
    }
    let Some(file_name) = candidate_path.file_name().and_then(|value| value.to_str()) else {
        return Ok(false);
    };
    let canonical = format!("{work_item_id}.recovery.json");
    let versioned_prefix = format!("{work_item_id}.recovery.");
    if file_name != canonical
        && !(file_name.starts_with(&versioned_prefix) && file_name.ends_with(".json"))
    {
        return Ok(false);
    }
    if expected_relative_path != repository_relative_path(root, &candidate_path) {
        return Ok(false);
    }
    let value = serde_json::to_value(receipt).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let digest = cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    if expected_decision_digest != digest.to_string() {
        return Ok(false);
    }
    if !is_regular_non_symlink(&candidate_path).is_ok_and(|is_file| is_file) {
        return Ok(false);
    }
    let stored = read_json(&candidate_path)?;
    let stored_digest =
        cockpit_protocol::digest_json(&stored).map_err(|error| ObserverError::State {
            path: candidate_path.clone(),
            message: error.to_string(),
        })?;
    if stored_digest != digest || stored != value {
        return Ok(false);
    }
    retry_contract_transition_is_bound(summary, receipt, contract_path)
}

fn retry_contract_transition_is_bound(
    summary: &serde_json::Value,
    receipt: &RecoveryDecisionReceipt,
    contract_path: &Path,
) -> Result<bool, ObserverError> {
    let current_digest = contract_digest(contract_path)?;
    if current_digest == receipt.predecessor_contract_digest {
        return Ok(true);
    }
    if summary["recoveryRetryContractDigest"]
        .as_str()
        .or_else(|| summary["recoveryRetryConsumed"]["contractDigest"].as_str())
        .is_some_and(|value| value == current_digest.to_string())
    {
        return Ok(true);
    }

    let current_contract = read_contract(contract_path)?;
    let resource_bound = current_contract
        .resource_context
        .as_ref()
        .is_some_and(|context| !context.is_provisional());
    if !resource_bound {
        return Ok(false);
    }
    if let Some(root) = contract_path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .and_then(Path::parent)
        && super::contract_amendment::resource_transition_pending_retry_transition_matches(
            root,
            &receipt.work_item_id,
            summary,
            &receipt.predecessor_contract_digest,
            &current_digest,
        )?
    {
        return Ok(true);
    }
    let expected_previous = receipt.predecessor_contract_digest.to_string();
    let expected_current = current_digest.to_string();
    Ok(summary
        .get("checkpointEvidence")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|entries| {
            entries.iter().rev().any(|entry| {
                entry.get("stage").and_then(serde_json::Value::as_str)
                    == Some("contract_amendment_revalidation")
                    && entry
                        .get("previousContractHash")
                        .and_then(serde_json::Value::as_str)
                        == Some(expected_previous.as_str())
                    && entry
                        .get("contractHash")
                        .and_then(serde_json::Value::as_str)
                        == Some(expected_current.as_str())
            })
        }))
}

pub(crate) fn require_current_retry_recovery_binding(
    root: &Path,
    work_item_id: &str,
    summary: &serde_json::Value,
    current_runtime: Option<&RuntimeContext>,
) -> Result<(), ObserverError> {
    if summary["recoveryRetryPending"] != serde_json::json!(true) {
        return Ok(());
    }
    let decision = load_recovery_decision(root, work_item_id, current_runtime)?;
    if decision
        .as_ref()
        .is_some_and(|value| value.decision == "retry")
    {
        return Ok(());
    }
    Err(recovery_decision_error(
        root.join(".ai/decisions"),
        "retry_binding_missing",
        "pending retry marker has no current retry recovery receipt",
    ))
}

pub(super) fn validate_recovery_successor_binding(
    root: &Path,
    work_item_id: &str,
    receipt: &RecoveryDecisionReceipt,
) -> Result<bool, ObserverError> {
    if receipt.decision == "retry" {
        return Ok(false);
    }
    let _query_visit = super::legacy_closeout_source::enter_recovery_query(root, work_item_id)?;
    let successor_id = receipt
        .successor_work_item_id
        .as_deref()
        .expect("recovery identity validator requires a successor");
    validate_work_item_id(successor_id).map_err(|_| {
        recovery_decision_error(
            root.join(".ai/work-items"),
            "successor_identity_invalid",
            "successor Work Item identity is invalid",
        )
    })?;
    let mut bound_contract = None;
    for phase in ["active", "archive"] {
        let relative = format!(".ai/work-items/{phase}/{successor_id}.contract.json");
        let path = root.join(&relative);
        let bytes = super::legacy_closeout_source::optional_read(root, &relative)
            .map_err(|error| recovery_decision_error(&path, "successor_binding_invalid", error))?;
        if let Some(bytes) = bytes {
            if bound_contract.is_some() {
                return Err(recovery_decision_error(
                    &path,
                    "successor_binding_mismatch",
                    "successor Contract must have one repository location",
                ));
            }
            let contract = super::parse_contract_document(&bytes, &path)
                .map_err(|error| {
                    recovery_decision_error(&path, "successor_binding_invalid", error)
                })?
                .contract;
            bound_contract = Some((path, contract, phase));
        }
    }
    let Some((successor_contract_path, successor_contract, successor_phase)) = bound_contract
    else {
        return Err(recovery_decision_error(
            root.join(".ai/work-items"),
            "successor_binding_missing",
            "recovery decision requires an existing successor Contract",
        ));
    };
    let expected_repository_id = repository_id(root).to_string();
    if successor_contract.work_item_id != successor_id
        || successor_contract.repository_id != expected_repository_id
    {
        return Err(recovery_decision_error(
            successor_contract_path.clone(),
            "successor_binding_mismatch",
            "successor Contract does not bind the predecessor repository, identity, and Contract digest",
        ));
    }
    if successor_contract.recovery_decision_path.is_none()
        && successor_contract.predecessor_work_item_id.is_some()
    {
        return Err(recovery_decision_error(
            successor_contract_path.clone(),
            "successor_binding_mismatch",
            "successor Contract has an incomplete predecessor binding",
        ));
    }
    if let Some(mode) = receipt.successor_binding_mode.as_deref()
        && !matches!(
            mode,
            "legacy_terminal_evidence"
                | "contract_amendment_revalidation"
                | "existing_active_successor"
        )
    {
        return Err(recovery_decision_error(
            successor_contract_path.clone(),
            "successor_binding_mode_invalid",
            "successorBindingMode is not a recognized Runtime marker",
        ));
    }
    let expected_predecessor_contract_digest = receipt
        .current_contract_digest
        .as_ref()
        .unwrap_or(&receipt.predecessor_contract_digest);
    let summary_relative = format!(".ai/work-items/{successor_phase}/{successor_id}.summary.json");
    let successor_summary_binds =
        super::legacy_closeout_source::optional_read(root, &summary_relative)
            .ok()
            .flatten()
            .and_then(|bytes| {
                super::parse_governance_json(&root.join(&summary_relative), &bytes).ok()
            })
            .is_some_and(|summary| {
                summary["predecessorWorkItemId"].as_str() == Some(work_item_id)
                    && summary["predecessorContractDigest"].as_str()
                        == Some(expected_predecessor_contract_digest.to_string().as_str())
                    && summary["recoveryDecisionPath"].as_str()
                        == successor_contract.recovery_decision_path.as_deref()
            });
    let strictly_bound = successor_contract.predecessor_work_item_id.as_deref()
        == Some(work_item_id)
        && successor_contract.predecessor_contract_digest.as_ref()
            == Some(expected_predecessor_contract_digest)
        && (receipt.decision != "supersede" || successor_summary_binds)
        && successor_contract
            .recovery_decision_path
            .as_deref()
            .is_some_and(|bound_path| {
                recovery_path_binds_successor(
                    root,
                    work_item_id,
                    successor_id,
                    expected_predecessor_contract_digest,
                    bound_path,
                    receipt.decision == "supersede",
                )
            });
    if strictly_bound {
        if receipt.successor_binding_mode.is_some()
            && !matches!(
                receipt.successor_binding_mode.as_deref(),
                Some("contract_amendment_revalidation" | "existing_active_successor")
            )
        {
            return Err(recovery_decision_error(
                successor_contract_path,
                "successor_binding_mode_invalid",
                "legacy successorBindingMode cannot be used by a strictly bound successor",
            ));
        }
        return Ok(false);
    }

    let legacy_shape = successor_contract.predecessor_work_item_id.is_none()
        && successor_contract.predecessor_contract_digest.is_none()
        && successor_contract.recovery_decision_path.is_none();
    if legacy_shape {
        validate_selected_legacy_terminal_successor(
            root,
            work_item_id,
            successor_id,
            expected_predecessor_contract_digest,
            receipt,
        )?;
        validate_legacy_successor_terminal_evidence(
            root,
            successor_id,
            &expected_repository_id,
            &successor_contract_path,
        )?;
        return Ok(true);
    }
    Err(recovery_decision_error(
        successor_contract_path,
        "successor_binding_mismatch",
        "successor Contract does not bind the predecessor repository, identity, and Contract digest",
    ))
}

fn validate_selected_legacy_terminal_successor(
    root: &Path,
    predecessor_id: &str,
    successor_id: &str,
    predecessor_contract_digest: &Digest,
    current_receipt: &RecoveryDecisionReceipt,
) -> Result<(), ObserverError> {
    if !matches!(current_receipt.decision.as_str(), "successor" | "supersede")
        || current_receipt.work_item_id != predecessor_id
        || current_receipt.predecessor_work_item_id != predecessor_id
        || current_receipt.repository_id != repository_id(root).to_string()
        || current_receipt.successor_work_item_id.as_deref() != Some(successor_id)
    {
        return Err(recovery_decision_error(
            root.join(".ai/decisions"),
            "legacy_successor_selection_invalid",
            "legacy terminal successor is not the exact target of the current recovery decision",
        ));
    }
    let (paths, _) = recovery_decision_candidate_paths(root, predecessor_id, false)?;
    let mut successors = Vec::<(i64, PathBuf, RecoveryDecisionReceipt)>::new();
    let mut decisions = Vec::<(i64, PathBuf, String, Option<String>)>::new();
    for path in paths {
        if !is_regular_non_symlink(&path)? {
            return Err(recovery_decision_error(
                &path,
                "legacy_successor_selection_invalid",
                "recovery selection candidate is not a regular non-symlink file",
            ));
        }
        let bytes = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if bytes.len() > MAX_EXTERNAL_EVIDENCE_BYTES {
            return Err(recovery_decision_error(
                &path,
                "legacy_successor_selection_invalid",
                "recovery selection candidate exceeds the bounded size limit",
            ));
        }
        reject_duplicate_json_keys(&bytes).map_err(|message| {
            recovery_decision_error(
                &path,
                "legacy_successor_selection_invalid",
                format!("recovery selection candidate JSON is invalid: {message}"),
            )
        })?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
            recovery_decision_error(
                &path,
                "legacy_successor_selection_invalid",
                format!("recovery selection candidate JSON is invalid: {error}"),
            )
        })?;
        let receipt: RecoveryDecisionReceipt =
            serde_json::from_value(value.clone()).map_err(|error| {
                recovery_decision_error(
                    &path,
                    "legacy_successor_selection_invalid",
                    format!("recovery selection candidate schema is invalid: {error}"),
                )
            })?;
        if receipt.schema_version != 1
            || receipt.decision_id != "work-item-recovery"
            || receipt.work_item_id != predecessor_id
            || receipt.predecessor_work_item_id != predecessor_id
            || receipt.repository_id != repository_id(root).to_string()
            || receipt.actor.trim().is_empty()
            || receipt.authority_source.trim().is_empty()
            || receipt.reason.trim().is_empty()
            || receipt.resume_condition.trim().is_empty()
        {
            return Err(recovery_decision_error(
                &path,
                "legacy_successor_selection_invalid",
                "recovery decision candidate has invalid predecessor or repository identity",
            ));
        }
        let decided_at = chrono::DateTime::parse_from_rfc3339(&receipt.decided_at)
            .map_err(|error| {
                recovery_decision_error(
                    &path,
                    "legacy_successor_selection_invalid",
                    format!("recovery decision timestamp is invalid: {error}"),
                )
            })?
            .timestamp_millis();
        decisions.push((
            decided_at,
            path.clone(),
            receipt.decision.clone(),
            receipt.successor_work_item_id.clone(),
        ));
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default();
        let canonical_name = format!("{predecessor_id}.recovery.json");
        let versioned_prefix = format!("{predecessor_id}.recovery.");
        if name != canonical_name {
            let digest = cockpit_protocol::digest_json(&value).map_err(|error| {
                recovery_decision_error(&path, "legacy_successor_selection_invalid", error)
            })?;
            let expected = format!(
                "{versioned_prefix}{}.json",
                digest.to_string().trim_start_matches("sha256:")
            );
            if name != expected {
                return Err(recovery_decision_error(
                    &path,
                    "legacy_successor_selection_invalid",
                    "recovery selection candidate filename does not match its content digest",
                ));
            }
        }
        if receipt.decision != "successor" {
            continue;
        }
        if receipt.schema_version != 1
            || receipt.decision_id != "work-item-recovery"
            || receipt.work_item_id != predecessor_id
            || receipt.predecessor_work_item_id != predecessor_id
            || receipt.repository_id != repository_id(root).to_string()
            || receipt.actor.trim().is_empty()
            || receipt.authority_source.trim().is_empty()
            || receipt.reason.trim().is_empty()
            || receipt.resume_condition.trim().is_empty()
            || receipt.successor_binding_mode.is_some()
            || receipt
                .current_contract_digest
                .as_ref()
                .unwrap_or(&receipt.predecessor_contract_digest)
                != predecessor_contract_digest
        {
            return Err(recovery_decision_error(
                &path,
                "legacy_successor_selection_invalid",
                "legacy successor selection does not bind the expected predecessor identity and Contract",
            ));
        }
        let candidate_successor = receipt.successor_work_item_id.as_deref().ok_or_else(|| {
            recovery_decision_error(
                &path,
                "legacy_successor_selection_invalid",
                "legacy successor selection has no successor Work Item",
            )
        })?;
        if candidate_successor != successor_id
            || receipt.predecessor_summary_digest != current_receipt.predecessor_summary_digest
            || receipt.predecessor_outcome_digest != current_receipt.predecessor_outcome_digest
            || receipt.predecessor_events_digest != current_receipt.predecessor_events_digest
        {
            return Err(recovery_decision_error(
                &path,
                "legacy_successor_selection_conflict",
                "legacy terminal target differs from the selected predecessor recovery facts",
            ));
        }
        successors.push((decided_at, path, receipt));
    }
    if successors.len() != 1 {
        return Err(recovery_decision_error(
            root.join(".ai/decisions"),
            "legacy_successor_selection_ambiguous",
            format!(
                "legacy terminal successor requires one exact predecessor selection; found {}",
                successors.len()
            ),
        ));
    }
    decisions.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    let (_, path, decision, selected_successor) = decisions
        .pop()
        .expect("the selected successor candidate exists");
    if !matches!(decision.as_str(), "successor" | "supersede")
        || selected_successor.as_deref() != Some(successor_id)
    {
        return Err(recovery_decision_error(
            path,
            "legacy_successor_selection_expired",
            "the recovery chain no longer selects this legacy terminal successor",
        ));
    }
    Ok(())
}

fn recovery_path_binds_successor(
    root: &Path,
    predecessor_id: &str,
    successor_id: &str,
    predecessor_contract_digest: &Digest,
    bound_path: &str,
    require_unique_supersede_path: bool,
) -> bool {
    let Some(bound_receipt) = recovery_path_successor_receipt(
        root,
        predecessor_id,
        successor_id,
        predecessor_contract_digest,
        bound_path,
    ) else {
        return false;
    };
    if !require_unique_supersede_path {
        return true;
    }
    let Ok((paths, _)) = recovery_decision_candidate_paths(root, predecessor_id, false) else {
        return false;
    };
    let mut matching_paths = paths.iter().filter(|candidate| {
        candidate
            .strip_prefix(root)
            .ok()
            .and_then(|relative| relative.to_str())
            .is_some_and(|relative| {
                recovery_path_successor_receipt(
                    root,
                    predecessor_id,
                    successor_id,
                    predecessor_contract_digest,
                    relative,
                )
                .is_some_and(|candidate_receipt| {
                    candidate_receipt.predecessor_summary_digest
                        == bound_receipt.predecessor_summary_digest
                        && candidate_receipt.predecessor_outcome_digest
                            == bound_receipt.predecessor_outcome_digest
                        && candidate_receipt.predecessor_events_digest
                            == bound_receipt.predecessor_events_digest
                        && candidate_receipt.runtime_version == bound_receipt.runtime_version
                        && candidate_receipt.runtime_digest == bound_receipt.runtime_digest
                })
            })
    });
    matching_paths
        .next()
        .is_some_and(|path| path == &root.join(bound_path))
        && matching_paths.next().is_none()
}

fn recovery_path_successor_receipt(
    root: &Path,
    predecessor_id: &str,
    successor_id: &str,
    predecessor_contract_digest: &Digest,
    bound_path: &str,
) -> Option<RecoveryDecisionReceipt> {
    let expected_directory = Path::new(".ai/decisions");
    let path = Path::new(bound_path);
    let Ok(file_name) = path.strip_prefix(expected_directory) else {
        return None;
    };
    let name = file_name.to_str()?;
    let canonical_name = format!("{predecessor_id}.recovery.json");
    let versioned_prefix = format!("{predecessor_id}.recovery.");
    if name != canonical_name && (!name.starts_with(&versioned_prefix) || !name.ends_with(".json"))
    {
        return None;
    }
    let full_path = root.join(path);
    if !matches!(is_regular_non_symlink(&full_path), Ok(true)) {
        return None;
    }
    let Ok(bytes) = super::read_governance_bytes(&full_path) else {
        return None;
    };
    if bytes.len() > MAX_EXTERNAL_EVIDENCE_BYTES || reject_duplicate_json_keys(&bytes).is_err() {
        return None;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return None;
    };
    if name != canonical_name {
        let Ok(digest) = cockpit_protocol::digest_json(&value) else {
            return None;
        };
        let digest = digest.to_string();
        if name
            != format!(
                "{versioned_prefix}{}.json",
                digest.trim_start_matches("sha256:")
            )
        {
            return None;
        }
    }
    let Ok(decision) = serde_json::from_value::<RecoveryDecisionReceipt>(value) else {
        return None;
    };
    (decision.decision == "successor"
        && decision.successor_binding_mode.as_deref() != Some("legacy_terminal_evidence")
        && decision.work_item_id == predecessor_id
        && decision.predecessor_work_item_id == predecessor_id
        && decision.repository_id == repository_id(root).to_string()
        && decision.successor_work_item_id.as_deref() == Some(successor_id)
        && decision
            .current_contract_digest
            .as_ref()
            .unwrap_or(&decision.predecessor_contract_digest)
            == predecessor_contract_digest)
        .then_some(decision)
}

struct ExistingActiveSuccessorBinding {
    contract_path: PathBuf,
    contract: serde_json::Value,
    summary_path: PathBuf,
    summary: serde_json::Value,
}

fn existing_active_successor_binding(
    root: &Path,
    predecessor: &Contract,
    receipt: &RecoveryDecisionReceipt,
) -> Result<Option<ExistingActiveSuccessorBinding>, ObserverError> {
    if receipt.successor_binding_mode.as_deref() != Some("existing_active_successor") {
        return Ok(None);
    }
    if receipt.decision != "successor" {
        return Err(recovery_decision_error(
            root.join(".ai/decisions"),
            "successor_binding_mode_invalid",
            "existing_active_successor is only valid for a successor decision",
        ));
    }
    let successor_id = receipt
        .successor_work_item_id
        .as_deref()
        .expect("successor identity was validated before binding");
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{successor_id}.contract.json"));
    let summary_path = active.join(format!("{successor_id}.summary.json"));
    if !is_regular_non_symlink(&contract_path)? || !is_regular_non_symlink(&summary_path)? {
        return Err(recovery_decision_error(
            active,
            "existing_successor_missing",
            "existing_active_successor requires active Contract and Summary projections",
        ));
    }
    let successor = read_contract(&contract_path).map_err(|error| {
        recovery_decision_error(&contract_path, "existing_successor_invalid", error)
    })?;
    if successor.work_item_id != successor_id
        || successor.repository_id != predecessor.repository_id
        || successor.base_revision != predecessor.base_revision
    {
        return Err(recovery_decision_error(
            contract_path,
            "existing_successor_identity_mismatch",
            "existing active successor must bind the predecessor repository and base revision",
        ));
    }
    if successor.predecessor_work_item_id.is_some()
        || successor.predecessor_contract_digest.is_some()
        || successor.recovery_decision_path.is_some()
    {
        return Err(recovery_decision_error(
            contract_path,
            "existing_successor_already_bound",
            "existing active successor already has a recovery lineage",
        ));
    }
    let contract = read_json(&contract_path)?;
    let summary = read_json(&summary_path)?;
    if summary["workItemId"] != serde_json::json!(successor_id)
        || summary["predecessorWorkItemId"].is_string()
        || summary["predecessorContractDigest"].is_string()
        || summary["recoveryDecisionPath"].is_string()
    {
        return Err(recovery_decision_error(
            summary_path,
            "existing_successor_projection_mismatch",
            "existing active successor Summary is not an unbound projection",
        ));
    }
    let state = summary["state"].as_str().unwrap_or_default();
    if !matches!(state, "implementation_active" | "checkpointed") {
        return Err(recovery_decision_error(
            summary_path,
            "existing_successor_state_invalid",
            "existing active successor must be implementation_active or checkpointed",
        ));
    }
    Ok(Some(ExistingActiveSuccessorBinding {
        contract_path,
        contract,
        summary_path,
        summary,
    }))
}

struct LegacyTerminalArchiveCapture {
    contract: Contract,
    contract_digest: Digest,
    summary: serde_json::Value,
    outcome: serde_json::Value,
}

fn reject_current_task_outcome_markers_in_legacy_archive(
    root: &Path,
    successor_id: &str,
    manifest: &serde_json::Value,
    summary: &serde_json::Value,
    outcome: &serde_json::Value,
    declared_events: Option<&[u8]>,
) -> Result<(), ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{successor_id}.archive.json"));
    let invalid = |detail: &str| {
        recovery_decision_error(&manifest_path, "legacy_successor_evidence_invalid", detail)
    };

    let manifest_files = manifest["files"]
        .as_object()
        .ok_or_else(|| invalid("legacy successor archive file manifest is missing"))?;
    if [
        "taskReportPath",
        "taskReportDigest",
        "taskReportMarkdownPath",
        "taskReportMarkdownDigest",
    ]
    .iter()
    .any(|key| manifest_files.contains_key(*key))
    {
        return Err(invalid(
            "no-Git legacy terminal archive cannot declare Task Outcome report artifacts",
        ));
    }
    if summary
        .as_object()
        .is_some_and(|object| object.contains_key("taskOutcomeProjectionPolicy"))
        || summary["lifecycleFacts"].as_object().is_some_and(|facts| {
            facts.contains_key("taskOutcomeProjectionFinishBinding")
                || facts.contains_key("taskOutcomeProjectionPredecessors")
        })
    {
        return Err(invalid(
            "no-Git legacy terminal archive contains a current Task Outcome Summary marker",
        ));
    }
    if [
        "taskOutcomeReport",
        "taskReportDigest",
        "taskReportMarkdownDigest",
    ]
    .iter()
    .any(|key| {
        outcome
            .as_object()
            .is_some_and(|object| object.contains_key(*key))
    }) {
        return Err(invalid(
            "no-Git legacy terminal archive contains a current Task Outcome report marker",
        ));
    }

    for suffix in ["task-report.json", "task-report.md"] {
        let path = archive.join(format!("{successor_id}.{suffix}"));
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                return Err(recovery_decision_error(
                    path,
                    "legacy_successor_evidence_invalid",
                    "no-Git legacy terminal archive contains an undeclared Task Outcome report artifact",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ObserverError::Read { path, source }),
        }
    }

    let events_path = archive.join(format!("{successor_id}.events.jsonl"));
    let events_bytes = if let Some(bytes) = declared_events {
        Some(bytes.to_vec())
    } else {
        match fs::symlink_metadata(&events_path) {
            Ok(metadata)
                if metadata.file_type().is_file() && !metadata.file_type().is_symlink() =>
            {
                Some(
                    super::read_governance_bytes(&events_path).map_err(|source| {
                        ObserverError::Read {
                            path: events_path.clone(),
                            source,
                        }
                    })?,
                )
            }
            Ok(_) => {
                return Err(recovery_decision_error(
                    events_path,
                    "legacy_successor_evidence_invalid",
                    "unmanifested legacy successor event stream is not a regular non-symlink file",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(source) => {
                return Err(ObserverError::Read {
                    path: events_path,
                    source,
                });
            }
        }
    };
    if let Some(bytes) = events_bytes {
        let text = std::str::from_utf8(&bytes).map_err(|error| {
            recovery_decision_error(
                &events_path,
                "legacy_successor_evidence_invalid",
                format!("legacy successor event stream is not valid UTF-8: {error}"),
            )
        })?;
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            reject_duplicate_json_keys(line.as_bytes()).map_err(|message| {
                recovery_decision_error(
                    &events_path,
                    "legacy_successor_evidence_invalid",
                    format!(
                        "legacy successor event at line {} is invalid: {message}",
                        index + 1
                    ),
                )
            })?;
            let value: serde_json::Value = serde_json::from_str(line).map_err(|error| {
                recovery_decision_error(
                    &events_path,
                    "legacy_successor_evidence_invalid",
                    format!(
                        "legacy successor event at line {} is invalid: {error}",
                        index + 1
                    ),
                )
            })?;
            if value
                .as_object()
                .is_some_and(|object| object.contains_key("projectionBinding"))
            {
                return Err(recovery_decision_error(
                    &events_path,
                    "legacy_successor_evidence_invalid",
                    "no-Git legacy terminal archive contains a current Task Outcome event binding",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod legacy_terminal_projection_marker_tests {
    use super::*;
    use serde_json::{Value, json};
    use tempfile::tempdir;

    #[derive(Clone, Copy, Debug)]
    enum Marker {
        Manifest(&'static str),
        SummaryPolicy,
        SummaryFinishBinding,
        SummaryPredecessors,
        OutcomeReport,
        OutcomeJsonDigest,
        OutcomeMarkdownDigest,
        DeclaredEventBinding,
        UnmanifestedEventBinding,
        UnmanifestedJsonReport,
        UnmanifestedMarkdownReport,
    }

    fn values() -> (Value, Value, Value) {
        (
            json!({"files": {}}),
            json!({"lifecycleFacts": {}}),
            json!({}),
        )
    }

    fn assert_rejected(marker: Marker) {
        let root = tempdir().expect("temporary legacy archive root");
        let archive = root.path().join(".ai/work-items/archive");
        fs::create_dir_all(&archive).expect("create archive directory");
        let (mut manifest, mut summary, mut outcome) = values();
        let successor_id = "WI-LEGACY-MARKER-TEST";
        let mut declared_events = None;

        match marker {
            Marker::Manifest(key) => {
                manifest["files"][key] = json!("marker");
            }
            Marker::SummaryPolicy => {
                summary["taskOutcomeProjectionPolicy"] = json!({});
            }
            Marker::SummaryFinishBinding => {
                summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"] = json!({});
            }
            Marker::SummaryPredecessors => {
                summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"] = json!([]);
            }
            Marker::OutcomeReport => {
                outcome["taskOutcomeReport"] = json!({});
            }
            Marker::OutcomeJsonDigest => {
                outcome["taskReportDigest"] = json!("sha256:marker");
            }
            Marker::OutcomeMarkdownDigest => {
                outcome["taskReportMarkdownDigest"] = json!("sha256:marker");
            }
            Marker::DeclaredEventBinding => {
                declared_events = Some(br#"{"projectionBinding":null}"#.as_slice());
            }
            Marker::UnmanifestedEventBinding => {
                fs::write(
                    archive.join(format!("{successor_id}.events.jsonl")),
                    br#"{"projectionBinding":null}"#,
                )
                .expect("write unmanifested event stream");
            }
            Marker::UnmanifestedJsonReport => {
                fs::write(
                    archive.join(format!("{successor_id}.task-report.json")),
                    b"{}",
                )
                .expect("write unmanifested JSON report");
            }
            Marker::UnmanifestedMarkdownReport => {
                fs::write(
                    archive.join(format!("{successor_id}.task-report.md")),
                    b"# Report\n",
                )
                .expect("write unmanifested Markdown report");
            }
        }

        let result = reject_current_task_outcome_markers_in_legacy_archive(
            root.path(),
            successor_id,
            &manifest,
            &summary,
            &outcome,
            declared_events,
        );
        assert!(
            result.is_err(),
            "legacy lane accepted current marker {marker:?}"
        );
    }

    #[test]
    fn legacy_lane_rejects_each_current_task_outcome_marker_and_residual_artifact() {
        for marker in [
            Marker::Manifest("taskReportPath"),
            Marker::Manifest("taskReportDigest"),
            Marker::Manifest("taskReportMarkdownPath"),
            Marker::Manifest("taskReportMarkdownDigest"),
            Marker::SummaryPolicy,
            Marker::SummaryFinishBinding,
            Marker::SummaryPredecessors,
            Marker::OutcomeReport,
            Marker::OutcomeJsonDigest,
            Marker::OutcomeMarkdownDigest,
            Marker::DeclaredEventBinding,
            Marker::UnmanifestedEventBinding,
            Marker::UnmanifestedJsonReport,
            Marker::UnmanifestedMarkdownReport,
        ] {
            assert_rejected(marker);
        }
    }

    #[test]
    fn marker_free_legacy_lane_remains_readable() {
        let root = tempdir().expect("temporary legacy archive root");
        let archive = root.path().join(".ai/work-items/archive");
        fs::create_dir_all(&archive).expect("create archive directory");
        let (manifest, summary, outcome) = values();
        reject_current_task_outcome_markers_in_legacy_archive(
            root.path(),
            "WI-LEGACY-MARKER-TEST",
            &manifest,
            &summary,
            &outcome,
            None,
        )
        .expect("marker-free historical archive remains eligible for legacy validation");
    }
}

fn capture_legacy_terminal_archive(
    root: &Path,
    successor_id: &str,
    expected_repository_id: &str,
    manifest: &serde_json::Value,
    manifest_bytes: &[u8],
) -> Result<LegacyTerminalArchiveCapture, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{successor_id}.archive.json"));
    if !is_regular_non_symlink(&manifest_path)?
        || super::read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
            path: manifest_path.clone(),
            source,
        })? != manifest_bytes
    {
        return Err(recovery_decision_error(
            manifest_path,
            "legacy_successor_evidence_invalid",
            "legacy successor archive manifest changed during terminal verification",
        ));
    }
    let captured_manifest: serde_json::Value =
        serde_json::from_slice(manifest_bytes).map_err(|error| {
            recovery_decision_error(
                manifest_path.clone(),
                "legacy_successor_evidence_invalid",
                format!("legacy successor archive manifest is invalid: {error}"),
            )
        })?;
    if &captured_manifest != manifest
        || manifest["workItemId"] != serde_json::json!(successor_id)
        || manifest["state"] != serde_json::json!("archived")
        || manifest["closeRequired"] != serde_json::json!(true)
        || manifest
            .get("repositoryId")
            .is_some_and(|value| value != expected_repository_id)
    {
        return Err(recovery_decision_error(
            manifest_path,
            "legacy_successor_evidence_invalid",
            "legacy successor archive identity or terminal state is invalid",
        ));
    }
    let files = manifest["files"].as_object().ok_or_else(|| {
        recovery_decision_error(
            archive.join(format!("{successor_id}.archive.json")),
            "legacy_successor_evidence_invalid",
            "legacy successor archive file manifest is missing",
        )
    })?;
    let declared_files = [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
        ("events", "events.jsonl"),
        ("approach", "approach.json"),
        ("intelligence", "intelligence.json"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ];
    let mut captured = BTreeMap::<String, Vec<u8>>::new();
    for (name, suffix) in declared_files {
        let digest_key = format!("{name}Digest");
        let path_key = format!("{name}Path");
        let Some(expected) = files.get(&digest_key) else {
            if files.contains_key(&path_key) {
                return Err(recovery_decision_error(
                    archive.join(format!("{successor_id}.archive.json")),
                    "legacy_successor_evidence_invalid",
                    format!("legacy successor {name} path has no digest"),
                ));
            }
            continue;
        };
        let expected: Digest = serde_json::from_value(expected.clone()).map_err(|error| {
            recovery_decision_error(
                archive.join(format!("{successor_id}.archive.json")),
                "legacy_successor_evidence_invalid",
                format!("legacy successor {name} digest is invalid: {error}"),
            )
        })?;
        let expected_path = format!(".ai/work-items/archive/{successor_id}.{suffix}");
        if files
            .get(&path_key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|path| path != expected_path)
        {
            return Err(recovery_decision_error(
                archive.join(format!("{successor_id}.archive.json")),
                "legacy_successor_evidence_invalid",
                format!("legacy successor {name} path is not canonical"),
            ));
        }
        let path = archive.join(format!("{successor_id}.{suffix}"));
        if !is_regular_non_symlink(&path)? {
            return Err(recovery_decision_error(
                path,
                "legacy_successor_evidence_missing",
                format!("legacy successor {name} file is missing or not regular"),
            ));
        }
        let bytes = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if Digest::sha256_bytes(&bytes) != expected {
            return Err(recovery_decision_error(
                path,
                "legacy_successor_evidence_invalid",
                format!("legacy successor {name} bytes do not match the archive manifest"),
            ));
        }
        captured.insert(name.to_owned(), bytes);
    }
    for name in ["contract", "summary", "outcome"] {
        if !captured.contains_key(name) {
            return Err(recovery_decision_error(
                archive.join(format!("{successor_id}.{name}.json")),
                "legacy_successor_evidence_missing",
                format!("legacy successor archive is missing {name}"),
            ));
        }
    }
    let contract_path = archive.join(format!("{successor_id}.contract.json"));
    let contract_document = super::parse_contract_document(
        captured
            .get("contract")
            .expect("required captured Contract"),
        &contract_path,
    )?;
    let contract = contract_document.contract;
    let summary: serde_json::Value =
        serde_json::from_slice(captured.get("summary").expect("required captured Summary"))
            .map_err(|error| {
                recovery_decision_error(
                    archive.join(format!("{successor_id}.summary.json")),
                    "legacy_successor_evidence_invalid",
                    format!("legacy successor Summary is invalid: {error}"),
                )
            })?;
    let outcome: serde_json::Value =
        serde_json::from_slice(captured.get("outcome").expect("required captured Outcome"))
            .map_err(|error| {
                recovery_decision_error(
                    archive.join(format!("{successor_id}.outcome.json")),
                    "legacy_successor_evidence_invalid",
                    format!("legacy successor Outcome is invalid: {error}"),
                )
            })?;
    if contract.work_item_id != successor_id || contract.repository_id != expected_repository_id {
        return Err(recovery_decision_error(
            contract_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Contract identity is not repository-bound",
        ));
    }
    reject_current_task_outcome_markers_in_legacy_archive(
        root,
        successor_id,
        manifest,
        &summary,
        &outcome,
        captured.get("events").map(Vec::as_slice),
    )?;
    if let Some(events) = captured.get("events") {
        let events_path = archive.join(format!("{successor_id}.events.jsonl"));
        super::validate_task_outcome_events_bytes(
            &events_path,
            events,
            expected_repository_id,
            successor_id,
        )?;
    }
    Ok(LegacyTerminalArchiveCapture {
        contract,
        contract_digest: contract_document.digest,
        summary,
        outcome,
    })
}

fn validate_legacy_successor_terminal_evidence(
    root: &Path,
    successor_id: &str,
    expected_repository_id: &str,
    successor_contract_path: &Path,
) -> Result<(), ObserverError> {
    let archive = root
        .join(".ai/work-items/archive")
        .join(format!("{successor_id}.archive.json"));
    let has_manifest = is_regular_non_symlink(&archive).map_err(|error| {
        recovery_decision_error(&archive, "legacy_successor_evidence_missing", error)
    })?;
    if !has_manifest {
        return Err(recovery_decision_error(
            archive,
            "legacy_successor_evidence_missing",
            "legacy successor has no archive manifest",
        ));
    }
    let manifest_bytes =
        super::read_governance_bytes(&archive).map_err(|source| ObserverError::Read {
            path: archive.clone(),
            source,
        })?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).map_err(|error| {
        recovery_decision_error(&archive, "legacy_successor_evidence_invalid", error)
    })?;
    let capture = capture_legacy_terminal_archive(
        root,
        successor_id,
        expected_repository_id,
        &manifest,
        &manifest_bytes,
    )?;
    let LegacyTerminalArchiveCapture {
        contract: successor_contract,
        contract_digest: expected_contract_digest,
        summary,
        outcome,
    } = capture;
    if successor_contract.work_item_id != successor_id
        || successor_contract.repository_id != expected_repository_id
    {
        return Err(recovery_decision_error(
            successor_contract_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Contract identity is not repository-bound",
        ));
    }

    let summary_path = root
        .join(".ai/work-items/archive")
        .join(format!("{successor_id}.summary.json"));
    if summary["workItemId"] != serde_json::json!(successor_id)
        || summary["state"] != serde_json::json!("finish_ready")
        || summary["checkpointCount"] != serde_json::json!(1)
        || summary["preflightState"] != serde_json::json!("green")
    {
        return Err(recovery_decision_error(
            summary_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Summary is not a verified terminal projection",
        ));
    }

    let outcome_path = root
        .join(".ai/work-items/archive")
        .join(format!("{successor_id}.outcome.json"));
    if outcome["workItemId"] != serde_json::json!(successor_id)
        || outcome["verification"]["status"] != serde_json::json!("verified")
    {
        return Err(recovery_decision_error(
            outcome_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Outcome is not verified",
        ));
    }

    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{successor_id}.verification.json"));
    if !is_regular_non_symlink(&evidence_path).map_err(|error| {
        recovery_decision_error(&evidence_path, "legacy_successor_evidence_missing", error)
    })? {
        return Err(recovery_decision_error(
            evidence_path,
            "legacy_successor_evidence_missing",
            "legacy successor has no verification evidence",
        ));
    }
    let evidence = read_json(&evidence_path).map_err(|error| {
        recovery_decision_error(&evidence_path, "legacy_successor_evidence_invalid", error)
    })?;
    let runtime_version = evidence["runtimeVersion"].as_str().unwrap_or_default();
    let runtime_digest = evidence["runtimeDigest"].as_str().unwrap_or_default();
    let snapshot_digest = evidence["repositorySnapshotDigest"]
        .as_str()
        .unwrap_or_default();
    if evidence["evidenceSchemaVersion"] != serde_json::json!(2)
        || evidence["workItemId"] != serde_json::json!(successor_id)
        || evidence["repositoryId"] != serde_json::json!(expected_repository_id)
        || evidence["passed"] != serde_json::json!(true)
        || evidence["contractDigest"] != serde_json::json!(expected_contract_digest)
        || runtime_version.trim().is_empty()
        || !valid_sha256_digest(runtime_digest)
        || !valid_sha256_digest(snapshot_digest)
    {
        return Err(recovery_decision_error(
            evidence_path,
            "legacy_successor_evidence_invalid",
            "legacy successor verification evidence is missing a strict identity binding",
        ));
    }
    if let Some(receipt) = evidence.get("receipt") {
        let Some(receipt_digest) = evidence["receiptDigest"].as_str() else {
            return Err(recovery_decision_error(
                evidence_path,
                "legacy_successor_evidence_invalid",
                "legacy successor verification receipt digest is missing",
            ));
        };
        let actual = cockpit_protocol::digest_json(receipt).map_err(|error| {
            recovery_decision_error(&evidence_path, "legacy_successor_evidence_invalid", error)
        })?;
        if receipt_digest != actual.to_string() {
            return Err(recovery_decision_error(
                evidence_path,
                "legacy_successor_evidence_invalid",
                "legacy successor verification receipt digest is stale",
            ));
        }
    }
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{successor_id}.close.json"));
    if !close_decision_is_valid_for_status(root, successor_id, expected_repository_id) {
        return Err(recovery_decision_error(
            close_path,
            "legacy_successor_evidence_missing",
            "legacy successor has no valid confirmed close decision",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub struct ArchivedContractRevalidationRequest {
    pub successor_work_item_id: String,
    pub reason: String,
    pub actor: String,
    pub authority_source: String,
    pub resume_condition: String,
    pub evidence_refs: Vec<String>,
    pub policy_refs: Vec<String>,
}

pub fn revalidate_archived_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    request: &ArchivedContractRevalidationRequest,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    validate_work_item_id(&request.successor_work_item_id)?;
    for (field, value) in [
        ("reason", request.reason.as_str()),
        ("actor", request.actor.as_str()),
        ("authoritySource", request.authority_source.as_str()),
        ("resumeCondition", request.resume_condition.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message: format!("{field} must not be empty for archived revalidation"),
            });
        }
    }
    if work_item_id == request.successor_work_item_id {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items"),
            message: "archived revalidation successor must differ from its predecessor".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let manifest_bytes =
        super::read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
            path: manifest_path.clone(),
            source,
        })?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).map_err(|error| ObserverError::State {
            path: manifest_path.clone(),
            message: format!("archived revalidation manifest is invalid: {error}"),
        })?;
    if manifest["state"] != serde_json::json!("archived") {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "archived revalidation requires an archive still awaiting close".into(),
        });
    }
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let current_contract_digest = contract_digest(&contract_path)?;
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence_bytes =
        super::read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
            path: evidence_path.clone(),
            source,
        })?;
    reject_duplicate_json_keys(&evidence_bytes).map_err(|message| ObserverError::State {
        path: evidence_path.clone(),
        message: format!("historical verification evidence JSON is invalid: {message}"),
    })?;
    let evidence_value: serde_json::Value =
        serde_json::from_slice(&evidence_bytes).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!("historical verification evidence JSON is invalid: {error}"),
        })?;
    let historical_contract_digest = evidence_value
        .get("contractDigest")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
        .ok_or_else(|| {
            recovery_decision_error(
                &evidence_path,
                "revalidation_evidence_invalid",
                "historical verification evidence has no valid Contract digest",
            )
        })?;
    let evidence_digest = Digest::sha256_bytes(&evidence_bytes);
    validate_archived_revalidation_evidence(
        &root,
        work_item_id,
        &historical_contract_digest,
        &evidence_digest,
    )?;
    if historical_contract_digest == current_contract_digest {
        return Err(recovery_decision_error(
            contract_path,
            "revalidation_binding_invalid",
            "archived Contract has not changed relative to its historical verification evidence",
        ));
    }
    let expected_evidence_digest = evidence_digest.clone();
    let verified_archive = super::verify_archive_manifest_for_contract_amendment_revalidation(
        &root,
        work_item_id,
        &manifest,
        historical_contract_digest.clone(),
        current_contract_digest,
        evidence_digest,
    )?;
    let summary = verified_archive.archived_summary.clone();
    let outcome = verified_archive.archived_outcome.clone();
    let current_contract_digest = verified_archive.archived_contract_digest.clone();
    let archive_manifest_digest = verified_archive.archive_manifest_digest.clone();
    let predecessor_events_digest = verified_archive
        .archived_events_bytes
        .as_deref()
        .map(Digest::sha256_bytes);
    let evidence_bytes = verified_archive
        .verification_evidence_bytes
        .as_deref()
        .ok_or_else(|| ObserverError::State {
            path: evidence_path.clone(),
            message: "historical verification evidence was not captured by archive validation"
                .into(),
        })?;
    let evidence_digest = Digest::sha256_bytes(evidence_bytes);
    if evidence_digest != expected_evidence_digest {
        return Err(recovery_decision_error(
            &evidence_path,
            "revalidation_evidence_digest_mismatch",
            "captured historical verification evidence changed during revalidation",
        ));
    }
    let captured_evidence_value: serde_json::Value = serde_json::from_slice(evidence_bytes)
        .map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!("historical verification evidence JSON is invalid: {error}"),
        })?;
    if captured_evidence_value
        .get("contractDigest")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
        .as_ref()
        != Some(&historical_contract_digest)
    {
        return Err(recovery_decision_error(
            &evidence_path,
            "revalidation_evidence_invalid",
            "captured verification evidence no longer selects the validated predecessor Contract",
        ));
    }
    let predecessor_finalization_contract_digest = {
        let finalization_path = resource_finalization_decision_path(&root, work_item_id);
        if fs::symlink_metadata(&finalization_path).is_ok() {
            let finalization = read_resource_finalization_receipt(&finalization_path)?;
            let current_contract = read_contract(&contract_path)?;
            validate_resource_finalization_receipt_for(
                &finalization,
                &current_contract.repository_id,
                work_item_id,
                None,
                current_contract.resource_context.as_ref(),
            )
            .map_err(|error| ObserverError::State {
                path: finalization_path.clone(),
                message: format!(
                    "existing provider finalization cannot be bound for archived revalidation: {error}"
                ),
            })?;
            ensure_resource_finalization_base_binding(
                &finalization,
                &current_contract,
                &finalization_path,
            )?;
            Some(finalization.contract_digest.ok_or_else(|| {
                recovery_decision_error(
                    &finalization_path,
                    "revalidation_finalization_binding_invalid",
                    "existing provider finalization has no Contract digest",
                )
            })?)
        } else {
            None
        }
    };
    if let Ok(Some(existing)) = load_recovery_decision(&root, work_item_id, None)
        && existing.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
        && existing.successor_work_item_id.as_deref() == Some(&request.successor_work_item_id)
        && existing.current_contract_digest.as_ref() == Some(&current_contract_digest)
        && existing.predecessor_contract_digest == historical_contract_digest
        && existing.predecessor_verification_evidence_digest.as_ref() == Some(&evidence_digest)
    {
        let mut result = serde_json::to_value(existing).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
        result["state"] = serde_json::json!("idempotent");
        return Ok(result);
    }
    let receipt = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-recovery",
        "decision": "successor",
        "workItemId": work_item_id,
        "repositoryId": repository_id(&root),
        "predecessorWorkItemId": work_item_id,
        "predecessorContractDigest": historical_contract_digest,
        "currentContractDigest": current_contract_digest,
        "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?,
        "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome).map_err(|error| ObserverError::State {
            path: outcome_path.clone(),
            message: error.to_string(),
        })?,
        "predecessorEventsDigest": predecessor_events_digest,
        "predecessorArchiveManifestDigest": archive_manifest_digest,
        "predecessorVerificationEvidenceDigest": evidence_digest,
        "predecessorFinalizationContractDigest": predecessor_finalization_contract_digest,
        "successorWorkItemId": &request.successor_work_item_id,
        "successorBindingMode": "contract_amendment_revalidation",
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "actor": request.actor.trim(),
        "authoritySource": request.authority_source.trim(),
        "reason": request.reason.trim(),
        "evidenceRefs": &request.evidence_refs,
        "policyRefs": &request.policy_refs,
        "decidedAt": now(),
        "resumeCondition": request.resume_condition.trim()
    });
    let recorded = record_recovery_decision(&root, work_item_id, &receipt, runtime)?;
    let mut result = recorded;
    result["state"] = serde_json::json!("recorded");
    result["successorWorkItemId"] = serde_json::json!(request.successor_work_item_id);
    result["successorBindingMode"] = serde_json::json!("contract_amendment_revalidation");
    Ok(result)
}

#[derive(Clone, Debug, Default)]
pub struct ArchivedVerificationRecoveryRequest {
    pub reason: String,
    pub actor: String,
    pub authority_source: String,
    pub evidence_refs: Vec<String>,
    pub policy_refs: Vec<String>,
    pub verification_receipt: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchivedVerificationRecoveryEvidence {
    pub class: String,
    pub path: String,
    pub predecessor_digest: Digest,
    pub current_digest: Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchivedVerificationRecoveryReceipt {
    pub schema_version: u32,
    pub decision_id: String,
    pub decision: String,
    pub work_item_id: String,
    pub repository_id: String,
    pub predecessor_archive_manifest_digest: Digest,
    pub predecessor_contract_digest: Digest,
    pub predecessor_summary_digest: Digest,
    pub predecessor_outcome_digest: Digest,
    pub predecessor_verification_evidence_digest: Digest,
    pub predecessor_evidence_classes_digest: Digest,
    pub current_contract_digest: Digest,
    pub current_repository_snapshot_digest: Digest,
    pub current_source_revision: String,
    pub replaced_judgment: String,
    pub affected_evidence: Vec<ArchivedVerificationRecoveryEvidence>,
    pub verification_receipt_digest: Digest,
    pub verification_receipt: serde_json::Value,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub actor: String,
    pub authority_source: String,
    pub reason: String,
    pub evidence_refs: Vec<String>,
    pub policy_refs: Vec<String>,
    pub decided_at: String,
}

#[derive(Clone)]
struct ArchivedVerificationRecoveryContext {
    archive_manifest_digest: Digest,
    contract_digest: Digest,
    summary_digest: Digest,
    outcome_digest: Digest,
    verification_evidence_digest: Digest,
    evidence_classes_digest: Digest,
    affected_evidence: Vec<ArchivedVerificationRecoveryEvidence>,
}

fn archived_verification_recovery_error(
    path: impl Into<PathBuf>,
    message: impl Into<String>,
) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn archived_verification_recovery_paths(
    root: &Path,
    work_item_id: &str,
) -> Result<Vec<PathBuf>, ObserverError> {
    let decisions = root.join(".ai/decisions");
    let prefix = format!("{work_item_id}.verification-recovery");
    let mut paths = Vec::new();
    let entries = match super::legacy_closeout_source::read_query_directory(&decisions) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(paths),
        Err(source) => {
            return Err(ObserverError::Read {
                path: decisions,
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: decisions.clone(),
            source,
        })?;
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            continue;
        };
        if name == format!("{prefix}.json")
            || (name.starts_with(&format!("{prefix}.")) && name.ends_with(".json"))
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn archived_projection_bindings(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
) -> Result<(Digest, Vec<ArchivedVerificationRecoveryEvidence>), ObserverError> {
    let required = super::custom_required_evidence_classes(contract);
    if required.is_empty() {
        return Err(archived_verification_recovery_error(
            root.join(".ai/work-items/archive"),
            "archived verification recovery requires a custom evidence-class projection",
        ));
    }
    let projection = summary
        .get("evidenceClasses")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| {
            archived_verification_recovery_error(
                root.join(".ai/work-items/archive"),
                "archived Summary is missing evidenceClasses",
            )
        })?;
    if projection.get("schemaVersion") != Some(&serde_json::json!(1)) {
        return Err(archived_verification_recovery_error(
            root.join(".ai/work-items/archive"),
            "archived evidenceClasses schema is invalid",
        ));
    }
    let projection_digest = cockpit_protocol::digest_json(&serde_json::Value::Object(
        projection.clone(),
    ))
    .map_err(|error| {
        archived_verification_recovery_error(root.join(".ai/work-items/archive"), error.to_string())
    })?;
    let items = projection
        .get("items")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            archived_verification_recovery_error(
                root.join(".ai/work-items/archive"),
                "archived evidenceClasses items are missing",
            )
        })?;
    let required_set = required
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    let mut seen_classes = std::collections::BTreeSet::new();
    let mut affected = Vec::new();
    for class_item in items {
        let class_object = class_item.as_object().ok_or_else(|| {
            archived_verification_recovery_error(
                root.join(".ai/work-items/archive"),
                "archived evidenceClasses contains a non-object class",
            )
        })?;
        let class = class_object
            .get("class")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                archived_verification_recovery_error(
                    root.join(".ai/work-items/archive"),
                    "archived evidenceClasses class is missing",
                )
            })?;
        if !required_set.contains(class) || !seen_classes.insert(class) {
            return Err(archived_verification_recovery_error(
                root.join(".ai/work-items/archive"),
                "archived evidenceClasses has an unknown or duplicate class",
            ));
        }
        let evidence = class_object
            .get("evidence")
            .and_then(serde_json::Value::as_array)
            .filter(|values| !values.is_empty())
            .ok_or_else(|| {
                archived_verification_recovery_error(
                    root.join(".ai/work-items/archive"),
                    "archived evidenceClasses class has no evidence",
                )
            })?;
        for evidence_item in evidence {
            let evidence_object = evidence_item.as_object().ok_or_else(|| {
                archived_verification_recovery_error(
                    root.join(".ai/work-items/archive"),
                    "archived evidenceClasses contains a non-object evidence item",
                )
            })?;
            let path = evidence_object
                .get("path")
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| {
                    archived_verification_recovery_error(
                        root.join(".ai/work-items/archive"),
                        "archived evidence item path is missing",
                    )
                })?;
            let predecessor_digest = evidence_object
                .get("digest")
                .and_then(serde_json::Value::as_str)
                .and_then(|value| value.parse::<Digest>().ok())
                .ok_or_else(|| {
                    archived_verification_recovery_error(
                        root.join(path),
                        "archived evidence item digest is invalid",
                    )
                })?;
            let relative = Path::new(path);
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|component| matches!(component, std::path::Component::ParentDir))
            {
                return Err(archived_verification_recovery_error(
                    root.join(path),
                    "archived evidence item path escapes the repository",
                ));
            }
            let evidence_path = root.join(relative);
            let metadata =
                fs::symlink_metadata(&evidence_path).map_err(|source| ObserverError::Read {
                    path: evidence_path.clone(),
                    source,
                })?;
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(archived_verification_recovery_error(
                    evidence_path,
                    "archived evidence item must be a regular non-symlink file",
                ));
            }
            let current_digest =
                Digest::sha256_bytes(&super::read_governance_bytes(&evidence_path).map_err(
                    |source| ObserverError::Read {
                        path: evidence_path.clone(),
                        source,
                    },
                )?);
            affected.push(ArchivedVerificationRecoveryEvidence {
                class: class.into(),
                path: path.into(),
                predecessor_digest,
                current_digest,
            });
        }
    }
    if seen_classes.len() != required.len() || affected.is_empty() {
        return Err(archived_verification_recovery_error(
            root.join(".ai/work-items/archive"),
            "archived evidenceClasses does not cover every required class",
        ));
    }
    Ok((projection_digest, affected))
}

fn load_archived_verification_recovery_context(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
) -> Result<ArchivedVerificationRecoveryContext, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{}.archive.json", contract.work_item_id));
    let manifest_bytes =
        super::read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
            path: manifest_path.clone(),
            source,
        })?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).map_err(|error| {
        archived_verification_recovery_error(
            manifest_path.clone(),
            format!("invalid archive manifest: {error}"),
        )
    })?;
    super::verify_archive_manifest(root, &contract.work_item_id, &manifest)?;
    let summary_path = archive.join(format!("{}.summary.json", contract.work_item_id));
    let outcome_path = archive.join(format!("{}.outcome.json", contract.work_item_id));
    let summary_bytes =
        super::read_governance_bytes(&summary_path).map_err(|source| ObserverError::Read {
            path: summary_path.clone(),
            source,
        })?;
    let outcome_bytes =
        super::read_governance_bytes(&outcome_path).map_err(|source| ObserverError::Read {
            path: outcome_path.clone(),
            source,
        })?;
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let evidence_bytes =
        super::read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
            path: evidence_path.clone(),
            source,
        })?;
    super::reject_duplicate_json_keys(&evidence_bytes)
        .map_err(|message| archived_verification_recovery_error(evidence_path.clone(), message))?;
    let evidence: serde_json::Value = serde_json::from_slice(&evidence_bytes).map_err(|error| {
        archived_verification_recovery_error(
            evidence_path.clone(),
            format!("invalid verification evidence: {error}"),
        )
    })?;
    let predecessor_contract_digest = evidence
        .get("contractDigest")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
        .ok_or_else(|| {
            archived_verification_recovery_error(
                evidence_path.clone(),
                "historical verification evidence has no Contract digest",
            )
        })?;
    let evidence_digest = Digest::sha256_bytes(&evidence_bytes);
    super::validate_archived_revalidation_evidence(
        root,
        &contract.work_item_id,
        &predecessor_contract_digest,
        &evidence_digest,
    )?;
    let contract_path = archive.join(format!("{}.contract.json", contract.work_item_id));
    let current_contract_digest = contract_digest(&contract_path)?;
    if current_contract_digest != predecessor_contract_digest {
        return Err(archived_verification_recovery_error(
            contract_path,
            "archived Contract changed; use Contract amendment revalidation instead",
        ));
    }
    let projection_state = super::evidence_class_projection_state(root, contract, summary, true)?;
    if projection_state == EvidenceState::Complete {
        return Err(archived_verification_recovery_error(
            archive,
            "archived evidenceClasses is already current; recovery is not required",
        ));
    }
    if projection_state != EvidenceState::Stale {
        return Err(archived_verification_recovery_error(
            archive,
            format!("archived evidenceClasses cannot be recovered from state {projection_state:?}"),
        ));
    }
    let (evidence_classes_digest, affected_evidence) =
        archived_projection_bindings(root, contract, summary)?;
    Ok(ArchivedVerificationRecoveryContext {
        archive_manifest_digest: Digest::sha256_bytes(&manifest_bytes),
        contract_digest: current_contract_digest,
        summary_digest: Digest::sha256_bytes(&summary_bytes),
        outcome_digest: Digest::sha256_bytes(&outcome_bytes),
        verification_evidence_digest: evidence_digest,
        evidence_classes_digest,
        affected_evidence,
    })
}

fn validate_archived_verification_recovery_candidate(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    context: &ArchivedVerificationRecoveryContext,
    value: &serde_json::Value,
) -> Result<EvidenceState, ObserverError> {
    let receipt = match serde_json::from_value::<ArchivedVerificationRecoveryReceipt>(value.clone())
    {
        Ok(receipt) => receipt,
        Err(_) => return Ok(EvidenceState::Contradictory),
    };
    let current_snapshot_digest = snapshot_digest(snapshot)?;
    let predecessor_bindings_match = receipt.affected_evidence.len()
        == context.affected_evidence.len()
        && receipt
            .affected_evidence
            .iter()
            .zip(&context.affected_evidence)
            .all(|(candidate, current)| {
                candidate.class == current.class
                    && candidate.path == current.path
                    && candidate.predecessor_digest == current.predecessor_digest
            });
    if receipt.schema_version != 1
        || receipt.decision_id != "archived-verification-recovery"
        || receipt.decision != "replace"
        || receipt.work_item_id != contract.work_item_id
        || receipt.repository_id != repository_id(root).to_string()
        || receipt.predecessor_archive_manifest_digest != context.archive_manifest_digest
        || receipt.predecessor_contract_digest != context.contract_digest
        || receipt.predecessor_summary_digest != context.summary_digest
        || receipt.predecessor_outcome_digest != context.outcome_digest
        || receipt.predecessor_verification_evidence_digest != context.verification_evidence_digest
        || receipt.predecessor_evidence_classes_digest != context.evidence_classes_digest
        || receipt.current_contract_digest != context.contract_digest
        || receipt.replaced_judgment != "evidence_class_projection"
        || !predecessor_bindings_match
        || receipt.runtime_version.trim().is_empty()
        || receipt.actor.trim().is_empty()
        || receipt.authority_source.trim().is_empty()
        || receipt.reason.trim().is_empty()
        || receipt.evidence_refs.is_empty()
        || receipt.decided_at.trim().is_empty()
        || chrono::DateTime::parse_from_rfc3339(&receipt.decided_at).is_err()
    {
        return Ok(EvidenceState::Contradictory);
    }
    if !valid_git_object_id(&receipt.current_source_revision) {
        return Ok(EvidenceState::Contradictory);
    }
    if receipt.current_repository_snapshot_digest != current_snapshot_digest
        || receipt.affected_evidence != context.affected_evidence
    {
        return Ok(EvidenceState::Stale);
    }
    if !context
        .affected_evidence
        .iter()
        .any(|item| item.predecessor_digest != item.current_digest)
    {
        return Ok(EvidenceState::Stale);
    }
    if let Some(runtime) = current_runtime
        && (receipt.runtime_version != runtime.runtime_version
            || receipt.runtime_digest != runtime.runtime_digest)
    {
        return Ok(EvidenceState::Stale);
    }
    let typed: cockpit_verification::VerificationReceipt =
        match serde_json::from_value(receipt.verification_receipt.clone()) {
            Ok(value) => value,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
    if !typed.passed
        || typed.work_item_id.as_deref() != Some(contract.work_item_id.as_str())
        || typed.repository_id.as_deref() != Some(receipt.repository_id.as_str())
        || typed.runtime_version.as_deref() != Some(receipt.runtime_version.as_str())
        || typed.runtime_digest.as_deref() != Some(receipt.runtime_digest.to_string().as_str())
        || typed.plan_receipt.as_ref().is_none_or(|plan| {
            plan.repository_snapshot_digest.as_deref()
                != Some(current_snapshot_digest.to_string().as_str())
                || plan.coverage_manifest.is_none()
        })
        || !super::validate_execution_boundary_receipt(&typed)
    {
        return Ok(EvidenceState::Contradictory);
    }
    let receipt_digest =
        cockpit_protocol::digest_json(&receipt.verification_receipt).map_err(|error| {
            archived_verification_recovery_error(root.join(".ai/decisions"), error.to_string())
        })?;
    if receipt.verification_receipt_digest != receipt_digest {
        return Ok(EvidenceState::Contradictory);
    }
    let _ = summary;
    Ok(EvidenceState::Complete)
}

pub(crate) fn archived_verification_recovery_state(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
) -> Result<EvidenceState, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let context = match load_archived_verification_recovery_context(&root, contract, summary) {
        Ok(context) => context,
        Err(error) if error.to_string().contains("already current") => {
            return Ok(EvidenceState::Complete);
        }
        Err(error) => return Err(error),
    };
    let paths = archived_verification_recovery_paths(&root, &contract.work_item_id)?;
    if paths.is_empty() {
        return Ok(EvidenceState::Stale);
    }
    let mut valid = 0;
    let mut result = EvidenceState::Stale;
    for path in paths {
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Ok(EvidenceState::Contradictory);
        }
        let bytes = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if super::reject_duplicate_json_keys(&bytes).is_err() {
            return Ok(EvidenceState::Contradictory);
        }
        let value: serde_json::Value = match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(_) => return Ok(EvidenceState::Contradictory),
        };
        match validate_archived_verification_recovery_candidate(
            &root,
            contract,
            summary,
            snapshot,
            current_runtime,
            &context,
            &value,
        )? {
            EvidenceState::Complete => {
                valid += 1;
                result = EvidenceState::Complete;
            }
            EvidenceState::Contradictory => return Ok(EvidenceState::Contradictory),
            EvidenceState::Stale => {}
            EvidenceState::Missing | EvidenceState::Unknown => {}
        }
    }
    if valid > 1 {
        Ok(EvidenceState::Contradictory)
    } else {
        Ok(result)
    }
}

pub fn require_archived_verification_recovery_preconditions(
    root: &Path,
    work_item_id: &str,
    snapshot: &RepositorySnapshot,
    current_runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let summary_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.summary.json"));
    let summary = read_json(&summary_path)?;
    let state = archived_verification_recovery_state(
        &root,
        &contract,
        &summary,
        snapshot,
        Some(current_runtime),
    )?;
    if state == EvidenceState::Complete {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery is already recorded for the current source snapshot",
        ));
    }
    if state == EvidenceState::Contradictory {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery has contradictory existing evidence",
        ));
    }
    Ok(())
}

pub fn record_archived_verification_recovery_with_runtime(
    root: &Path,
    work_item_id: &str,
    request: &ArchivedVerificationRecoveryRequest,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    for (field, value) in [
        ("reason", request.reason.as_str()),
        ("actor", request.actor.as_str()),
        ("authoritySource", request.authority_source.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(archived_verification_recovery_error(
                root.join(".ai/decisions"),
                format!("{field} must not be empty for archived verification recovery"),
            ));
        }
    }
    if request.evidence_refs.is_empty()
        || request
            .evidence_refs
            .iter()
            .any(|value| value.trim().is_empty())
    {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery requires non-empty evidence references",
        ));
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let archive = root.join(".ai/work-items/archive");
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let active_contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if fs::symlink_metadata(&active_contract).is_ok() {
        return Err(archived_verification_recovery_error(
            active_contract,
            "archived verification recovery cannot run when an active Contract has the same identity",
        ));
    }
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let summary = read_json(&summary_path)?;
    let context = load_archived_verification_recovery_context(&root, &contract, &summary)?;
    let bound = bind_typed_verification_receipt(
        &request.verification_receipt,
        work_item_id,
        &repository_id(&root).to_string(),
        &runtime.runtime_version,
        &runtime.runtime_digest,
    )?
    .ok_or_else(|| {
        archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery requires a strict typed verification receipt",
        )
    })?;
    let typed: cockpit_verification::VerificationReceipt = serde_json::from_value(bound.clone())
        .map_err(|error| {
            archived_verification_recovery_error(
                root.join(".ai/decisions"),
                format!("invalid current verification receipt: {error}"),
            )
        })?;
    let plan = typed.plan_receipt.as_ref().ok_or_else(|| {
        archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "archived verification recovery requires a coverage plan receipt",
        )
    })?;
    if plan.repository_snapshot_digest.as_deref()
        != Some(snapshot_digest(snapshot)?.to_string().as_str())
        || plan.coverage_manifest.is_none()
        || !super::validate_execution_boundary_receipt(&typed)
    {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "current verification receipt is not a complete execution-boundary receipt",
        ));
    }
    let verification_receipt_digest = cockpit_protocol::digest_json(&bound).map_err(|error| {
        archived_verification_recovery_error(root.join(".ai/decisions"), error.to_string())
    })?;
    let validation_context = context.clone();
    let value = serde_json::to_value(ArchivedVerificationRecoveryReceipt {
        schema_version: 1,
        decision_id: "archived-verification-recovery".into(),
        decision: "replace".into(),
        work_item_id: work_item_id.into(),
        repository_id: repository_id(&root).to_string(),
        predecessor_archive_manifest_digest: context.archive_manifest_digest,
        predecessor_contract_digest: context.contract_digest.clone(),
        predecessor_summary_digest: context.summary_digest,
        predecessor_outcome_digest: context.outcome_digest,
        predecessor_verification_evidence_digest: context.verification_evidence_digest,
        predecessor_evidence_classes_digest: context.evidence_classes_digest,
        current_contract_digest: context.contract_digest,
        current_repository_snapshot_digest: snapshot_digest(snapshot)?,
        current_source_revision: snapshot.head.clone().ok_or_else(|| {
            archived_verification_recovery_error(
                root.join(".ai/decisions"),
                "archived verification recovery requires a current source revision",
            )
        })?,
        replaced_judgment: "evidence_class_projection".into(),
        affected_evidence: context.affected_evidence.clone(),
        verification_receipt_digest,
        verification_receipt: bound,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        actor: request.actor.clone(),
        authority_source: request.authority_source.clone(),
        reason: request.reason.clone(),
        evidence_refs: request.evidence_refs.clone(),
        policy_refs: request.policy_refs.clone(),
        decided_at: now(),
    })
    .map_err(|error| {
        archived_verification_recovery_error(root.join(".ai/decisions"), error.to_string())
    })?;
    if validate_archived_verification_recovery_candidate(
        &root,
        &contract,
        &summary,
        snapshot,
        Some(runtime),
        &validation_context,
        &value,
    )? != EvidenceState::Complete
    {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "new archived verification recovery candidate failed self-validation",
        ));
    }
    let candidate_state =
        archived_verification_recovery_state(&root, &contract, &summary, snapshot, Some(runtime))?;
    if candidate_state == EvidenceState::Complete {
        return Err(archived_verification_recovery_error(
            root.join(".ai/decisions"),
            "an archived verification recovery is already valid for this source and Runtime",
        ));
    }
    let decisions = root.join(".ai/decisions");
    fs::create_dir_all(&decisions).map_err(|source| ObserverError::Read {
        path: decisions.clone(),
        source,
    })?;
    let canonical_path = decisions.join(format!("{work_item_id}.verification-recovery.json"));
    let destination = if !canonical_path.exists() {
        canonical_path
    } else {
        let digest = cockpit_protocol::digest_json(&value).map_err(|error| {
            archived_verification_recovery_error(decisions.clone(), error.to_string())
        })?;
        decisions.join(format!(
            "{work_item_id}.verification-recovery.{}.json",
            digest.to_string().trim_start_matches("sha256:")
        ))
    };
    atomic_json(&destination, &value)?;
    Ok(value)
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum RetryWritePoint {
    Prepared,
    Bound,
    Committed,
}

#[cfg(test)]
std::thread_local! {
    static EXIT_AT_RETRY_WRITE: std::cell::Cell<Option<RetryWritePoint>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn retry_write_point(point: RetryWritePoint) {
    if EXIT_AT_RETRY_WRITE.get() == Some(point) {
        std::process::exit(74);
    }
}

pub fn record_recovery_decision(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let lifecycle_guard = acquire_lifecycle_lock(&root, work_item_id)?;
    let contract_path = work_item_artifact_path(&root, work_item_id, "contract.json")?;
    let summary_path = work_item_artifact_path(&root, work_item_id, "summary.json")?;
    let contract = read_contract(&contract_path)?;
    let mut typed: RecoveryDecisionReceipt =
        serde_json::from_value(receipt.clone()).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: format!("invalid recovery decision receipt: {error}"),
        })?;
    if let Err(original_error) = validate_recovery_predecessor_bindings(
        &root,
        work_item_id,
        &typed,
        Some(runtime),
        &contract_path,
        &summary_path,
        None,
    ) {
        if typed.decision == "retry"
            && let Some(projected) = project_committed_retry(
                &lifecycle_guard,
                &root,
                work_item_id,
                &contract_path,
                &summary_path,
                &typed,
                runtime,
            )?
        {
            return Ok(projected);
        }
        return Err(original_error);
    }
    if typed.decision == "successor"
        && typed.successor_binding_mode.as_deref() == Some("existing_active_successor")
    {
        typed.runtime_version = runtime.runtime_version.clone();
        typed.runtime_digest = runtime.runtime_digest.clone();
    }
    let mut legacy_successor_binding = false;
    let mut existing_active_successor = None;
    if matches!(typed.decision.as_str(), "successor" | "supersede") {
        let Some(successor_id) = typed.successor_work_item_id.as_deref() else {
            return Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message: "successor recovery decision requires successorWorkItemId".into(),
            });
        };
        validate_work_item_id(successor_id)?;
        if successor_id == work_item_id {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: "successor Work Item equals predecessor".into(),
            });
        }
        if typed.decision == "successor"
            && let Ok(Some(existing)) = load_recovery_decision(&root, work_item_id, Some(runtime))
            && existing.decision == "successor"
            && existing.successor_work_item_id.as_deref() != Some(successor_id)
        {
            return Err(recovery_decision_error(
                root.join(".ai/decisions"),
                "competing_successor",
                "predecessor already has a different successor; supersede or continue that lineage instead of creating a competing Work Item",
            ));
        }
        if typed.decision == "successor" {
            existing_active_successor =
                existing_active_successor_binding(&root, &contract, &typed)?;
        }
        if typed.decision == "successor"
            && existing_active_successor.is_none()
            && work_item_artifact_path_optional(&root, successor_id, "contract.json")?.is_some()
        {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: "successor Work Item already exists".into(),
            });
        }
        if typed.decision == "supersede" {
            legacy_successor_binding =
                validate_recovery_successor_binding(&root, work_item_id, &typed)?;
        }
    }
    if legacy_successor_binding {
        typed.successor_binding_mode = Some("legacy_terminal_evidence".into());
    }
    let value = serde_json::to_value(&typed).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let decisions_dir = root.join(".ai/decisions");
    fs::create_dir_all(&decisions_dir).map_err(|source| ObserverError::Read {
        path: decisions_dir.clone(),
        source,
    })?;
    let canonical_path = decisions_dir.join(format!("{work_item_id}.recovery.json"));
    let path = if fs::symlink_metadata(&canonical_path).is_ok() {
        if is_regular_non_symlink(&canonical_path).is_ok_and(|is_file| is_file)
            && read_json(&canonical_path).is_ok_and(|existing| existing == value)
        {
            return Ok(value);
        }
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: canonical_path.clone(),
                message: error.to_string(),
            })?;
        versioned_recovery_path(&decisions_dir, work_item_id, &digest)
    } else {
        canonical_path
    };
    if fs::symlink_metadata(&path).is_ok() {
        let existing = read_json(&path)?;
        if existing == value {
            return Ok(existing);
        }
        return Err(ObserverError::State {
            path,
            message: "recovery decision receipt already exists with different content".into(),
        });
    }
    if typed.decision == "retry" {
        publish_retry_decision(
            &lifecycle_guard,
            &root,
            work_item_id,
            &contract_path,
            &summary_path,
            &path,
            &value,
        )?;
        return Ok(value);
    }
    atomic_json(&path, &value)?;
    if typed.decision == "successor" {
        let successor_id = typed
            .successor_work_item_id
            .as_deref()
            .expect("validated successor decision");
        let (
            successor_contract_path,
            mut successor_contract,
            successor_summary_path,
            mut successor_summary,
            backups,
        ) = if let Some(binding) = existing_active_successor {
            let backups = Some((binding.contract.clone(), binding.summary.clone()));
            (
                binding.contract_path,
                binding.contract,
                binding.summary_path,
                binding.summary,
                backups,
            )
        } else {
            let mode = contract.mode.as_deref().unwrap_or("implementation");
            scaffold_work_item_for_recovery(&root, successor_id, mode)?;
            let successor_contract_path = root
                .join(".ai/work-items/active")
                .join(format!("{successor_id}.contract.json"));
            let successor_summary_path = root
                .join(".ai/work-items/active")
                .join(format!("{successor_id}.summary.json"));
            (
                successor_contract_path.clone(),
                read_json(&successor_contract_path)?,
                successor_summary_path.clone(),
                read_json(&successor_summary_path)?,
                None,
            )
        };
        successor_contract["predecessorWorkItemId"] = serde_json::json!(work_item_id);
        successor_contract["predecessorContractDigest"] = serde_json::json!(
            typed
                .current_contract_digest
                .as_ref()
                .unwrap_or(&typed.predecessor_contract_digest)
                .to_string()
        );
        successor_contract["recoveryDecisionPath"] =
            serde_json::json!(repository_relative_path(&root, &path));
        if let Err(error) = atomic_json(&successor_contract_path, &successor_contract) {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        successor_summary["predecessorWorkItemId"] = serde_json::json!(work_item_id);
        successor_summary["predecessorContractDigest"] = serde_json::json!(
            typed
                .current_contract_digest
                .as_ref()
                .unwrap_or(&typed.predecessor_contract_digest)
                .to_string()
        );
        successor_summary["recoveryDecisionPath"] =
            serde_json::json!(repository_relative_path(&root, &path));
        if let Err(error) = atomic_json(&successor_summary_path, &successor_summary) {
            if let Some((original_contract, original_summary)) = backups {
                let _ = atomic_json(&successor_contract_path, &original_contract);
                let _ = atomic_json(&successor_summary_path, &original_summary);
            }
            let _ = fs::remove_file(&path);
            return Err(error);
        }
    }
    Ok(value)
}

pub fn record_selected_successor_lineage_recovery(
    root: &Path,
    root_work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(root_work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let typed: SelectedSuccessorLineageRecoveryReceipt = serde_json::from_value(receipt.clone())
        .map_err(|error| {
            recovery_decision_error(
                root.join(".ai/decisions"),
                "lineage_recovery_schema_invalid",
                format!("invalid selected successor lineage recovery receipt: {error}"),
            )
        })?;
    validate_selected_successor_lineage_recovery(&typed).map_err(|error| {
        recovery_decision_error(
            root.join(".ai/decisions"),
            "lineage_recovery_invalid",
            error.to_string(),
        )
    })?;
    if typed.root_work_item_id != root_work_item_id {
        return Err(recovery_decision_error(
            root.join(".ai/decisions"),
            "lineage_recovery_root_mismatch",
            "selected lineage root does not match the requested Work Item",
        ));
    }
    validate_selected_successor_lineage_binding(&root, &typed, Some(runtime))?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, root_work_item_id)?;
    let value = serde_json::to_value(&typed).map_err(|error| {
        recovery_decision_error(
            root.join(".ai/decisions"),
            "lineage_recovery_serialize_failed",
            error.to_string(),
        )
    })?;
    let decisions = root.join(".ai/decisions");
    fs::create_dir_all(&decisions).map_err(|source| ObserverError::Read {
        path: decisions.clone(),
        source,
    })?;
    let canonical = decisions.join(format!(
        "{root_work_item_id}.selected-successor-lineage-recovery.json"
    ));
    let destination = if !canonical.exists() {
        canonical
    } else if is_regular_non_symlink(&canonical).is_ok_and(|is_file| is_file)
        && read_json(&canonical).is_ok_and(|existing| existing == value)
    {
        return Ok(value);
    } else {
        let digest = cockpit_protocol::digest_json(&value).map_err(|error| {
            recovery_decision_error(
                decisions.clone(),
                "lineage_recovery_digest_invalid",
                error.to_string(),
            )
        })?;
        decisions.join(format!(
            "{root_work_item_id}.selected-successor-lineage-recovery.{}.json",
            digest.to_string().trim_start_matches("sha256:")
        ))
    };
    if fs::symlink_metadata(&destination).is_ok() {
        let existing = read_json(&destination)?;
        if existing == value {
            return Ok(existing);
        }
        return Err(recovery_decision_error(
            destination,
            "lineage_recovery_replay_mismatch",
            "selected successor lineage recovery receipt already exists with different content",
        ));
    }
    atomic_json(&destination, &value)?;
    Ok(value)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CloseoutRecoveryFile {
    path: String,
    bytes: Vec<u8>,
}

struct CloseoutRecoveryPlanFacts {
    work_item_id: String,
    source_repository_id: String,
    destination_repository_id: String,
    source_status: WorkItemStatusSnapshot,
    source_snapshot_digest: Digest,
    destination_snapshot_digest: Digest,
    contract_digest: Digest,
    files: Vec<CloseoutRecoveryFile>,
    existing_files: BTreeSet<String>,
    provider_facts: serde_json::Value,
}

fn closeout_status_projection(status: &WorkItemStatusSnapshot) -> serde_json::Value {
    serde_json::json!({
        "repositoryId": status.repository_id,
        "workItemId": status.work_item_id,
        "lifecyclePhase": status.lifecycle_phase,
        "governanceState": status.governance_state,
        "blocking": status.blocking,
        "humanDecisionRequired": status.human_decision_required,
        "verification": status.verification,
        "blockers": status.blockers,
        "missingEvidence": status.missing_evidence,
        "unknowns": status.unknowns,
        "diagnostics": status.diagnostics,
    })
}

fn validate_closeout_final_report(
    root: &Path,
    work_item_id: &str,
    expected_repository_id: &str,
    close: &serde_json::Value,
) -> Result<(), ObserverError> {
    let final_report = close.get("finalReport").ok_or_else(|| {
        closeout_recovery_error(
            root,
            "closeout_recovery_close_report_missing",
            format!("historical close decision has no final report for {work_item_id}"),
        )
    })?;
    let verification_ref = format!(".ai/evidence/{work_item_id}.verification.json");
    if final_report["format"] != serde_json::json!("ai-cockpit.task-outcome")
        || final_report["schemaVersion"] != serde_json::json!(1)
        || final_report["workItemId"] != serde_json::json!(work_item_id)
        || final_report["status"] != serde_json::json!("verified")
        || final_report["humanStatusColor"] != serde_json::json!("green")
        || final_report["bindings"]["repositoryId"] != serde_json::json!(expected_repository_id)
        || final_report["bindings"]["workItemId"] != serde_json::json!(work_item_id)
        || !final_report["bindings"]["evidenceRefs"]
            .as_array()
            .is_some_and(|refs| refs.iter().any(|value| value == &verification_ref))
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_close_report_invalid",
            format!(
                "historical close report is not a repository-bound verified report for {work_item_id}"
            ),
        ));
    }

    Ok(())
}

fn validate_closeout_history_chain(
    root: &Path,
    work_item_id: &str,
    expected_repository_id: &str,
    visited: &mut BTreeSet<String>,
) -> Result<serde_json::Value, ObserverError> {
    validate_closeout_history_chain_inner(
        root,
        work_item_id,
        expected_repository_id,
        visited,
        true,
        &mut BTreeSet::new(),
    )
}

fn validate_closeout_history_chain_inner(
    root: &Path,
    work_item_id: &str,
    expected_repository_id: &str,
    visited: &mut BTreeSet<String>,
    check_registration: bool,
    completed: &mut BTreeSet<String>,
) -> Result<serde_json::Value, ObserverError> {
    if !visited.insert(work_item_id.to_owned()) || visited.len() > 32 {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_history_cycle",
            "historical closeout successor chain is cyclic or exceeds the supported depth",
        ));
    }
    let valid_close = if check_registration {
        close_decision_is_valid_for_status(root, work_item_id, expected_repository_id)
    } else {
        super::historical_compatibility::close_decision_is_valid_without_source_registration(
            root,
            work_item_id,
            expected_repository_id,
        )
    };
    if !valid_close {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_close_invalid",
            format!("historical close decision is invalid for {work_item_id}"),
        ));
    }

    let close_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let close: serde_json::Value = read_json(&close_path)?;
    validate_closeout_final_report(root, work_item_id, expected_repository_id, &close)?;
    let archive = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest: serde_json::Value = read_json(&archive)?;
    if manifest["workItemId"] != serde_json::json!(work_item_id)
        || manifest["state"] != serde_json::json!("archived")
        || manifest["closeRequired"] != serde_json::json!(true)
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_archive_invalid",
            format!("historical archive manifest is not a closed archive for {work_item_id}"),
        ));
    }
    verify_archive_manifest(root, work_item_id, &manifest)?;

    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    if contract.work_item_id != work_item_id || contract.repository_id != expected_repository_id {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_contract_mismatch",
            format!("historical Contract identity does not match {work_item_id}"),
        ));
    }
    let canonical_contract_digest = contract_digest(&contract_path)?;
    let provider_facts = closeout_recovery_provider_facts(
        root,
        work_item_id,
        expected_repository_id,
        &contract,
        check_registration,
    )?
    .current;

    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    if !is_regular_non_symlink(&evidence_path)? {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_verification_missing",
            format!("historical verification evidence is missing for {work_item_id}"),
        ));
    }
    let evidence_bytes =
        super::read_governance_bytes(&evidence_path).map_err(|source| ObserverError::Read {
            path: evidence_path.clone(),
            source,
        })?;
    reject_duplicate_json_keys(&evidence_bytes).map_err(|message| {
        closeout_recovery_error(
            root,
            "closeout_recovery_verification_invalid",
            format!("historical verification evidence JSON is invalid: {message}"),
        )
    })?;
    let evidence_value: serde_json::Value =
        serde_json::from_slice(&evidence_bytes).map_err(|error| {
            closeout_recovery_error(
                root,
                "closeout_recovery_verification_invalid",
                format!("historical verification evidence JSON is invalid: {error}"),
            )
        })?;
    let envelope: VerificationEvidenceEnvelope =
        serde_json::from_value(evidence_value).map_err(|error| {
            closeout_recovery_error(
                root,
                "closeout_recovery_verification_invalid",
                format!("historical verification evidence schema is invalid: {error}"),
            )
        })?;
    let Some(historical_contract_digest) = envelope.contract_digest.as_ref() else {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_verification_invalid",
            format!("historical verification evidence has no Contract binding for {work_item_id}"),
        ));
    };
    let evidence_digest = Digest::sha256_bytes(&evidence_bytes);
    validate_archived_revalidation_evidence(
        root,
        work_item_id,
        historical_contract_digest,
        &evidence_digest,
    )?;

    if historical_contract_digest != &canonical_contract_digest {
        let recovery = load_recovery_decision(root, work_item_id, None)?.ok_or_else(|| {
            closeout_recovery_error(
                root,
                "closeout_recovery_revalidation_missing",
                format!("amended historical Contract has no valid successor revalidation for {work_item_id}"),
            )
        })?;
        if recovery.decision != "successor"
            || recovery.successor_binding_mode.as_deref() != Some("contract_amendment_revalidation")
            || recovery.predecessor_contract_digest != *historical_contract_digest
            || recovery.current_contract_digest.as_ref() != Some(&canonical_contract_digest)
            || recovery.predecessor_verification_evidence_digest.as_ref() != Some(&evidence_digest)
        {
            return Err(closeout_recovery_error(
                root,
                "closeout_recovery_revalidation_mismatch",
                format!(
                    "historical verification and successor revalidation do not bind {work_item_id}"
                ),
            ));
        }
        let legacy_successor = validate_recovery_successor_binding(root, work_item_id, &recovery)?;
        let successor_id = recovery.successor_work_item_id.as_deref().ok_or_else(|| {
            closeout_recovery_error(
                root,
                "closeout_recovery_successor_missing",
                "successor identity is missing",
            )
        })?;
        if legacy_successor {
            completed.insert(successor_id.to_owned());
        } else {
            validate_closeout_history_chain_inner(
                root,
                successor_id,
                expected_repository_id,
                visited,
                check_registration,
                completed,
            )?;
        }
    }
    completed.insert(work_item_id.to_owned());
    if completed.len() > 32 {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_history_budget",
            "historical dependency closure exceeds 32 Work Items",
        ));
    }
    visited.remove(work_item_id);
    Ok(provider_facts)
}

struct CloseoutRecoveryProviderFacts {
    current: serde_json::Value,
    closed: serde_json::Value,
    appended_path: Option<String>,
}

fn closeout_recovery_closed_head(
    root: &Path,
    work_item_id: &str,
    close: &serde_json::Value,
) -> Result<
    (
        cockpit_protocol::ResourceFinalizationReceipt,
        PathBuf,
        Digest,
        u64,
    ),
    ObserverError,
> {
    let invalid = || {
        closeout_recovery_error(
            root,
            "closeout_recovery_provider_binding_invalid",
            "close does not bind an exact historical finalization head",
        )
    };
    let relative = close["resourceFinalizationHeadPath"]
        .as_str()
        .ok_or_else(invalid)?;
    let sequence = close["resourceFinalizationSequence"]
        .as_u64()
        .ok_or_else(invalid)?;
    closeout_recovery_relative_file(root, relative, work_item_id)?;
    let path = root.join(relative);
    let receipt = if sequence == 0 {
        if relative != format!(".ai/decisions/{work_item_id}.finalize.json") {
            return Err(invalid());
        }
        read_resource_finalization_receipt(&path)?
    } else {
        let transition = super::resource_lifecycle::read_resource_finalization_transition(&path)?;
        let digest = cockpit_protocol::digest_json(
            &serde_json::to_value(&transition).map_err(|_| invalid())?,
        )
        .map_err(|_| invalid())?;
        if transition.sequence != sequence
            || relative
                != format!(
                    ".ai/decisions/{work_item_id}.finalize.{}.json",
                    digest.as_str().trim_start_matches("sha256:")
                )
        {
            return Err(invalid());
        }
        transition.receipt
    };
    let digest =
        cockpit_protocol::digest_json(&serde_json::to_value(&receipt).map_err(|_| invalid())?)
            .map_err(|_| invalid())?;
    if close["resourceFinalizationHeadDigest"] != serde_json::json!(digest) {
        return Err(invalid());
    }
    Ok((receipt, path, digest, sequence))
}

fn closeout_recovery_provider_facts(
    root: &Path,
    work_item_id: &str,
    expected_repository_id: &str,
    contract: &Contract,
    validate_close_projection: bool,
) -> Result<CloseoutRecoveryProviderFacts, ObserverError> {
    let (_, archived_contract_file_digest) =
        crate::resource_lifecycle::archived_contract_digest(root, work_item_id)?;
    let resource_context = effective_resource_context(root, work_item_id, contract)?;
    let mut facts = CloseoutRecoveryProviderFacts {
        current: serde_json::Value::Null,
        closed: serde_json::Value::Null,
        appended_path: None,
    };
    if let Some(resource_context) = resource_context.as_ref() {
        let (receipt, head_path, head_digest, sequence) =
            resolve_resource_finalization_head(root, work_item_id)?;
        let validate_member = |member: &cockpit_protocol::ResourceFinalizationReceipt,
                               path: &Path|
         -> Result<(), ObserverError> {
            validate_resource_finalization_receipt_for(
                member,
                expected_repository_id,
                work_item_id,
                Some(&archived_contract_file_digest),
                Some(resource_context),
            )
            .map_err(|error| {
                closeout_recovery_error(
                    root,
                    "closeout_recovery_provider_binding_invalid",
                    error.to_string(),
                )
            })?;
            ensure_resource_finalization_base_binding(member, contract, path)?;
            validate_historical_finalization(root, member, path)?;
            Ok(())
        };
        validate_member(&receipt, &head_path)?;
        let close = read_json(&root.join(format!(".ai/decisions/{work_item_id}.close.json")))?;
        let (closed, closed_path, closed_digest, closed_sequence) =
            closeout_recovery_closed_head(root, work_item_id, &close)?;
        if closed_path != head_path {
            validate_member(&closed, &closed_path)?;
        }
        if head_path != closed_path || head_digest != closed_digest || sequence != closed_sequence {
            let transition =
                super::resource_lifecycle::read_resource_finalization_transition(&head_path)?;
            if close["humanDecision"] != "approved"
                || closed_sequence.checked_add(1) != Some(sequence)
                || closed.result.disposition
                    != cockpit_protocol::ResourceFinalizationDisposition::Retained
                || receipt.result.disposition
                    != cockpit_protocol::ResourceFinalizationDisposition::Deleted
                || receipt.runtime_version != closed.runtime_version
                || receipt.runtime_digest != closed.runtime_digest
            {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_provider_binding_invalid",
                    "unsupported finalization extension after the bound close",
                ));
            }
            cockpit_protocol::validate_resource_finalization_transition(
                &closed,
                &transition,
                sequence,
            )
            .map_err(|error| {
                closeout_recovery_error(
                    root,
                    "closeout_recovery_provider_binding_invalid",
                    error.to_string(),
                )
            })?;
            super::resource_lifecycle::verify_resource_finalization_internal(
                root,
                work_item_id,
                None,
            )?;
            facts.appended_path = Some(repository_relative_path(root, &head_path));
        }
        if validate_close_projection
            && closed_finalization_projection_kind(
                root,
                work_item_id,
                &closed,
                &closed_path,
                &closed_digest,
                closed_sequence,
                expected_repository_id,
            )
            .is_none()
        {
            return Err(closeout_recovery_error(
                root,
                "closeout_recovery_provider_binding_invalid",
                "historical finalization head is not bound to the close decision",
            ));
        }
        let encode = |member: &cockpit_protocol::ResourceFinalizationReceipt,
                      path: &Path,
                      digest: &Digest,
                      sequence: u64| {
            serde_json::json!({
                "provider": member.provider, "resourceContext": resource_context,
                "pullRequest": member.pull_request, "finalizationSequence": sequence,
                "finalizationHeadDigest": digest, "finalizationHeadPath": repository_relative_path(root, path),
            })
        };
        facts.current = encode(&receipt, &head_path, &head_digest, sequence);
        facts.closed = encode(&closed, &closed_path, &closed_digest, closed_sequence);
    } else if fs::symlink_metadata(resource_finalization_decision_path(root, work_item_id)).is_ok()
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_provider_binding_invalid",
            "historical provider finalization exists without a Contract or resource-context binding",
        ));
    }
    Ok(facts)
}

pub(super) fn closeout_recovery_payload_matches(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
    binding: &serde_json::Value,
) -> bool {
    let validate = || -> Result<bool, ObserverError> {
        let contract_path = root.join(format!(
            ".ai/work-items/archive/{work_item_id}.contract.json"
        ));
        let contract = read_contract(&contract_path)?;
        if contract.work_item_id != work_item_id
            || contract.repository_id != repository_id
            || binding["contractDigest"] != serde_json::json!(contract_digest(&contract_path)?)
        {
            return Ok(false);
        }
        let provider =
            closeout_recovery_provider_facts(root, work_item_id, repository_id, &contract, false)?;
        let appended = if binding["providerFacts"] == provider.current {
            None
        } else if binding["providerFacts"] == provider.closed && provider.appended_path.is_some() {
            provider.appended_path
        } else {
            return Ok(false);
        };
        let manifest = read_json(&root.join(format!(
            ".ai/work-items/archive/{work_item_id}.archive.json"
        )))?;
        verify_archive_manifest(root, work_item_id, &manifest)?;
        let files = closeout_recovery_collect_source_files(root, work_item_id, &manifest)?;
        let mut observed = closeout_recovery_file_digests(&files);
        if let Some(appended) = appended
            && !binding["fileDigests"]
                .as_array()
                .is_some_and(|files| files.iter().any(|file| file["path"] == appended))
        {
            observed.retain(|file| file["path"] != appended);
        }
        Ok(binding["fileDigests"] == serde_json::json!(observed))
    };
    validate().unwrap_or(false)
}

fn closeout_recovery_file_digests(files: &[CloseoutRecoveryFile]) -> Vec<serde_json::Value> {
    files
        .iter()
        .map(|file| {
            serde_json::json!({
                "path": file.path,
                "digest": Digest::sha256_bytes(&file.bytes),
                "sizeBytes": file.bytes.len(),
            })
        })
        .collect()
}

fn closeout_recovery_error(
    root: &Path,
    code: &'static str,
    message: impl Into<String>,
) -> ObserverError {
    ObserverError::State {
        path: root.join(".ai/decisions"),
        message: format!("{code}: {}", message.into()),
    }
}

fn closeout_recovery_relative_file(
    root: &Path,
    relative: &str,
    work_item_id: &str,
) -> Result<CloseoutRecoveryFile, ObserverError> {
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        || !relative_path.starts_with(".ai")
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_path_invalid",
            format!("evidence path is not a repository-local .ai path: {relative}"),
        ));
    }
    let prefixes = [
        format!(".ai/work-items/archive/{work_item_id}."),
        format!(".ai/evidence/{work_item_id}."),
        format!(".ai/decisions/{work_item_id}."),
    ];
    if !prefixes
        .iter()
        .any(|prefix| relative.starts_with(prefix.as_str()))
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_path_invalid",
            format!("evidence path escapes the selected Work Item: {relative}"),
        ));
    }
    let path = root.join(relative_path);
    let mut parent = root.to_path_buf();
    let components = relative_path.components().collect::<Vec<_>>();
    for component in components.iter().take(components.len().saturating_sub(1)) {
        parent.push(component.as_os_str());
        match fs::symlink_metadata(&parent) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_path_invalid",
                    format!("evidence path has a symlinked parent: {relative}"),
                ));
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_path_invalid",
                    format!("evidence path parent is not a directory: {relative}"),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(source) => {
                return Err(ObserverError::Read {
                    path: parent,
                    source,
                });
            }
        }
    }
    if !is_regular_non_symlink(&path)? {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_file_invalid",
            format!("evidence must be a regular non-symlink file: {relative}"),
        ));
    }
    let metadata = fs::metadata(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    if metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64 {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_file_too_large",
            format!("evidence exceeds the supported size limit: {relative}"),
        ));
    }
    let bytes = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    Ok(CloseoutRecoveryFile {
        path: relative.into(),
        bytes,
    })
}

fn closeout_recovery_add_source_file(
    root: &Path,
    work_item_id: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    relative: &str,
    expected_digest: Option<&str>,
) -> Result<(), ObserverError> {
    let file = closeout_recovery_relative_file(root, relative, work_item_id)?;
    let actual_digest = Digest::sha256_bytes(&file.bytes).to_string();
    if expected_digest.is_some_and(|expected| expected != actual_digest) {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_digest_mismatch",
            format!("source evidence digest does not match its manifest: {relative}"),
        ));
    }
    if let Some(existing) = files.get(relative) {
        if existing != &file.bytes {
            return Err(closeout_recovery_error(
                root,
                "closeout_recovery_duplicate_path_conflict",
                format!("source evidence lists conflicting bytes for {relative}"),
            ));
        }
        return Ok(());
    }
    files.insert(relative.into(), file.bytes);
    Ok(())
}

fn closeout_recovery_decision_artifact(work_item_id: &str, name: &str) -> bool {
    let prefix = format!("{work_item_id}.");
    if !name.starts_with(&prefix) || !name.ends_with(".json") {
        return false;
    }
    let suffix = &name[prefix.len()..];
    suffix == "close.json"
        || suffix == "resource-context.json"
        || suffix == "ordinary-cleanup.json"
        || suffix.starts_with("finalize")
        || suffix.starts_with("finalize-recovery")
        || suffix.starts_with("recovery")
        || suffix.starts_with("selected-successor-lineage-recovery")
}

fn closeout_recovery_collect_source_files(
    source: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
) -> Result<Vec<CloseoutRecoveryFile>, ObserverError> {
    let mut files = BTreeMap::new();
    let manifest_files = manifest
        .get("files")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| {
            closeout_recovery_error(
                source,
                "closeout_recovery_manifest_invalid",
                "archive manifest has no files object",
            )
        })?;
    for (key, value) in manifest_files {
        let Some(prefix) = key.strip_suffix("Path") else {
            continue;
        };
        let digest_key = format!("{prefix}Digest");
        let relative = value.as_str().ok_or_else(|| {
            closeout_recovery_error(
                source,
                "closeout_recovery_manifest_invalid",
                format!("archive manifest path field is not text: {key}"),
            )
        })?;
        let expected_digest = manifest_files
            .get(&digest_key)
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                closeout_recovery_error(
                    source,
                    "closeout_recovery_manifest_invalid",
                    format!("archive manifest has no matching digest for {key}"),
                )
            })?;
        if !relative.starts_with(&format!(".ai/work-items/archive/{work_item_id}.")) {
            return Err(closeout_recovery_error(
                source,
                "closeout_recovery_manifest_invalid",
                format!("archive manifest path is not scoped to {work_item_id}: {relative}"),
            ));
        }
        closeout_recovery_add_source_file(
            source,
            work_item_id,
            &mut files,
            relative,
            Some(expected_digest),
        )?;
    }
    if let Some(historical) = manifest
        .get("historicalArtifacts")
        .and_then(serde_json::Value::as_array)
    {
        for artifact in historical {
            let relative = artifact
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| {
                    closeout_recovery_error(
                        source,
                        "closeout_recovery_manifest_invalid",
                        "historical archive artifact has no path",
                    )
                })?;
            let digest = artifact
                .get("digest")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| {
                    closeout_recovery_error(
                        source,
                        "closeout_recovery_manifest_invalid",
                        "historical archive artifact has no digest",
                    )
                })?;
            closeout_recovery_add_source_file(
                source,
                work_item_id,
                &mut files,
                relative,
                Some(digest),
            )?;
        }
    }
    let manifest_path = format!(".ai/work-items/archive/{work_item_id}.archive.json");
    closeout_recovery_add_source_file(source, work_item_id, &mut files, &manifest_path, None)?;
    let verification_path = format!(".ai/evidence/{work_item_id}.verification.json");
    closeout_recovery_add_source_file(source, work_item_id, &mut files, &verification_path, None)?;
    let decisions = source.join(".ai/decisions");
    let entries = super::legacy_closeout_source::read_query_directory(&decisions).map_err(
        |source_error| ObserverError::Read {
            path: decisions.clone(),
            source: source_error,
        },
    )?;
    for entry in entries {
        let entry = entry.map_err(|source_error| ObserverError::Read {
            path: decisions.clone(),
            source: source_error,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !closeout_recovery_decision_artifact(work_item_id, &name) {
            continue;
        }
        let relative = format!(".ai/decisions/{name}");
        closeout_recovery_add_source_file(source, work_item_id, &mut files, &relative, None)?;
    }
    if !files.contains_key(&format!(".ai/decisions/{work_item_id}.close.json")) {
        return Err(closeout_recovery_error(
            source,
            "closeout_recovery_close_missing",
            "source close decision is missing",
        ));
    }
    let total_bytes = files.values().map(Vec::len).sum::<usize>();
    if total_bytes > MAX_EXTERNAL_EVIDENCE_BYTES {
        return Err(closeout_recovery_error(
            source,
            "closeout_recovery_bundle_too_large",
            "selected Work Item closeout evidence exceeds the supported total size",
        ));
    }
    Ok(files
        .into_iter()
        .map(|(path, bytes)| CloseoutRecoveryFile { path, bytes })
        .collect())
}

type LegacySourceHistoryInventory = (serde_json::Value, Vec<(String, Vec<u8>)>, BTreeSet<String>);

pub(super) fn legacy_source_history_inventory(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Result<LegacySourceHistoryInventory, ObserverError> {
    let mut visited = BTreeSet::new();
    let mut completed = BTreeSet::new();
    let facts = validate_closeout_history_chain_inner(
        root,
        work_item_id,
        repository_id,
        &mut visited,
        false,
        &mut completed,
    )?;
    let mut files = BTreeMap::new();
    for selected in &completed {
        if selected != work_item_id
            && super::legacy_closeout_source::integrity_problem(root, selected, repository_id)
                .is_some()
        {
            return Err(closeout_recovery_error(
                root,
                "legacy_closeout_source:dependency_integrity_invalid",
                format!("required registered dependency is invalid: {selected}"),
            ));
        }
        let manifest =
            read_json(&root.join(format!(".ai/work-items/archive/{selected}.archive.json")))?;
        for file in closeout_recovery_collect_source_files(root, selected, &manifest)? {
            if let Some(previous) = files.insert(file.path, file.bytes.clone())
                && previous != file.bytes
            {
                return Err(closeout_recovery_error(
                    root,
                    "legacy_closeout_source:dependency_changed",
                    "shared dependency bytes changed",
                ));
            }
        }
        for suffix in [
            ".cross-checkout-closeout-recovery.json",
            ".cross-checkout-closeout-origin.json",
            ".legacy-closeout-source-requirement.json",
            ".legacy-closeout-source-registration.json",
            ".legacy-closeout-source-extension.json",
        ] {
            if selected == work_item_id && suffix.starts_with(".legacy-closeout-source") {
                continue;
            }
            let path = format!(".ai/decisions/{selected}{suffix}");
            if let Some(bytes) = super::legacy_closeout_source::optional_read(root, &path)? {
                files.insert(path, bytes);
            }
        }
        if files.len() > 128
            || files.values().map(Vec::len).sum::<usize>() > MAX_EXTERNAL_EVIDENCE_BYTES
        {
            return Err(closeout_recovery_error(
                root,
                "legacy_closeout_source:inventory_budget_exceeded",
                "dependency closure exceeds file/byte budget",
            ));
        }
    }
    Ok((facts, files.into_iter().collect(), completed))
}

fn build_closeout_recovery_plan(
    destination_root: &Path,
    source_root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<CloseoutRecoveryPlanFacts, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let destination = fs::canonicalize(destination_root).map_err(|source| ObserverError::Read {
        path: destination_root.into(),
        source,
    })?;
    let source = fs::canonicalize(source_root).map_err(|source_error| ObserverError::Read {
        path: source_root.into(),
        source: source_error,
    })?;
    if destination == source {
        return Err(closeout_recovery_error(
            &destination,
            "closeout_recovery_source_destination_same",
            "source and destination must be different checkouts",
        ));
    }
    let source_repository_id = repository_id(&source).to_string();
    let destination_repository_id = repository_id(&destination).to_string();
    if source_repository_id != destination_repository_id {
        return Err(closeout_recovery_error(
            &destination,
            "closeout_recovery_repository_mismatch",
            "source and destination Runtime repository identities differ",
        ));
    }
    for (root, label) in [(&source, "source"), (&destination, "destination")] {
        let active_contract = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        match fs::symlink_metadata(&active_contract) {
            Ok(_) => {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_active_item_conflict",
                    format!("{label} checkout still has the selected Work Item active"),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source_error) => {
                return Err(ObserverError::Read {
                    path: active_contract,
                    source: source_error,
                });
            }
        }
    }
    if close_decision_is_valid_for_status(&source, work_item_id, &source_repository_id) {
        let close_path = source.join(format!(".ai/decisions/{work_item_id}.close.json"));
        let close: serde_json::Value = read_json(&close_path)?;
        validate_closeout_final_report(&source, work_item_id, &source_repository_id, &close)?;
    }
    let source_status = work_item_status_snapshot_with_runtime(&source, work_item_id, runtime)?;
    if source_status.repository_id != source_repository_id
        || source_status.lifecycle_phase != "closed"
        || source_status.blocking
        || source_status.human_decision_required
        || !matches!(
            source_status.verification.as_str(),
            "verified" | "not_ready"
        )
    {
        return Err(closeout_recovery_error(
            &source,
            "closeout_recovery_source_not_closed",
            format!(
                "source Runtime status is not a closed, unblocked historical closeout (phase={}, verification={}, blocking={}, humanDecisionRequired={})",
                source_status.lifecycle_phase,
                source_status.verification,
                source_status.blocking,
                source_status.human_decision_required
            ),
        ));
    }
    let archive_manifest_path = source
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let archive_manifest: serde_json::Value = read_json(&archive_manifest_path)?;
    if archive_manifest
        .get("workItemId")
        .and_then(serde_json::Value::as_str)
        != Some(work_item_id)
        || archive_manifest
            .get("state")
            .and_then(serde_json::Value::as_str)
            != Some("archived")
        || archive_manifest
            .get("closeRequired")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
    {
        return Err(closeout_recovery_error(
            &source,
            "closeout_recovery_archive_invalid",
            "source archive manifest does not bind the selected closed Work Item",
        ));
    }
    verify_archive_manifest(&source, work_item_id, &archive_manifest)?;
    let contract_path = source
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    if contract.repository_id != source_repository_id || contract.work_item_id != work_item_id {
        return Err(closeout_recovery_error(
            &source,
            "closeout_recovery_contract_mismatch",
            "archived Contract does not bind the selected source repository and Work Item",
        ));
    }
    let contract_digest = contract_digest(&contract_path)?;
    let provider_facts = validate_closeout_history_chain(
        &source,
        work_item_id,
        &source_repository_id,
        &mut BTreeSet::new(),
    )?;
    let source_git =
        cockpit_git::GitRepository::discover(&source).map_err(|error| ObserverError::State {
            path: source.clone(),
            message: error.to_string(),
        })?;
    let destination_git = cockpit_git::GitRepository::discover(&destination).map_err(|error| {
        ObserverError::State {
            path: destination.clone(),
            message: error.to_string(),
        }
    })?;
    let source_snapshot = source_git
        .snapshot()
        .map_err(|error| ObserverError::State {
            path: source.clone(),
            message: error.to_string(),
        })?;
    let destination_snapshot =
        destination_git
            .snapshot()
            .map_err(|error| ObserverError::State {
                path: destination.clone(),
                message: error.to_string(),
            })?;
    let files = closeout_recovery_collect_source_files(&source, work_item_id, &archive_manifest)?;
    let mut existing_files = BTreeSet::new();
    for file in &files {
        let path = destination.join(&file.path);
        let mut parent = destination.clone();
        let components = Path::new(&file.path).components().collect::<Vec<_>>();
        for component in components.iter().take(components.len().saturating_sub(1)) {
            parent.push(component.as_os_str());
            match fs::symlink_metadata(&parent) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                    return Err(closeout_recovery_error(
                        &destination,
                        "closeout_recovery_destination_path_invalid",
                        format!("destination evidence parent is unsafe: {}", file.path),
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
                Err(source_error) => {
                    return Err(ObserverError::Read {
                        path: parent,
                        source: source_error,
                    });
                }
            }
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                return Err(closeout_recovery_error(
                    &destination,
                    "closeout_recovery_destination_conflict",
                    format!("destination path is not a regular file: {}", file.path),
                ));
            }
            Ok(_) => {
                let existing = super::read_governance_bytes(&path).map_err(|source_error| {
                    ObserverError::Read {
                        path: path.clone(),
                        source: source_error,
                    }
                })?;
                if existing != file.bytes {
                    return Err(closeout_recovery_error(
                        &destination,
                        "closeout_recovery_destination_conflict",
                        format!("destination already has different bytes: {}", file.path),
                    ));
                }
                existing_files.insert(file.path.clone());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source_error) => {
                return Err(ObserverError::Read {
                    path,
                    source: source_error,
                });
            }
        }
    }
    let plan = CloseoutRecoveryPlanFacts {
        work_item_id: work_item_id.into(),
        source_repository_id,
        destination_repository_id,
        source_status,
        source_snapshot_digest: snapshot_digest(&source_snapshot)?,
        destination_snapshot_digest: snapshot_digest(&destination_snapshot)?,
        contract_digest,
        files,
        existing_files,
        provider_facts,
    };
    closeout_recovery_preflight_sidecars(&destination, &plan, runtime)?;
    Ok(plan)
}

pub fn plan_cross_checkout_closeout_recovery(
    destination_root: &Path,
    source_root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    let plan = build_closeout_recovery_plan(destination_root, source_root, work_item_id, runtime)?;
    let files = plan
        .files
        .iter()
        .map(|file| {
            serde_json::json!({
                "path": file.path,
                "digest": Digest::sha256_bytes(&file.bytes),
                "sizeBytes": file.bytes.len(),
                "destinationState": if plan.existing_files.contains(&file.path) { "identical" } else { "missing" },
            })
        })
        .collect::<Vec<_>>();
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "state": "ready",
        "allowed": true,
        "workItemId": plan.work_item_id,
        "sourceRepositoryId": plan.source_repository_id,
        "destinationRepositoryId": plan.destination_repository_id,
        "sourceStatus": closeout_status_projection(&plan.source_status),
        "sourceSnapshotDigest": plan.source_snapshot_digest,
        "destinationSnapshotDigest": plan.destination_snapshot_digest,
        "contractDigest": plan.contract_digest,
        "providerFacts": plan.provider_facts,
        "files": files,
        "nextAction": "explicit_closeout_recovery_write",
    }))
}

fn closeout_recovery_git_snapshot(root: &Path) -> Result<RepositorySnapshot, ObserverError> {
    let git = cockpit_git::GitRepository::discover(root).map_err(|error| ObserverError::State {
        path: root.to_path_buf(),
        message: error.to_string(),
    })?;
    git.snapshot().map_err(|error| ObserverError::State {
        path: root.to_path_buf(),
        message: error.to_string(),
    })
}

fn closeout_recovery_validate_snapshot_extension(
    root: &Path,
    before: &RepositorySnapshot,
    after: &RepositorySnapshot,
    allowed_paths: &BTreeSet<String>,
) -> Result<(), ObserverError> {
    let before_paths = before
        .changed_paths
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    let after_paths = after.changed_paths.iter().cloned().collect::<BTreeSet<_>>();
    let removed = before_paths
        .difference(&after_paths)
        .filter(|path| !allowed_paths.contains(*path))
        .cloned()
        .collect::<Vec<_>>();
    let unexpected = after_paths
        .difference(&before_paths)
        .filter(|path| !allowed_paths.contains(*path))
        .cloned()
        .collect::<Vec<_>>();
    if before.head != after.head
        || before.tree_digest != after.tree_digest
        || before.diff_digest != after.diff_digest
        || before.dependency_fingerprint != after.dependency_fingerprint
        || before.source_tree_digest != after.source_tree_digest
        || !removed.is_empty()
        || !unexpected.is_empty()
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_destination_snapshot_changed",
            format!(
                "destination changed outside the exact recovery file set (removed paths: {removed:?}; unexpected paths: {unexpected:?})"
            ),
        ));
    }
    Ok(())
}

fn closeout_recovery_ensure_parent(
    root: &Path,
    relative: &str,
    work_item_id: &str,
) -> Result<(PathBuf, PathBuf), ObserverError> {
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_path_invalid",
            format!("recovery path must be relative to the selected repository: {relative}"),
        ));
    }
    let prefixes = [
        format!(".ai/work-items/archive/{work_item_id}."),
        format!(".ai/evidence/{work_item_id}."),
        format!(".ai/decisions/{work_item_id}."),
    ];
    if !prefixes
        .iter()
        .any(|prefix| relative.starts_with(prefix.as_str()))
    {
        return Err(closeout_recovery_error(
            root,
            "closeout_recovery_path_invalid",
            format!("recovery path escapes the selected Work Item: {relative}"),
        ));
    }
    let destination = root.join(relative_path);
    let parent = destination
        .parent()
        .ok_or_else(|| {
            closeout_recovery_error(
                root,
                "closeout_recovery_path_invalid",
                format!("recovery path has no parent: {relative}"),
            )
        })?
        .to_path_buf();
    let parent_relative = parent.strip_prefix(root).map_err(|_| {
        closeout_recovery_error(
            root,
            "closeout_recovery_path_invalid",
            format!("recovery path escapes its repository: {relative}"),
        )
    })?;
    let mut cursor = root.to_path_buf();
    for component in parent_relative.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(closeout_recovery_error(
                root,
                "closeout_recovery_path_invalid",
                format!("recovery parent contains a non-normal component: {relative}"),
            ));
        };
        cursor.push(name);
        match fs::symlink_metadata(&cursor) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_destination_path_invalid",
                    format!("destination parent is not a real directory: {relative}"),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match fs::create_dir(&cursor) {
                    Ok(()) => {}
                    Err(create_error)
                        if create_error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(source) => {
                        return Err(ObserverError::Read {
                            path: cursor,
                            source,
                        });
                    }
                }
                let metadata =
                    fs::symlink_metadata(&cursor).map_err(|source| ObserverError::Read {
                        path: cursor.clone(),
                        source,
                    })?;
                if metadata.file_type().is_symlink() || !metadata.is_dir() {
                    return Err(closeout_recovery_error(
                        root,
                        "closeout_recovery_destination_path_invalid",
                        format!("destination parent is not a real directory: {relative}"),
                    ));
                }
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: cursor,
                    source,
                });
            }
        }
    }
    Ok((destination, parent))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CloseoutRecoveryFileIdentity {
    volume: u64,
    file: u64,
}

#[derive(Clone, Debug)]
struct CloseoutRecoveryInstalledFile {
    relative_path: String,
}

fn closeout_recovery_file_identity(
    path: &Path,
) -> Result<Option<CloseoutRecoveryFileIdentity>, ObserverError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Ok(None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(Some(CloseoutRecoveryFileIdentity {
            volume: metadata.dev(),
            file: metadata.ino(),
        }))
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT, GetFileInformationByHandle,
        };

        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|source| ObserverError::Read {
                path: path.to_path_buf(),
                source,
            })?;
        let opened_metadata = file.metadata().map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        if opened_metadata.file_type().is_symlink() || !opened_metadata.is_file() {
            return Ok(None);
        }

        let mut information = BY_HANDLE_FILE_INFORMATION::default();
        let succeeded =
            unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) };
        if succeeded == 0 {
            return Err(ObserverError::Read {
                path: path.to_path_buf(),
                source: std::io::Error::last_os_error(),
            });
        }
        let file =
            (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow);
        Ok(Some(CloseoutRecoveryFileIdentity {
            volume: u64::from(information.dwVolumeSerialNumber),
            file,
        }))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = metadata;
        Ok(None)
    }
}

fn closeout_recovery_install_immutable(
    root: &Path,
    relative: &str,
    work_item_id: &str,
    bytes: &[u8],
) -> Result<Option<CloseoutRecoveryInstalledFile>, ObserverError> {
    let (destination, parent) = closeout_recovery_ensure_parent(root, relative, work_item_id)?;
    match fs::symlink_metadata(&destination) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(closeout_recovery_error(
                root,
                "closeout_recovery_destination_conflict",
                format!("destination is not a regular file: {relative}"),
            ));
        }
        Ok(_) => {
            let existing = super::read_governance_bytes(&destination).map_err(|source| {
                ObserverError::Read {
                    path: destination.clone(),
                    source,
                }
            })?;
            if existing != bytes {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_destination_conflict",
                    format!("destination already contains different bytes: {relative}"),
                ));
            }
            return Ok(None);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: destination,
                source,
            });
        }
    }

    let name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            closeout_recovery_error(
                root,
                "closeout_recovery_path_invalid",
                format!("recovery file name is not valid UTF-8: {relative}"),
            )
        })?;
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(
        ".{name}.closeout-recovery-tmp-{}-{sequence}",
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
    let temporary_identity = closeout_recovery_file_identity(&temporary)?;
    let installed = match fs::hard_link(&temporary, &destination) {
        Ok(()) => {
            let Some(identity) = temporary_identity else {
                let error = closeout_recovery_error(
                    root,
                    "closeout_recovery_install_identity_unavailable",
                    format!(
                        "filesystem identity is unavailable for install verification: {relative}"
                    ),
                );
                let _ = fs::remove_file(&temporary);
                return Err(error);
            };
            let token = CloseoutRecoveryInstalledFile {
                relative_path: relative.to_owned(),
            };
            match closeout_recovery_file_identity(&destination) {
                Ok(Some(destination_identity)) if destination_identity == identity => {}
                Ok(_) => {
                    let _ = fs::remove_file(&temporary);
                    return Err(closeout_recovery_error(
                        root,
                        "closeout_recovery_install_race",
                        format!(
                            "destination changed during atomic install at {relative}; canonical path preserved for inspection and retry"
                        ),
                    ));
                }
                Err(error) => {
                    let _ = fs::remove_file(&temporary);
                    return Err(closeout_recovery_error(
                        root,
                        "closeout_recovery_install_incomplete",
                        format!(
                            "could not verify the installed file at {relative}: {error}; canonical path preserved for inspection and retry"
                        ),
                    ));
                }
            }
            match fs::remove_file(&temporary) {
                Ok(()) => Ok(Some(token)),
                Err(source) => Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_install_incomplete",
                    format!(
                        "temporary install cleanup failed at {relative}: {source}; canonical path preserved for inspection and retry"
                    ),
                )),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata =
                fs::symlink_metadata(&destination).map_err(|source| ObserverError::Read {
                    path: destination.clone(),
                    source,
                })?;
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_destination_conflict",
                    format!("destination is not a regular file: {relative}"),
                ))
            } else if super::read_governance_bytes(&destination).map_err(|source| {
                ObserverError::Read {
                    path: destination.clone(),
                    source,
                }
            })? == bytes
            {
                Ok(None)
            } else {
                Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_destination_conflict",
                    format!("destination already contains different bytes: {relative}"),
                ))
            }
        }
        Err(source) => Err(ObserverError::Read {
            path: destination.clone(),
            source,
        }),
    };
    match installed {
        Ok(installed) => match fs::remove_file(&temporary) {
            Ok(()) => Ok(installed),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(installed),
            Err(source) => Err(ObserverError::Read {
                path: temporary,
                source,
            }),
        },
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

fn closeout_recovery_binding_matches(
    existing: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    [
        "schemaVersion",
        "kind",
        "workItemId",
        "sourceRepositoryId",
        "destinationRepositoryId",
        "sourceSnapshotDigest",
        "contractDigest",
        "providerFacts",
        "runtimeVersion",
        "runtimeDigest",
        "fileDigests",
        "originBinding",
    ]
    .iter()
    .all(|key| existing.get(*key) == expected.get(*key))
        && existing
            .get("createdAt")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|created_at| !created_at.is_empty())
        && existing
            .get("destinationSnapshotDigest")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|digest| {
                digest.starts_with("sha256:") && digest.len() == "sha256:".len() + 64
            })
}

struct CloseoutRecoveryOrigin {
    path: String,
    bytes: Vec<u8>,
    installed: Option<CloseoutRecoveryInstalledFile>,
}

fn closeout_recovery_prepare_origin(
    root: &Path,
    plan: &CloseoutRecoveryPlanFacts,
    runtime: &RuntimeContext,
) -> Result<Option<CloseoutRecoveryOrigin>, ObserverError> {
    let relative = format!(
        ".ai/decisions/{}.cross-checkout-closeout-origin.json",
        plan.work_item_id
    );
    let receipt_relative = format!(
        ".ai/decisions/{}.cross-checkout-closeout-recovery.json",
        plan.work_item_id
    );
    let origin_absent = matches!(fs::symlink_metadata(root.join(&relative)), Err(error) if error.kind() == std::io::ErrorKind::NotFound);
    if origin_absent
        && fs::symlink_metadata(root.join(&receipt_relative)).is_ok()
        && is_regular_non_symlink(&root.join(&receipt_relative))?
        && read_json(&root.join(&receipt_relative))?["schemaVersion"] == 1
    {
        return Ok(None);
    }
    let files = closeout_recovery_file_digests(&plan.files);
    let close_path = format!(".ai/decisions/{}.close.json", plan.work_item_id);
    let close = files
        .iter()
        .find(|file| file["path"] == close_path)
        .ok_or_else(|| {
            closeout_recovery_error(
                root,
                "closeout_recovery_close_missing",
                "validated plan has no close decision",
            )
        })?;
    let origin = serde_json::json!({
        "schemaVersion": 1,
        "kind": "cross_checkout_closeout_origin",
        "workItemId": plan.work_item_id,
        "sourceRepositoryId": plan.source_repository_id,
        "destinationRepositoryId": plan.destination_repository_id,
        "sourceSnapshotDigest": plan.source_snapshot_digest,
        "contractDigest": plan.contract_digest,
        "providerFacts": plan.provider_facts,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "requiredRecoveryReceipt": {"path": receipt_relative, "schemaVersion": 2},
        "closeDecision": close,
        "fileDigests": files,
    });
    let mut bytes = serde_json::to_vec_pretty(&origin).map_err(|error| {
        closeout_recovery_error(
            root,
            "closeout_recovery_origin_serialize_failed",
            error.to_string(),
        )
    })?;
    bytes.push(b'\n');
    Ok(Some(CloseoutRecoveryOrigin {
        path: relative,
        bytes,
        installed: None,
    }))
}

fn closeout_recovery_origin(
    root: &Path,
    plan: &CloseoutRecoveryPlanFacts,
    runtime: &RuntimeContext,
) -> Result<Option<CloseoutRecoveryOrigin>, ObserverError> {
    let mut origin = closeout_recovery_prepare_origin(root, plan, runtime)?;
    if let Some(origin) = &mut origin {
        origin.installed = closeout_recovery_install_immutable(
            root,
            &origin.path,
            &plan.work_item_id,
            &origin.bytes,
        )?;
    }
    Ok(origin)
}

fn closeout_recovery_expected_receipt(
    plan: &CloseoutRecoveryPlanFacts,
    runtime: &RuntimeContext,
    origin_binding: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut expected = serde_json::json!({
        "schemaVersion": if origin_binding.is_some() { 2 } else { 1 },
        "kind": "cross_checkout_closeout_recovery",
        "workItemId": plan.work_item_id,
        "sourceRepositoryId": plan.source_repository_id,
        "destinationRepositoryId": plan.destination_repository_id,
        "sourceSnapshotDigest": plan.source_snapshot_digest,
        "destinationSnapshotDigest": plan.destination_snapshot_digest,
        "contractDigest": plan.contract_digest,
        "providerFacts": plan.provider_facts,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "fileDigests": closeout_recovery_file_digests(&plan.files),
    });
    if let Some(binding) = origin_binding {
        expected["originBinding"] = binding;
    }
    expected
}

fn closeout_recovery_existing_receipt_matches(
    root: &Path,
    relative: &str,
    expected: &serde_json::Value,
) -> Result<bool, ObserverError> {
    let path = root.join(relative);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(closeout_recovery_error(
                root,
                "closeout_recovery_receipt_conflict",
                format!(
                    "existing recovery receipt is not a regular file: {relative}; preserve existing evidence and use a matching source history or a clean isolated destination"
                ),
            ));
        }
        Ok(_) => {
            let existing: serde_json::Value = read_json(&path)?;
            if !closeout_recovery_binding_matches(&existing, expected) {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_receipt_conflict",
                    format!(
                        "existing recovery receipt has a different or invalid source binding: {relative}; preserve existing evidence and use a matching source history or a clean isolated destination"
                    ),
                ));
            }
            return Ok(true);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read { path, source });
        }
    }
    Ok(false)
}

fn closeout_recovery_preflight_sidecars(
    root: &Path,
    plan: &CloseoutRecoveryPlanFacts,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    let origin = closeout_recovery_prepare_origin(root, plan, runtime)?;
    if let Some(origin) = &origin {
        let path = root.join(&origin.path);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                return Err(closeout_recovery_error(
                    root,
                    "closeout_recovery_destination_conflict",
                    format!(
                        "destination is not a regular file: {}; preserve existing evidence and use a matching source history or a clean isolated destination",
                        origin.path
                    ),
                ));
            }
            Ok(_) => {
                let bytes = super::read_governance_bytes(&path)
                    .map_err(|source| ObserverError::Read { path, source })?;
                if bytes != origin.bytes {
                    return Err(closeout_recovery_error(
                        root,
                        "closeout_recovery_destination_conflict",
                        format!(
                            "destination already contains different bytes: {}; preserve existing evidence and use a matching source history or a clean isolated destination",
                            origin.path
                        ),
                    ));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ObserverError::Read { path, source }),
        }
    }
    let origin_binding = origin.as_ref().map(|origin| {
        serde_json::json!({
            "path": origin.path, "digest": Digest::sha256_bytes(&origin.bytes),
        })
    });
    let expected = closeout_recovery_expected_receipt(plan, runtime, origin_binding);
    let relative = format!(
        ".ai/decisions/{}.cross-checkout-closeout-recovery.json",
        plan.work_item_id
    );
    closeout_recovery_existing_receipt_matches(root, &relative, &expected)?;
    Ok(())
}

fn closeout_recovery_receipt(
    root: &Path,
    plan: &CloseoutRecoveryPlanFacts,
    runtime: &RuntimeContext,
    origin_binding: Option<serde_json::Value>,
) -> Result<(String, Option<CloseoutRecoveryInstalledFile>), ObserverError> {
    let relative = format!(
        ".ai/decisions/{}.cross-checkout-closeout-recovery.json",
        plan.work_item_id
    );
    let expected = closeout_recovery_expected_receipt(plan, runtime, origin_binding);
    if closeout_recovery_existing_receipt_matches(root, &relative, &expected)? {
        return Ok((relative, None));
    }
    let mut receipt = expected;
    receipt["createdAt"] = serde_json::Value::String(now());
    let bytes = serde_json::to_vec_pretty(&receipt).map_err(|error| {
        closeout_recovery_error(
            root,
            "closeout_recovery_receipt_serialize_failed",
            error.to_string(),
        )
    })?;
    let mut bytes = bytes;
    bytes.push(b'\n');
    let created = closeout_recovery_install_immutable(root, &relative, &plan.work_item_id, &bytes)?;
    Ok((relative, created))
}

fn closeout_recovery_source_binding_matches(
    original: &CloseoutRecoveryPlanFacts,
    refreshed: &CloseoutRecoveryPlanFacts,
) -> bool {
    original.work_item_id == refreshed.work_item_id
        && original.source_repository_id == refreshed.source_repository_id
        && original.destination_repository_id == refreshed.destination_repository_id
        && original.source_snapshot_digest == refreshed.source_snapshot_digest
        && original.contract_digest == refreshed.contract_digest
        && original.files == refreshed.files
        && original.provider_facts == refreshed.provider_facts
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CloseoutRecoveryStep {
    FileInstalled(String),
    OriginBindingInstalled,
    RecoveryReceiptInstalled,
    BeforeCloseDecision,
    CloseDecisionInstalled,
}

pub fn recover_cross_checkout_closeout(
    destination_root: &Path,
    source_root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    recover_cross_checkout_closeout_with_hook(
        destination_root,
        source_root,
        work_item_id,
        runtime,
        |_, _| Ok(()),
    )
}

fn recover_cross_checkout_closeout_with_hook<F>(
    destination_root: &Path,
    source_root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    mut after_step: F,
) -> Result<serde_json::Value, ObserverError>
where
    F: FnMut(CloseoutRecoveryStep, &CloseoutRecoveryPlanFacts) -> Result<(), ObserverError>,
{
    validate_work_item_id(work_item_id)?;
    let destination = fs::canonicalize(destination_root).map_err(|source| ObserverError::Read {
        path: destination_root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&destination, work_item_id)?;
    let plan = build_closeout_recovery_plan(destination_root, source_root, work_item_id, runtime)?;
    let initial_destination_snapshot = closeout_recovery_git_snapshot(&destination)?;
    if snapshot_digest(&initial_destination_snapshot)? != plan.destination_snapshot_digest {
        return Err(closeout_recovery_error(
            &destination,
            "closeout_recovery_destination_snapshot_stale",
            "destination changed after the recovery plan was constructed",
        ));
    }
    let initial_source_snapshot = closeout_recovery_git_snapshot(source_root)?;
    if snapshot_digest(&initial_source_snapshot)? != plan.source_snapshot_digest {
        return Err(closeout_recovery_error(
            &destination,
            "closeout_recovery_source_snapshot_stale",
            "source changed after the recovery plan was constructed",
        ));
    }

    let close_path = format!(".ai/decisions/{work_item_id}.close.json");
    let mut installed_files = Vec::new();
    let mut close_marker_attempted = false;
    let mut postcommit_status_attempted = false;
    let operation = (|| {
        let mut changed_paths = Vec::new();
        for file in plan.files.iter().filter(|file| file.path != close_path) {
            if let Some(installed) = closeout_recovery_install_immutable(
                &destination,
                &file.path,
                work_item_id,
                &file.bytes,
            )? {
                changed_paths.push(file.path.clone());
                installed_files.push(installed);
                after_step(
                    CloseoutRecoveryStep::FileInstalled(file.path.clone()),
                    &plan,
                )?;
            }
        }
        let origin = closeout_recovery_origin(&destination, &plan, runtime)?;
        let origin_bytes = if let Some(CloseoutRecoveryOrigin {
            path,
            bytes,
            installed,
        }) = origin
        {
            if let Some(installed) = installed {
                changed_paths.push(path.clone());
                installed_files.push(installed);
                after_step(CloseoutRecoveryStep::OriginBindingInstalled, &plan)?;
            }
            Some((path, bytes))
        } else {
            None
        };
        let origin_binding = origin_bytes.as_ref().map(|(path, bytes)| {
            serde_json::json!({
                "path": path, "digest": Digest::sha256_bytes(bytes),
            })
        });
        let (recovery_receipt_path, recovery_receipt) =
            closeout_recovery_receipt(&destination, &plan, runtime, origin_binding)?;
        let recovery_receipt_bytes = super::read_governance_bytes(
            destination.join(&recovery_receipt_path),
        )
        .map_err(|source| ObserverError::Read {
            path: destination.join(&recovery_receipt_path),
            source,
        })?;
        if let Some(installed) = recovery_receipt {
            changed_paths.push(recovery_receipt_path.clone());
            installed_files.push(installed);
            after_step(CloseoutRecoveryStep::RecoveryReceiptInstalled, &plan)?;
        }

        let close_file = plan
            .files
            .iter()
            .find(|file| file.path == close_path)
            .ok_or_else(|| {
                closeout_recovery_error(
                    &destination,
                    "closeout_recovery_close_missing",
                    "validated recovery plan has no close decision",
                )
            })?;
        after_step(CloseoutRecoveryStep::BeforeCloseDecision, &plan)?;

        let refreshed =
            build_closeout_recovery_plan(destination_root, source_root, work_item_id, runtime)?;
        if !closeout_recovery_source_binding_matches(&plan, &refreshed) {
            return Err(closeout_recovery_error(
                &destination,
                "closeout_recovery_source_snapshot_stale",
                "source identity, Contract, snapshot, provider facts, or evidence bytes changed during recovery",
            ));
        }
        let allowed_paths = plan
            .files
            .iter()
            .map(|file| file.path.clone())
            .chain(std::iter::once(recovery_receipt_path.clone()))
            .chain(origin_bytes.iter().map(|(path, _)| path.clone()))
            .collect::<BTreeSet<_>>();
        let before_close_snapshot = closeout_recovery_git_snapshot(&destination)?;
        closeout_recovery_validate_snapshot_extension(
            &destination,
            &initial_destination_snapshot,
            &before_close_snapshot,
            &allowed_paths,
        )?;
        let immediate_close_snapshot = closeout_recovery_git_snapshot(&destination)?;
        if snapshot_digest(&before_close_snapshot)? != snapshot_digest(&immediate_close_snapshot)? {
            return Err(closeout_recovery_error(
                &destination,
                "closeout_recovery_destination_snapshot_stale",
                "destination changed immediately before installing the close decision",
            ));
        }
        closeout_recovery_validate_snapshot_extension(
            &destination,
            &initial_destination_snapshot,
            &immediate_close_snapshot,
            &allowed_paths,
        )?;
        for (relative, expected) in plan
            .files
            .iter()
            .filter(|file| file.path != close_path)
            .map(|file| (file.path.as_str(), file.bytes.as_slice()))
            .chain(std::iter::once((
                recovery_receipt_path.as_str(),
                recovery_receipt_bytes.as_slice(),
            )))
            .chain(
                origin_bytes
                    .iter()
                    .map(|(path, bytes)| (path.as_str(), bytes.as_slice())),
            )
        {
            let path = destination.join(relative);
            let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            if metadata.file_type().is_symlink()
                || !metadata.is_file()
                || super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                    path: path.clone(),
                    source,
                })? != expected
            {
                return Err(closeout_recovery_error(
                    &destination,
                    "closeout_recovery_required_file_changed",
                    format!(
                        "required recovery file is missing, replaced, or changed before commit: {relative}"
                    ),
                ));
            }
        }

        close_marker_attempted = true;
        if let Some(installed) = closeout_recovery_install_immutable(
            &destination,
            &close_file.path,
            work_item_id,
            &close_file.bytes,
        )? {
            changed_paths.push(close_file.path.clone());
            installed_files.push(installed);
            after_step(CloseoutRecoveryStep::CloseDecisionInstalled, &plan)?;
        }
        postcommit_status_attempted = true;
        let status = work_item_status_snapshot_with_runtime(&destination, work_item_id, runtime)?;
        let source_projection = closeout_status_projection(&plan.source_status);
        let destination_projection = closeout_status_projection(&status);
        if destination_projection != source_projection {
            return Err(closeout_recovery_error(
                &destination,
                "closeout_recovery_projection_invalid",
                format!(
                    "recovered destination did not preserve the source historical status projection (phase={}, verification={}, blocking={}, humanDecisionRequired={})",
                    status.lifecycle_phase,
                    status.verification,
                    status.blocking,
                    status.human_decision_required
                ),
            ));
        }
        changed_paths.sort_unstable();
        changed_paths.dedup();
        let all_paths = plan
            .files
            .iter()
            .map(|file| file.path.clone())
            .chain(std::iter::once(recovery_receipt_path.clone()))
            .chain(origin_bytes.iter().map(|(path, _)| path.clone()))
            .collect::<BTreeSet<_>>();
        let changed = changed_paths.iter().cloned().collect::<BTreeSet<_>>();
        let already_present_paths = all_paths.difference(&changed).cloned().collect::<Vec<_>>();
        Ok(serde_json::json!({
            "schemaVersion": 1,
            "state": "recovered",
            "workItemId": work_item_id,
            "sourceRepositoryId": plan.source_repository_id,
            "destinationRepositoryId": plan.destination_repository_id,
            "sourceStatus": source_projection,
            "destinationStatus": destination_projection,
            "sourceSnapshotDigest": plan.source_snapshot_digest,
            "destinationSnapshotDigest": plan.destination_snapshot_digest,
            "contractDigest": plan.contract_digest,
            "providerFacts": plan.provider_facts,
            "verification": status.verification,
            "changedPaths": changed_paths,
            "alreadyPresentPaths": already_present_paths,
            "recoveryReceiptPath": recovery_receipt_path,
            "closeDecisionPath": close_path,
        }))
    })();

    match operation {
        Ok(receipt) => Ok(receipt),
        Err(error) => {
            if close_marker_attempted {
                let marker_path = destination.join(&close_path);
                let (marker_state, exact_marker_present) = match fs::symlink_metadata(&marker_path)
                {
                    Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
                        match super::read_governance_bytes(&marker_path) {
                            Ok(bytes)
                                if plan
                                    .files
                                    .iter()
                                    .any(|file| file.path == close_path && file.bytes == bytes) =>
                            {
                                ("exact source close marker present", true)
                            }
                            Ok(_) => ("close marker path has unexpected bytes", false),
                            Err(_) => ("close marker path exists but could not be read", false),
                        }
                    }
                    Ok(_) => ("close marker path is not a regular file", false),
                    Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                        ("close marker path absent", false)
                    }
                    Err(_) => ("close marker path could not be inspected", false),
                };
                let code = if !exact_marker_present {
                    "closeout_recovery_commit_state_unknown"
                } else if postcommit_status_attempted {
                    "closeout_recovery_committed_projection_unavailable"
                } else {
                    "closeout_recovery_committed_reporting_error"
                };
                Err(closeout_recovery_error(
                    &destination,
                    code,
                    format!(
                        "close marker installation was attempted; {marker_state}; reporting or postcommit validation failed ({error}); no rollback was attempted; re-read status before acting"
                    ),
                ))
            } else if installed_files.is_empty() {
                Err(error)
            } else {
                let preserved = installed_files
                    .iter()
                    .map(|installed| installed.relative_path.clone())
                    .collect::<Vec<_>>();
                Err(closeout_recovery_error(
                    &destination,
                    "closeout_recovery_incomplete",
                    format!(
                        "recovery failed ({error}); no completion is claimed; published paths preserved for inspection and same-byte retry: {preserved:?}"
                    ),
                ))
            }
        }
    }
}

fn selected_lineage_error(
    root: &Path,
    code: &'static str,
    message: impl Into<String>,
) -> ObserverError {
    recovery_decision_error(root.join(".ai/decisions"), code, message.into())
}

fn selected_lineage_relative_path(
    root: &Path,
    path: &str,
    field: &'static str,
) -> Result<PathBuf, ObserverError> {
    let relative = Path::new(path);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        || !relative.starts_with(".ai")
    {
        return Err(selected_lineage_error(
            root,
            "lineage_recovery_path_invalid",
            format!("{field} must be a repository-relative .ai path"),
        ));
    }
    let target = root.join(relative);
    if !target.starts_with(root) {
        return Err(selected_lineage_error(
            root,
            "lineage_recovery_path_invalid",
            format!("{field} resolves outside the repository"),
        ));
    }
    Ok(target)
}

fn selected_lineage_file_digest(
    root: &Path,
    path: &str,
    expected: &Digest,
    field: &'static str,
) -> Result<Vec<u8>, ObserverError> {
    let target = selected_lineage_relative_path(root, path, field)?;
    if !is_regular_non_symlink(&target)? {
        return Err(selected_lineage_error(
            root,
            "lineage_recovery_file_invalid",
            format!("{field} must be a regular non-symlink file: {path}"),
        ));
    }
    let bytes = super::read_governance_bytes(&target).map_err(|source| ObserverError::Read {
        path: target.clone(),
        source,
    })?;
    let actual = Digest::sha256_bytes(&bytes);
    if &actual != expected {
        return Err(selected_lineage_error(
            root,
            "lineage_recovery_digest_mismatch",
            format!("{field} digest does not match its immutable bytes: {path}"),
        ));
    }
    Ok(bytes)
}

fn selected_lineage_json(
    root: &Path,
    path: &str,
    expected: &Digest,
    field: &'static str,
) -> Result<serde_json::Value, ObserverError> {
    let bytes = selected_lineage_file_digest(root, path, expected, field)?;
    serde_json::from_slice(&bytes).map_err(|error| {
        selected_lineage_error(
            root,
            "lineage_recovery_json_invalid",
            format!("{field} is not valid JSON: {error}"),
        )
    })
}

fn selected_lineage_expected_path(work_item_id: &str, kind: &str) -> String {
    match kind {
        "events" => format!(".ai/work-items/archive/{work_item_id}.events.jsonl"),
        "verification" => format!(".ai/evidence/{work_item_id}.verification.json"),
        "close" => format!(".ai/decisions/{work_item_id}.close.json"),
        "finalization" => format!(".ai/decisions/{work_item_id}.finalize.json"),
        _ => format!(".ai/work-items/archive/{work_item_id}.{kind}.json"),
    }
}

fn selected_lineage_finalization_path_is_allowed(work_item_id: &str, path: &str) -> bool {
    let prefix = format!(".ai/decisions/{work_item_id}.finalize");
    path == format!("{prefix}.json")
        || (path.starts_with(&format!("{prefix}.")) && path.ends_with(".json"))
}

fn selected_lineage_recovery_path_is_allowed(work_item_id: &str, path: &str) -> bool {
    let prefix = format!(".ai/decisions/{work_item_id}.recovery");
    path == format!("{prefix}.json")
        || (path.starts_with(&format!("{prefix}.")) && path.ends_with(".json"))
}

fn validate_selected_successor_lineage_binding(
    root: &Path,
    receipt: &SelectedSuccessorLineageRecoveryReceipt,
    current_runtime: Option<&RuntimeContext>,
) -> Result<(), ObserverError> {
    let expected_repository_id = repository_id(root).to_string();
    if receipt.repository_id != expected_repository_id {
        return Err(selected_lineage_error(
            root,
            "lineage_recovery_repository_mismatch",
            "selected lineage recovery repository identity does not match this repository",
        ));
    }
    if let Some(runtime) = current_runtime
        && (receipt.runtime_version != runtime.runtime_version
            || receipt.runtime_digest != runtime.runtime_digest)
    {
        return Err(selected_lineage_error(
            root,
            "lineage_recovery_runtime_mismatch",
            "selected lineage recovery Runtime identity does not match the executing Runtime",
        ));
    }
    for node in &receipt.nodes {
        validate_work_item_id(&node.work_item_id)?;
        let expected = [
            (
                &node.contract_path,
                selected_lineage_expected_path(&node.work_item_id, "contract"),
                "contract",
            ),
            (
                &node.summary_path,
                selected_lineage_expected_path(&node.work_item_id, "summary"),
                "summary",
            ),
            (
                &node.outcome_path,
                selected_lineage_expected_path(&node.work_item_id, "outcome"),
                "outcome",
            ),
            (
                &node.events_path,
                selected_lineage_expected_path(&node.work_item_id, "events"),
                "events",
            ),
            (
                &node.verification_path,
                selected_lineage_expected_path(&node.work_item_id, "verification"),
                "verification",
            ),
            (
                &node.archive_manifest_path,
                selected_lineage_expected_path(&node.work_item_id, "archive"),
                "archiveManifest",
            ),
            (
                &node.close_path,
                selected_lineage_expected_path(&node.work_item_id, "close"),
                "close",
            ),
        ];
        for (actual, expected_path, field) in expected {
            if actual != &expected_path {
                return Err(selected_lineage_error(
                    root,
                    "lineage_recovery_path_mismatch",
                    format!("{field} path is not the canonical archived path"),
                ));
            }
        }
        if !selected_lineage_finalization_path_is_allowed(
            &node.work_item_id,
            &node.finalization_path,
        ) {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_path_mismatch",
                "finalization path is not a canonical or digest-suffixed decision path",
            ));
        }
        selected_lineage_file_digest(root, &node.contract_path, &node.contract_digest, "contract")?;
        selected_lineage_file_digest(root, &node.summary_path, &node.summary_digest, "summary")?;
        selected_lineage_file_digest(root, &node.outcome_path, &node.outcome_digest, "outcome")?;
        selected_lineage_file_digest(root, &node.events_path, &node.events_digest, "events")?;
        let verification = selected_lineage_json(
            root,
            &node.verification_path,
            &node.verification_digest,
            "verification",
        )?;
        let outcome =
            selected_lineage_json(root, &node.outcome_path, &node.outcome_digest, "outcome")?;
        let manifest = selected_lineage_json(
            root,
            &node.archive_manifest_path,
            &node.archive_manifest_digest,
            "archiveManifest",
        )?;
        let close = selected_lineage_json(root, &node.close_path, &node.close_digest, "close")?;
        let _finalization_bytes = selected_lineage_file_digest(
            root,
            &node.finalization_path,
            &node.finalization_digest,
            "finalization",
        )?;
        let (finalization, finalization_head_path, finalization_head_digest, finalization_sequence) =
            resolve_resource_finalization_head(root, &node.work_item_id).map_err(|error| {
                selected_lineage_error(
                    root,
                    "lineage_recovery_finalization_invalid",
                    format!("finalization head is invalid: {error}"),
                )
            })?;
        let contract = read_contract(&root.join(&node.contract_path))?;
        let expected_contract_file_digest = Digest::sha256_bytes(
            &super::read_governance_bytes(root.join(&node.contract_path)).map_err(|source| {
                ObserverError::Read {
                    path: root.join(&node.contract_path),
                    source,
                }
            })?,
        );
        if finalization_head_path != root.join(&node.finalization_path)
            || finalization.contract_digest.as_ref() != Some(&expected_contract_file_digest)
        {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_finalization_binding_mismatch",
                format!(
                    "finalization head or Contract digest does not bind node: {}",
                    node.work_item_id
                ),
            ));
        }
        validate_resource_finalization_receipt_for(
            &finalization,
            &expected_repository_id,
            &node.work_item_id,
            Some(&expected_contract_file_digest),
            contract.resource_context.as_ref(),
        )
        .map_err(|error| {
            selected_lineage_error(
                root,
                "lineage_recovery_finalization_invalid",
                format!("finalization receipt is invalid: {error}"),
            )
        })?;
        ensure_resource_finalization_base_binding(
            &finalization,
            &contract,
            &finalization_head_path,
        )?;
        validate_historical_finalization(root, &finalization, &finalization_head_path)?;
        if contract.work_item_id != node.work_item_id
            || contract.repository_id != expected_repository_id
            || finalization.work_item_id != node.work_item_id
            || finalization.repository_id != expected_repository_id
            || finalization.provider != node.finalization_provider
            || finalization.pull_request != node.finalization_pull_request
            || finalization.runtime_version != node.finalization_runtime_version
            || finalization.runtime_digest != node.finalization_runtime_digest
        {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_identity_mismatch",
                format!(
                    "node identity or provider finalization identity mismatch: {}",
                    node.work_item_id
                ),
            ));
        }
        for (value, field) in [(&verification, "verification"), (&close, "close")] {
            if value.get("workItemId").and_then(serde_json::Value::as_str)
                != Some(node.work_item_id.as_str())
                || value
                    .get("repositoryId")
                    .and_then(serde_json::Value::as_str)
                    != Some(expected_repository_id.as_str())
            {
                return Err(selected_lineage_error(
                    root,
                    "lineage_recovery_identity_mismatch",
                    format!(
                        "{field} does not bind the node identity: {}",
                        node.work_item_id
                    ),
                ));
            }
        }
        if manifest
            .get("workItemId")
            .and_then(serde_json::Value::as_str)
            != Some(node.work_item_id.as_str())
        {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_identity_mismatch",
                format!(
                    "archiveManifest does not bind the node identity: {}",
                    node.work_item_id
                ),
            ));
        }
        if close
            .get("resourceFinalizationHeadPath")
            .and_then(serde_json::Value::as_str)
            != Some(node.finalization_path.as_str())
            || close
                .get("resourceFinalizationHeadDigest")
                .and_then(serde_json::Value::as_str)
                != Some(finalization_head_digest.to_string().as_str())
            || close
                .get("resourceFinalizationSequence")
                .and_then(serde_json::Value::as_u64)
                != Some(finalization_sequence)
        {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_close_finalization_mismatch",
                format!(
                    "close does not bind the selected finalization head: {}",
                    node.work_item_id
                ),
            ));
        }
        if outcome
            .pointer("/verification/status")
            .and_then(serde_json::Value::as_str)
            != Some("verified")
            || !matches!(
                manifest.get("state").and_then(serde_json::Value::as_str),
                Some("archived" | "superseded" | "retired" | "replaced")
            )
            || close.get("state").and_then(serde_json::Value::as_str) != Some("closed")
        {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_terminal_evidence_invalid",
                format!(
                    "node terminal evidence is not complete: {}",
                    node.work_item_id
                ),
            ));
        }
        for reference in &node.human_decision.evidence_refs {
            if reference.starts_with(".ai/") {
                let path =
                    selected_lineage_relative_path(root, reference, "humanDecision.evidenceRefs")?;
                if !is_regular_non_symlink(&path)? {
                    return Err(selected_lineage_error(
                        root,
                        "lineage_recovery_evidence_missing",
                        format!("human decision evidence is not a regular file: {reference}"),
                    ));
                }
            }
        }
        if !node.human_decision.actor.starts_with("human:")
            || chrono::DateTime::parse_from_rfc3339(&node.human_decision.decided_at).is_err()
        {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_human_decision_invalid",
                format!(
                    "human decision is not explicit and timestamped: {}",
                    node.work_item_id
                ),
            ));
        }
    }
    for edge in &receipt.edges {
        if !selected_lineage_recovery_path_is_allowed(
            &edge.predecessor_work_item_id,
            &edge.recovery_path,
        ) {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_edge_path_invalid",
                "edge recovery path is not the selected predecessor recovery path",
            ));
        }
        let bytes = selected_lineage_file_digest(
            root,
            &edge.recovery_path,
            &edge.recovery_digest,
            "recoveryEdge",
        )?;
        let recovery: RecoveryDecisionReceipt =
            serde_json::from_slice(&bytes).map_err(|error| {
                selected_lineage_error(
                    root,
                    "lineage_recovery_edge_invalid",
                    format!("edge recovery receipt is invalid: {error}"),
                )
            })?;
        let predecessor = receipt
            .nodes
            .iter()
            .find(|node| node.work_item_id == edge.predecessor_work_item_id)
            .ok_or_else(|| {
                selected_lineage_error(
                    root,
                    "lineage_recovery_edge_mismatch",
                    "edge predecessor is not present in the selected node list",
                )
            })?;
        let predecessor_contract_digest = contract_digest(&root.join(&predecessor.contract_path))?;
        let predecessor_summary = selected_lineage_json(
            root,
            &predecessor.summary_path,
            &predecessor.summary_digest,
            "summary",
        )?;
        let predecessor_outcome = selected_lineage_json(
            root,
            &predecessor.outcome_path,
            &predecessor.outcome_digest,
            "outcome",
        )?;
        let predecessor_events = selected_lineage_file_digest(
            root,
            &predecessor.events_path,
            &predecessor.events_digest,
            "events",
        )?;
        let predecessor_summary_digest = cockpit_protocol::digest_json(&predecessor_summary)
            .map_err(|error| {
                selected_lineage_error(root, "lineage_recovery_edge_invalid", error.to_string())
            })?;
        let predecessor_outcome_digest = cockpit_protocol::digest_json(&predecessor_outcome)
            .map_err(|error| {
                selected_lineage_error(root, "lineage_recovery_edge_invalid", error.to_string())
            })?;
        if recovery.repository_id != expected_repository_id
            || recovery.work_item_id != edge.predecessor_work_item_id
            || recovery.predecessor_work_item_id != edge.predecessor_work_item_id
            || recovery.successor_work_item_id.as_deref()
                != Some(edge.successor_work_item_id.as_str())
            || recovery.predecessor_contract_digest != predecessor_contract_digest
            || recovery.predecessor_summary_digest != predecessor_summary_digest
            || recovery.predecessor_outcome_digest.as_ref() != Some(&predecessor_outcome_digest)
            || recovery.predecessor_events_digest.as_ref()
                != Some(&Digest::sha256_bytes(&predecessor_events))
            || !matches!(recovery.decision.as_str(), "successor" | "supersede")
        {
            return Err(selected_lineage_error(
                root,
                "lineage_recovery_edge_mismatch",
                "edge does not bind the selected predecessor and successor decision",
            ));
        }
    }
    Ok(())
}

pub fn selected_successor_lineage_recovery_resolves_pending_close(
    root: &Path,
    work_item_id: &str,
    expected_repository_id: &str,
) -> bool {
    let decisions = root.join(".ai/decisions");
    let Ok(entries) = fs::read_dir(&decisions) else {
        return false;
    };
    let prefix = format!("{work_item_id}.selected-successor-lineage-recovery");
    let mut matches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != format!("{prefix}.json")
            && !(name.starts_with(&format!("{prefix}.")) && name.ends_with(".json"))
        {
            continue;
        }
        if !is_regular_non_symlink(&path).unwrap_or(false) {
            return false;
        }
        let Ok(bytes) = super::read_governance_bytes(&path) else {
            return false;
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return false;
        };
        if name != format!("{prefix}.json") {
            let Ok(digest) = cockpit_protocol::digest_json(&value) else {
                return false;
            };
            let expected_name = format!(
                "{prefix}.{}.json",
                digest.to_string().trim_start_matches("sha256:")
            );
            if name != expected_name {
                return false;
            }
        }
        let Ok(receipt) = serde_json::from_value::<SelectedSuccessorLineageRecoveryReceipt>(value)
        else {
            return false;
        };
        if validate_selected_successor_lineage_binding(root, &receipt, None).is_err() {
            return false;
        }
        if receipt.repository_id != expected_repository_id
            || !receipt
                .nodes
                .iter()
                .any(|node| node.work_item_id == work_item_id)
        {
            continue;
        }
        matches.push(receipt);
    }
    matches.len() == 1
}

fn preserve_task_outcome_projection_predecessor(
    root: &Path,
    work_item_id: &str,
    summary: &mut serde_json::Value,
) -> Result<(), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let paths = [
        active.join(format!("{work_item_id}.task-report.json")),
        active.join(format!("{work_item_id}.task-report.md")),
        active.join(format!("{work_item_id}.outcome.json")),
    ];
    let present = paths
        .iter()
        .map(|path| optional_regular_artifact(path, "Task Outcome predecessor"))
        .collect::<Result<Vec<_>, _>>()?;
    super::validate_task_outcome_projection_predecessors(
        summary,
        &active.join(format!("{work_item_id}.summary.json")),
    )?;
    let facts = summary
        .get("lifecycleFacts")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| ObserverError::State {
            path: active.join(format!("{work_item_id}.summary.json")),
            message: "Summary lifecycleFacts is missing or invalid".into(),
        })?;
    let finish_binding_value = facts.get("taskOutcomeProjectionFinishBinding");
    let has_finish_binding_declaration = finish_binding_value.is_some();
    let finish_binding_value = finish_binding_value.unwrap_or(&serde_json::Value::Null);
    let events_path = active.join(format!("{work_item_id}.events.jsonl"));
    let has_events = optional_regular_artifact(&events_path, "Task Outcome events")?;
    let events = if has_events {
        let bytes =
            super::read_governance_bytes(&events_path).map_err(|source| ObserverError::Read {
                path: events_path.clone(),
                source,
            })?;
        super::validate_task_outcome_events_bytes(
            &events_path,
            &bytes,
            &repository_id(root).to_string(),
            work_item_id,
        )?
    } else {
        Vec::new()
    };
    let completed_event = events
        .iter()
        .rev()
        .find(|event| event.event_type == "completed");
    let has_completion_event_declaration = completed_event.is_some()
        || events
            .iter()
            .any(|event| event.projection_binding.is_some());
    let is_current_finish = has_finish_binding_declaration;

    if !is_current_finish && has_completion_event_declaration {
        let already_preserved = completed_event
            .and_then(|event| event.projection_binding.as_ref())
            .is_some_and(|event_binding| {
                facts
                    .get("taskOutcomeProjectionPredecessors")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|predecessors| {
                        predecessors.iter().any(|value| {
                            serde_json::from_value::<
                                cockpit_protocol::TaskOutcomeProjectionPredecessor,
                            >(value.clone())
                            .is_ok_and(|predecessor| {
                                predecessor.finish_binding.as_ref() == Some(event_binding)
                            })
                        })
                    })
            });
        if already_preserved {
            return Ok(());
        }
        return Err(ObserverError::State {
            path: events_path,
            message:
                "completion event exists without its fixed finish binding and preserved predecessor"
                    .into(),
        });
    }
    if !is_current_finish {
        return Ok(());
    }
    if present.iter().all(|value| !value) {
        return Err(ObserverError::State {
            path: active,
            message: "finish-bound predecessor Task Outcome projection artifacts are missing"
                .into(),
        });
    }
    if present.iter().any(|value| !value) {
        return Err(ObserverError::State {
            path: active,
            message: "cannot preserve an incomplete predecessor Task Outcome projection".into(),
        });
    }
    let policy = if summary["taskOutcomeProjectionPolicy"].is_null() {
        None
    } else {
        Some(
            serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPolicy>(
                summary["taskOutcomeProjectionPolicy"].clone(),
            )
            .map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: format!("predecessor Task Outcome projection policy is invalid: {error}"),
            })?,
        )
    };
    let finish_binding = if is_current_finish {
        Some(
            serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionFinishBinding>(
                finish_binding_value.clone(),
            )
            .map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: format!("predecessor Task Outcome finish binding is invalid: {error}"),
            })?,
        )
    } else {
        None
    };
    let json = super::read_governance_bytes(&paths[0]).map_err(|source| ObserverError::Read {
        path: paths[0].clone(),
        source,
    })?;
    let markdown =
        super::read_governance_bytes(&paths[1]).map_err(|source| ObserverError::Read {
            path: paths[1].clone(),
            source,
        })?;
    let outcome =
        super::read_governance_bytes(&paths[2]).map_err(|source| ObserverError::Read {
            path: paths[2].clone(),
            source,
        })?;
    if let Some(binding) = &finish_binding {
        let completion_event_binding =
            completed_event.and_then(|event| event.projection_binding.as_ref());
        if completion_event_binding != Some(binding) {
            return Err(ObserverError::State {
                path: events_path,
                message: "finish-bound predecessor has no matching completion event binding".into(),
            });
        }
        let policy = policy.as_ref().ok_or_else(|| ObserverError::State {
            path: paths[0].clone(),
            message: "predecessor finish binding exists without its projection policy".into(),
        })?;
        let policy_digest =
            cockpit_protocol::digest_json(policy).map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: error.to_string(),
            })?;
        let outcome_value: serde_json::Value =
            serde_json::from_slice(&outcome).map_err(|error| ObserverError::State {
                path: paths[2].clone(),
                message: format!("predecessor Outcome is invalid: {error}"),
            })?;
        if binding.projection_policy_digest != policy_digest
            || binding.task_report_json_digest != Digest::sha256_bytes(&json)
            || binding.task_report_markdown_digest != Digest::sha256_bytes(&markdown)
            || outcome_value["taskReportDigest"] != binding.task_report_json_digest.to_string()
            || outcome_value["taskReportMarkdownDigest"]
                != binding.task_report_markdown_digest.to_string()
        {
            return Err(ObserverError::State {
                path: paths[0].clone(),
                message: "predecessor Task Outcome bytes do not match their finish binding".into(),
            });
        }
    }
    let decode = |bytes: Vec<u8>, path: &Path| {
        String::from_utf8(bytes).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: format!("predecessor Task Outcome bytes are not UTF-8: {error}"),
        })
    };
    let predecessor = cockpit_protocol::TaskOutcomeProjectionPredecessor {
        schema_version: 1,
        policy,
        finish_binding,
        task_report_json_utf8: decode(json, &paths[0])?,
        task_report_markdown_utf8: decode(markdown, &paths[1])?,
        outcome_json_utf8: decode(outcome, &paths[2])?,
    };
    let facts = summary
        .get_mut("lifecycleFacts")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| ObserverError::State {
            path: paths[0].clone(),
            message: "Summary lifecycleFacts is not an object".into(),
        })?;
    let history = facts
        .entry("taskOutcomeProjectionPredecessors")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .ok_or_else(|| ObserverError::State {
            path: paths[0].clone(),
            message: "Task Outcome predecessor history must be an array".into(),
        })?;
    let already_preserved = history.iter().any(|value| {
        serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPredecessor>(value.clone())
            .is_ok_and(|existing| existing == predecessor)
    });
    if !already_preserved {
        history.push(
            serde_json::to_value(predecessor).map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: error.to_string(),
            })?,
        );
    }
    Ok(())
}

fn prepare_retry_summary(
    summary_path: &Path,
    mut summary: serde_json::Value,
    relative_decision_path: String,
    decision_digest: &Digest,
    current_contract: &Digest,
    refreshed_at: String,
) -> Result<serde_json::Value, ObserverError> {
    let state = summary["state"].as_str().unwrap_or_default();
    if !matches!(state, "checkpointed" | "finish_ready") {
        return Err(ObserverError::State {
            path: summary_path.into(),
            message: format!("retry recovery requires finish_ready state, got {state}"),
        });
    }
    if state == "finish_ready" {
        let lifecycle_retry = summary["failedGate"]
            .as_str()
            .is_some_and(|gate| gate.starts_with("finish."));
        if summary["checkpointCount"] != serde_json::json!(1)
            || (!matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
                && !lifecycle_retry)
        {
            return Err(ObserverError::State {
                path: summary_path.into(),
                message: "retry recovery requires one checkpoint and either a non-red preflight result or a failed finish.lifecycle transition".into(),
            });
        }
        summary["state"] = serde_json::json!("checkpointed");
        summary["updatedAt"] = refreshed_at.into();
    }
    if let Some(entries) = summary
        .get_mut("checkpointEvidence")
        .and_then(serde_json::Value::as_array_mut)
    {
        entries.retain(|entry| {
            entry.get("stage").and_then(serde_json::Value::as_str) != Some("before_finish")
        });
    }
    if let Some(object) = summary.as_object_mut() {
        object.remove("failedGate");
        object.remove("recoveryCondition");
        object.remove("outcomeState");
    }
    summary["recoveryRetryPending"] = serde_json::json!(true);
    summary["recoveryRetryDecisionPath"] = relative_decision_path.into();
    summary["recoveryRetryDecisionDigest"] = decision_digest.to_string().into();
    summary["recoveryRetryContractDigest"] = current_contract.to_string().into();
    Ok(summary)
}

fn versioned_recovery_path(decisions: &Path, id: &str, digest: &Digest) -> PathBuf {
    let digest = digest.to_string();
    decisions.join(format!(
        "{id}.recovery.{}.json",
        digest.trim_start_matches("sha256:")
    ))
}

fn retry_json_digest(path: &Path, value: &serde_json::Value) -> Result<Digest, ObserverError> {
    cockpit_protocol::digest_json(value)
        .map_err(|e| recovery_decision_error(path, "retry_digest_invalid", e))
}

struct RetryFiles<'a> {
    root: &'a Path,
    id: &'a str,
    summary: &'a Path,
    receipt: &'a Path,
    contract: &'a Path,
}

impl RetryFiles<'_> {
    fn prepare(
        &self,
        mut predecessor: serde_json::Value,
        decision: &serde_json::Value,
        updated_at: String,
    ) -> Result<(serde_json::Value, Vec<u8>), ObserverError> {
        let bytes = serde_json::to_vec(&predecessor)
            .map_err(|e| recovery_decision_error(self.summary, "predecessor_summary_invalid", e))?;
        if matches!(
            predecessor["state"].as_str(),
            Some("checkpointed" | "finish_ready")
        ) {
            preserve_task_outcome_projection_predecessor(self.root, self.id, &mut predecessor)?;
        }
        let mut summary = prepare_retry_summary(
            self.summary,
            predecessor,
            repository_relative_path(self.root, self.receipt),
            &retry_json_digest(self.receipt, decision)?,
            &contract_digest(self.contract)?,
            updated_at,
        )?;
        summary["recoveryRetryCommit"] =
            serde_json::json!({ "receipt": decision, "predecessorBytes": bytes.len() });
        Ok((summary, bytes))
    }
}

fn project_committed_retry(
    guard: &super::LifecycleLockGuard,
    root: &Path,
    id: &str,
    contract_path: &Path,
    summary_path: &Path,
    request: &RecoveryDecisionReceipt,
    runtime: &RuntimeContext,
) -> Result<Option<serde_json::Value>, ObserverError> {
    if summary_path.parent() != Some(root.join(".ai/work-items/active").as_path()) {
        return Ok(None);
    }
    let summary = read_json(summary_path)?;
    let decision = serde_json::to_value(request)
        .map_err(|e| recovery_decision_error(summary_path, "candidate_schema_invalid", e))?;
    if summary["recoveryRetryPending"] != true
        || summary["state"] != "checkpointed"
        || summary["recoveryRetryCommit"].get("receipt") != Some(&decision)
    {
        return Ok(None);
    }
    let digest = retry_json_digest(summary_path, &decision)?;
    let decisions = root.join(".ai/decisions");
    let canonical = decisions.join(format!("{id}.recovery.json"));
    let path = match fs::symlink_metadata(&canonical) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => canonical,
        Ok(meta) if meta.is_file() => versioned_recovery_path(&decisions, id, &digest),
        Ok(_) => return Ok(None),
        Err(source) => {
            return Err(ObserverError::Read {
                path: canonical,
                source,
            });
        }
    };
    if summary["recoveryRetryDecisionPath"] != repository_relative_path(root, &path)
        || summary["recoveryRetryDecisionDigest"] != digest.to_string()
        || summary["recoveryRetryContractDigest"] != contract_digest(contract_path)?.to_string()
    {
        return Ok(None);
    }
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Ok(_) => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    let selection = retry_json_digest(summary_path, &summary)?;
    let size = summary["recoveryRetryCommit"]["predecessorBytes"]
        .as_u64()
        .ok_or_else(|| {
            recovery_decision_error(
                summary_path,
                "retry_predecessor_invalid",
                "missing committed predecessor length",
            )
        })?;
    let predecessor = guard.read_retry_predecessor(&selection, size)?;
    validate_recovery_bindings(
        root,
        id,
        request,
        Some(runtime),
        contract_path,
        RecoveryPredecessor::Admitted {
            path: summary_path,
            summary: predecessor.clone(),
        },
    )?;
    let files = RetryFiles {
        root,
        id,
        summary: summary_path,
        receipt: &path,
        contract: contract_path,
    };
    let (expected, _) = files.prepare(
        predecessor,
        &decision,
        summary["updatedAt"].as_str().unwrap_or_default().to_owned(),
    )?;
    if expected != summary {
        return Err(recovery_decision_error(
            summary_path,
            "retry_projection_mismatch",
            "current retry transition differs from its committed Summary",
        ));
    }
    guard.project_retry_receipt(&path, &decision)?;
    Ok(Some(decision))
}

fn publish_retry_decision(
    guard: &super::LifecycleLockGuard,
    root: &Path,
    work_item_id: &str,
    contract_path: &Path,
    summary_path: &Path,
    decision_path: &Path,
    decision: &serde_json::Value,
) -> Result<(), ObserverError> {
    if summary_path.parent() != Some(root.join(".ai/work-items/active").as_path()) {
        return Err(ObserverError::State {
            path: summary_path.into(),
            message: "retry recovery requires an active Work Item Summary".into(),
        });
    }
    let files = RetryFiles {
        root,
        id: work_item_id,
        summary: summary_path,
        receipt: decision_path,
        contract: contract_path,
    };
    let (bound, predecessor) = files.prepare(read_json(summary_path)?, decision, now())?;
    let selection = retry_json_digest(summary_path, &bound)?;
    guard.retain_retry_predecessor(&selection, &predecessor)?;
    #[cfg(test)]
    retry_write_point(RetryWritePoint::Prepared);
    guard.require_subject(root, work_item_id)?;
    guard.discard_verification_stages()?;
    let bytes = serde_json::to_vec_pretty(&bound).map_err(|error| ObserverError::State {
        path: summary_path.to_path_buf(),
        message: error.to_string(),
    })?;
    guard.publish_single_verification_file(
        super::lifecycle_lock_guard::VerificationFile::Summary,
        &bytes,
    )?;
    #[cfg(test)]
    retry_write_point(RetryWritePoint::Bound);
    guard.project_retry_receipt(decision_path, decision)?;
    #[cfg(test)]
    retry_write_point(RetryWritePoint::Committed);
    Ok(())
}

pub(super) fn work_item_artifact_path(
    root: &Path,
    work_item_id: &str,
    suffix: &str,
) -> Result<PathBuf, ObserverError> {
    work_item_artifact_path_optional(root, work_item_id, suffix)?.ok_or_else(|| {
        ObserverError::State {
            path: root.join(".ai/work-items"),
            message: format!("Work Item artifact not found: {work_item_id}.{suffix}"),
        }
    })
}

pub(super) fn record_process_start(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    node_id: &str,
    runtime_digest: &str,
    process_id: u32,
) -> Result<(), ObserverError> {
    let guard = acquire_lifecycle_lock(root, work_item_id)?;
    guard.require_subject(root, work_item_id)?;
    let path = work_item_artifact_path(root, work_item_id, "summary.json")?;
    if !path.starts_with(root.join(".ai/work-items/active")) {
        return Err(ObserverError::State {
            path,
            message: "cannot record a process in an archived Summary".into(),
        });
    }
    let mut summary = read_json(&path)?;
    if summary["workItemId"] != work_item_id
        || summary["repositoryId"] != repository_id(root).to_string()
    {
        return Err(ObserverError::State {
            path,
            message: "process Summary identity mismatch".into(),
        });
    }
    let object = summary
        .as_object_mut()
        .ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "process Summary must be an object".into(),
        })?;
    let ledger = object
        .entry("processCleanup")
        .or_insert_with(|| serde_json::json!({"schemaVersion": 1, "entries": []}));
    let entries = ledger["entries"]
        .as_array_mut()
        .ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "invalid process Summary entries".into(),
        })?;
    if entries.iter().any(|entry| {
        entry["executionId"].as_str() == Some(execution_id)
            && entry["nodeId"].as_str() == Some(node_id)
    }) {
        return Err(ObserverError::State {
            path,
            message: "duplicate process start observation".into(),
        });
    }
    entries.push(serde_json::json!({
        "executionId": execution_id, "nodeId": node_id, "runtimeDigest": runtime_digest,
        "processId": process_id, "platform": std::env::consts::OS,
        "platformIdentity": null, "identityStrength": "numeric_pid_only", "startedAt": now(),
        "state": "started", "directChildReaped": false,
    }));
    summary["updatedAt"] = now().into();
    atomic_json(&path, &summary)
}

pub(super) fn record_process_results(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    records: &[cockpit_verification::VerificationExecutionRecord],
) -> Result<(), ObserverError> {
    if !records.iter().any(|record| record.spawned) {
        return Ok(());
    }
    let guard = acquire_lifecycle_lock(root, work_item_id)?;
    guard.require_subject(root, work_item_id)?;
    let path = work_item_artifact_path(root, work_item_id, "summary.json")?;
    if !path.starts_with(root.join(".ai/work-items/active")) {
        return Err(ObserverError::State {
            path,
            message: "cannot update an archived process Summary".into(),
        });
    }
    let mut summary = read_json(&path)?;
    if summary["workItemId"] != work_item_id
        || summary["repositoryId"] != repository_id(root).to_string()
    {
        return Err(ObserverError::State {
            path,
            message: "process Summary identity mismatch".into(),
        });
    }
    let entries = summary["processCleanup"]["entries"]
        .as_array_mut()
        .ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "process Summary entries unavailable".into(),
        })?;
    for record in records.iter().filter(|record| record.spawned) {
        let entry = entries
            .iter_mut()
            .find(|entry| {
                entry["executionId"].as_str() == Some(execution_id)
                    && entry["nodeId"].as_str() == Some(record.node_id.as_str())
            })
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "spawned process has no Summary start".into(),
            })?;
        let reaped = !record.timed_out
            && (record.exit_code.is_some() || record.termination_signal.is_some());
        if entry["directChildReaped"] == true && !reaped {
            continue;
        }
        entry["state"] = if reaped {
            "direct_child_reaped"
        } else {
            "unknown"
        }
        .into();
        entry["directChildReaped"] = reaped.into();
        entry["unmanagedDescendantsUnproved"] = record.unmanaged_descendants_unproved.into();
        entry["observedAt"] = now().into();
        entry["cleanupUncertainty"] =
            serde_json::to_value(&record.cleanup_uncertainty).map_err(|error| {
                ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                }
            })?;
    }
    summary["updatedAt"] = now().into();
    atomic_json(&path, &summary)
}

pub fn work_item_process_cleanup_report(
    root: &Path,
    work_item_id: &str,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let path = work_item_artifact_path(&root, work_item_id, "summary.json")?;
    let summary = read_json(&path)?;
    if summary["workItemId"] != work_item_id
        || summary["repositoryId"] != repository_id(&root).to_string()
    {
        return Err(ObserverError::State {
            path,
            message: "process Summary identity mismatch".into(),
        });
    }
    let ledger = summary.get("processCleanup");
    let entries = ledger.and_then(|ledger| ledger["entries"].as_array());
    let unresolved = entries.map_or(0, |entries| {
        entries
            .iter()
            .filter(|entry| entry["state"] != "direct_child_reaped")
            .count()
    });
    let state = if ledger.is_none() {
        "not_recorded"
    } else if entries.is_none() || unresolved > 0 {
        "unknown"
    } else if entries.is_some_and(Vec::is_empty) {
        "no_recorded_processes"
    } else {
        "direct_children_reaped"
    };
    Ok(serde_json::json!({
        "workItemId": work_item_id,
        "state": state,
        "unresolvedCount": unresolved,
        "entries": entries.cloned().unwrap_or_default(),
        "action": "no_owned_child_handle_in_separate_process",
        "descendantClosure": "unknown",
        "message": "Historical numeric PIDs cannot authorize signaling or reaping; unresolved entries require owner evidence.",
    }))
}

pub fn work_item_process_cleanup_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    super::task_authorization::require_task_caller(
        root,
        work_item_id,
        "process_cleanup",
        runtime,
        caller,
    )?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let original = work_item_process_cleanup_report(&root, work_item_id)?;
    let summary_path = work_item_artifact_path(&root, work_item_id, "summary.json")?;
    if !summary_path.starts_with(root.join(".ai/work-items/active")) {
        return Ok(original);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut contacted = 0_usize;
    if let Some(entries) = original["entries"].as_array() {
        for entry in entries {
            if entry["state"] == "direct_child_reaped" || Instant::now() >= deadline {
                continue;
            }
            let (Some(execution_id), Some(node_id), Some(process_id)) = (
                entry["executionId"].as_str(),
                entry["nodeId"].as_str(),
                entry["processId"]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok()),
            ) else {
                continue;
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            let response = cockpit_verification::request_process_cleanup_from_owner(
                &root,
                work_item_id,
                execution_id,
                node_id,
                process_id,
                remaining,
            );
            let Some(response) = response else {
                continue;
            };
            contacted += 1;
            if response["state"] != "direct_child_reaped" {
                continue;
            }
            let guard = acquire_lifecycle_lock(&root, work_item_id)?;
            guard.require_subject(&root, work_item_id)?;
            let mut summary = read_json(&summary_path)?;
            if summary["workItemId"] != work_item_id
                || summary["repositoryId"] != repository_id(&root).to_string()
            {
                return Err(ObserverError::State {
                    path: summary_path,
                    message: "process Summary identity mismatch".into(),
                });
            }
            let Some(current) = summary["processCleanup"]["entries"]
                .as_array_mut()
                .and_then(|entries| {
                    entries.iter_mut().find(|current| {
                        current["executionId"].as_str() == Some(execution_id)
                            && current["nodeId"].as_str() == Some(node_id)
                            && current["processId"].as_u64() == Some(u64::from(process_id))
                    })
                })
            else {
                continue;
            };
            current["state"] = "direct_child_reaped".into();
            current["directChildReaped"] = true.into();
            current["observedAt"] = now().into();
            current["cleanupResponse"] = response;
            summary["updatedAt"] = now().into();
            atomic_json(&summary_path, &summary)?;
        }
    }
    let mut report = work_item_process_cleanup_report(&root, work_item_id)?;
    report["action"] = "bounded_owned_child_request".into();
    report["ownersContacted"] = serde_json::json!(contacted);
    Ok(report)
}

fn work_item_artifact_path_optional(
    root: &Path,
    work_item_id: &str,
    suffix: &str,
) -> Result<Option<PathBuf>, ObserverError> {
    for phase in ["active", "archive"] {
        let path = root
            .join(".ai/work-items")
            .join(phase)
            .join(format!("{work_item_id}.{suffix}"));
        if fs::symlink_metadata(&path).is_ok() {
            if !is_regular_non_symlink(&path)? {
                return Err(ObserverError::State {
                    path,
                    message: "Work Item artifact must be a regular non-symlink file".into(),
                });
            }
            return Ok(Some(path));
        }
    }
    Ok(None)
}

const VERIFICATION_ATTEMPT_SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
type CheckpointPublicationHook = Box<dyn FnOnce(&str)>;
#[cfg(test)]
thread_local! {
    static BEFORE_EXECUTION_CHECKPOINT_PUBLISH: std::cell::RefCell<Option<CheckpointPublicationHook>> =
        const { std::cell::RefCell::new(None) };
}

pub struct VerificationRunCheckpoint {
    checkpoint: VerificationExecutionCheckpoint,
    node_ids: BTreeSet<String>,
}

impl VerificationRunCheckpoint {
    pub fn prepare(
        root: &Path,
        requests: &[RepositoryVerificationRequest],
        planned_nodes: &[serde_json::Value],
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
    ) -> Result<Self, ObserverError> {
        let invalid = || ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "verification run checkpoint plan identity mismatch".into(),
        };
        let wi = requests
            .first()
            .and_then(|request| request.work_item_id.as_deref())
            .ok_or_else(invalid)?;
        validate_work_item_id(wi)?;
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root)
            || requests.len() != planned_nodes.len()
        {
            return Err(invalid());
        }
        let source_digest = snapshot_digest(snapshot)?.to_string();
        let repository = repository_id(&root).to_string();
        let runtime_digest = runtime.runtime_digest.to_string();
        let mut node_ids = BTreeSet::new();
        let mut commands = Vec::with_capacity(requests.len());
        for (request, node) in requests.iter().zip(planned_nodes) {
            let binding = &node["identityBinding"];
            let command_digest = binding["commandDigest"]
                .as_str()
                .filter(|value| valid_sha256_digest(value));
            if request.work_item_id.as_deref() != Some(wi)
                || request.runtime_digest != runtime_digest
                || request.node_id.is_empty()
                || !node_ids.insert(request.node_id.clone())
                || node["nodeId"] != request.node_id
                || node["program"] != request.program
                || node["args"] != serde_json::json!(request.args)
                || node["timeoutSeconds"] != effective_verification_timeout_seconds(request)
                || binding["repositoryId"] != repository
                || binding["repositorySnapshotDigest"] != source_digest
                || binding["runtimeDigest"] != runtime_digest
                || command_digest.is_none()
            {
                return Err(invalid());
            }
            commands.push(serde_json::json!({
                "nodeId": request.node_id, "program": request.program, "args": request.args,
                "scope": request.scope, "stage": request.stage, "runner": request.runner,
                "runtimeDigest": request.runtime_digest, "baseCommit": request.base_commit,
                "timeoutSeconds": effective_verification_timeout_seconds(request),
                "commandDigest": command_digest, "plannedNode": node,
            }));
        }
        let contract_path = work_item_artifact_path(&root, wi, "contract.json")?;
        let binding = serde_json::json!({
            "protocolVersion": 1, "schemaVersion": 1, "kind": "verification_run_checkpoint",
            "runId":cockpit_protocol::digest_json(&("ai-cockpit:local-run:v1",wi,std::process::id(),NEXT_ATOMIC_WRITE_ID.fetch_add(1,Ordering::Relaxed),chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos,true))).map_err(|_|invalid())?,
            "workItemId": wi, "repositoryId": repository,
            "runtimeVersion": runtime.runtime_version, "runtimeDigest": runtime_digest,
            "contractDigest": contract_digest(&contract_path)?,
            "contractExecutionScopeDigest": contract_execution_scope_digest(&contract_path)?,
            "repositorySnapshotDigest": source_digest,
            "postExecutionIdentityValidated": false, "commands": commands,
        });
        let checkpoint = VerificationExecutionCheckpoint::open(&root, binding)?;
        let mut prepared = checkpoint.binding.clone();
        prepared["state"] = serde_json::json!("run_prepared");
        checkpoint.publish(prepared)?;
        Ok(Self {
            checkpoint,
            node_ids,
        })
    }

    pub fn local_run_identity(&self) -> LocalVerificationRunIdentity {
        LocalVerificationRunIdentity {
            root: self.checkpoint.root.clone(),
            run_id: self.checkpoint.binding["runId"]
                .as_str()
                .expect("native run identity")
                .into(),
        }
    }

    pub fn persist_local_run_attempt(
        &self,
        requests: &[RepositoryVerificationRequest],
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
        write: LocalRunAttemptWrite<'_>,
    ) -> Result<serde_json::Value, ObserverError> {
        persist_verification_attempt_internal(
            &self.checkpoint.root,
            self.checkpoint.binding["workItemId"]
                .as_str()
                .expect("typed WI"),
            requests,
            snapshot,
            runtime,
            write.state,
            write.diagnostic,
            write.receipt,
            write.supersedes,
            Some(
                self.checkpoint.binding["runId"]
                    .as_str()
                    .expect("native run identity"),
            ),
        )
    }

    pub fn record_local_run_completion(
        &self,
        parent_summary: &serde_json::Value,
    ) -> Result<serde_json::Value, ObserverError> {
        self.checkpoint.require_current_destination()?;
        let id = parent_summary["attemptId"]
            .as_str()
            .filter(|id| valid_sha256_digest(id))
            .ok_or_else(|| {
                local_node_error(&self.checkpoint.root, "invalid run terminal identity")
            })?;
        let wi = self.checkpoint.binding["workItemId"]
            .as_str()
            .expect("typed WI");
        let name = format!(
            "{wi}.verification-attempt.{}.json",
            id.trim_start_matches("sha256:")
        );
        let bytes = super::legacy_closeout_source::read_regular_cap_bounded(
            &self.checkpoint.evidence,
            &name,
            &self.checkpoint.root.join(".ai/evidence").join(&name),
            MAX_VERIFICATION_ATTEMPT_RECORD_BYTES,
        )?;
        super::reject_duplicate_json_keys(&bytes)
            .map_err(|_| local_node_error(&self.checkpoint.root, "duplicate run terminal keys"))?;
        let parent: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| local_node_error(&self.checkpoint.root, "invalid run terminal bytes"))?;
        if !verification_attempt_content_digest_matches(&parent)
            || parent["attemptId"] != id
            || parent["state"] != "execution_completed"
            || parent["passed"] != true
            || parent["runId"] != self.checkpoint.binding["runId"]
            || !local_run_parent_binding_matches(&self.checkpoint.binding, &parent)
        {
            return Err(local_node_error(
                &self.checkpoint.root,
                "invalid successful run terminal link",
            ));
        }
        let mut value = self.checkpoint.binding.clone();
        value["state"] = serde_json::json!("run_completed");
        value["parentAttemptId"] = parent["attemptId"].clone();
        self.checkpoint.publish(value)
    }

    pub fn record_interrupted(
        &self,
        completed: &[&cockpit_verification::VerificationReceipt],
        unavailable: &[(String, String)],
        unstarted: &[String],
        phase: &str,
        diagnostic: &str,
    ) -> Result<serde_json::Value, ObserverError> {
        let value =
            self.interruption_facts(completed, unavailable, unstarted, phase, diagnostic)?;
        self.checkpoint.publish(value)
    }

    pub fn interruption_facts(
        &self,
        completed: &[&cockpit_verification::VerificationReceipt],
        unavailable: &[(String, String)],
        unstarted: &[String],
        phase: &str,
        diagnostic: &str,
    ) -> Result<serde_json::Value, ObserverError> {
        let invalid = || ObserverError::State {
            path: self.checkpoint.root.join(".ai/evidence"),
            message: "interrupted verification node inventory is incomplete or contradictory"
                .into(),
        };
        let mut observed = BTreeSet::new();
        let mut completed_nodes = Vec::new();
        for receipt in completed {
            if receipt.results.is_empty() {
                return Err(invalid());
            }
            for result in &receipt.results {
                if !observed.insert(result.node_id.clone()) {
                    return Err(invalid());
                }
                completed_nodes.push(result.node_id.clone());
            }
            if receipt.execution_records.iter().any(|record| {
                !receipt
                    .results
                    .iter()
                    .any(|result| result.node_id == record.node_id)
            }) {
                return Err(invalid());
            }
        }
        for node in unavailable.iter().map(|(node, _)| node).chain(unstarted) {
            if !observed.insert(node.clone()) {
                return Err(invalid());
            }
        }
        if observed != self.node_ids || phase.trim().is_empty() || diagnostic.trim().is_empty() {
            return Err(invalid());
        }
        let mut value = self.checkpoint.binding.clone();
        value["state"] = serde_json::json!("interrupted");
        value["completedNodes"] = serde_json::json!(completed_nodes);
        value["completedReceipts"] = serde_json::json!(completed);
        value["unavailableNodes"] = serde_json::json!(unavailable.iter().map(|(node, message)| serde_json::json!({
            "nodeId": node, "executionState": "unknown",
            "diagnostic": truncate_diagnostic_text(message.clone(), MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES),
        })).collect::<Vec<_>>());
        value["unstartedNodes"] = serde_json::json!(unstarted);
        value["diagnostic"] = serde_json::json!({
            "phase": phase,
            "message": truncate_diagnostic_text(diagnostic.into(), MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES),
        });
        value["passed"] = serde_json::json!(false);
        Ok(value)
    }
}

pub(crate) struct VerificationExecutionCheckpoint {
    root: PathBuf,
    pinned_root: super::legacy_closeout_source::PinnedRoot,
    evidence: cap_std::fs::Dir,
    binding: serde_json::Value,
}

impl VerificationExecutionCheckpoint {
    pub(crate) fn prepare(
        root: &Path,
        request: &RepositoryVerificationRequest,
        snapshot: &RepositorySnapshot,
        runtime: &RuntimeContext,
        command_digest: String,
    ) -> Result<Self, ObserverError> {
        let wi = request
            .work_item_id
            .as_deref()
            .ok_or_else(|| ObserverError::State {
                path: root.into(),
                message: "execution checkpoint requires a Work Item".into(),
            })?;
        validate_work_item_id(wi)?;
        if !valid_sha256_digest(&command_digest)
            || request.runtime_digest != runtime.runtime_digest.to_string()
            || fs::canonicalize(&snapshot.root).ok().as_deref() != Some(root)
        {
            return Err(ObserverError::State {
                path: root.into(),
                message: "execution checkpoint identity mismatch".into(),
            });
        }
        let contract_path = work_item_artifact_path(root, wi, "contract.json")?;
        let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
        let execution_id = cockpit_protocol::digest_json(&serde_json::json!({
            "repositoryId": repository_id(root),
            "workItemId": wi,
            "nodeId": request.node_id,
            "runtimeDigest": runtime.runtime_digest,
            "processId": std::process::id(),
            "sequence": sequence,
            "startedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true),
        }))
        .map_err(|error| ObserverError::State {
            path: root.into(),
            message: error.to_string(),
        })?;
        let binding = serde_json::json!({
            "protocolVersion": 1,
            "schemaVersion": 1,
            "kind": "verification_execution_checkpoint",
            "executionId": execution_id,
            "workItemId": wi,
            "repositoryId": repository_id(root),
            "runtimeVersion": runtime.runtime_version,
            "runtimeDigest": runtime.runtime_digest,
            "contractDigest": contract_digest(&contract_path)?,
            "contractExecutionScopeDigest": contract_execution_scope_digest(&contract_path)?,
            "repositorySnapshotDigest": snapshot_digest(snapshot)?,
            "postExecutionIdentityValidated": false,
            "commands": [{
                "nodeId": request.node_id, "program": request.program, "args": request.args,
                "scope": request.scope, "stage": request.stage, "runner": request.runner,
                "runtimeDigest": request.runtime_digest, "baseCommit": request.base_commit,
                "timeoutSeconds": effective_verification_timeout_seconds(request),
                "commandDigest": command_digest,
            }],
        });
        let checkpoint = Self::open(root, binding)?;
        checkpoint.persist("execution_prepared", None, None)?;
        Ok(checkpoint)
    }

    pub(crate) fn local_execution_id(&self) -> Option<&str> {
        self.binding["executionId"].as_str()
    }

    fn open(root: &Path, binding: serde_json::Value) -> Result<Self, ObserverError> {
        let pinned_root = super::legacy_closeout_source::PinnedRoot::open(root)?;
        let root_dir = pinned_root.directory()?;
        let ai = super::evidence_store::open_cap_directory_nofollow_strict(
            &root_dir,
            ".ai",
            &root.join(".ai"),
        )?;
        let evidence = super::evidence_store::create_and_open_cap_directory(
            &ai,
            "evidence",
            &root.join(".ai/evidence"),
        )?;
        Ok(Self {
            root: root.into(),
            pinned_root,
            evidence,
            binding,
        })
    }

    pub(crate) fn observe(
        &self,
        result: &Result<
            cockpit_verification::VerificationReceipt,
            cockpit_verification::ExecutionError,
        >,
    ) -> Result<(), ObserverError> {
        let value = match result {
            Ok(receipt) => {
                let receipt =
                    serde_json::to_value(receipt).map_err(|error| ObserverError::State {
                        path: self.root.clone(),
                        message: error.to_string(),
                    })?;
                self.observation("node_execution_completed", Some(receipt), None)
            }
            Err(error) => self.observation(
                "execution_outcome_unavailable",
                None,
                Some(error.to_string()),
            ),
        };
        self.publish(value.clone()).map(|_| ()).map_err(|source| {
            ObserverError::VerificationCheckpointPublication {
                source: Box::new(source),
                observation: Box::new(value),
            }
        })
    }

    fn require_current_destination(&self) -> Result<(), ObserverError> {
        self.pinned_root.require_current()?;
        let root_dir = self.pinned_root.directory()?;
        let ai = super::evidence_store::open_cap_directory_nofollow_strict(
            &root_dir,
            ".ai",
            &self.root.join(".ai"),
        )?;
        let current = super::evidence_store::open_cap_directory_nofollow_strict(
            &ai,
            "evidence",
            &self.root.join(".ai/evidence"),
        )?;
        if super::legacy_closeout_source::directory_identity(&self.root, &current)?
            != super::legacy_closeout_source::directory_identity(&self.root, &self.evidence)?
        {
            return Err(ObserverError::State {
                path: self.root.join(".ai/evidence"),
                message: "execution checkpoint evidence directory changed".into(),
            });
        }
        Ok(())
    }

    fn persist(
        &self,
        state: &str,
        receipt: Option<serde_json::Value>,
        diagnostic: Option<String>,
    ) -> Result<(), ObserverError> {
        self.publish(self.observation(state, receipt, diagnostic))
            .map(|_| ())
    }

    fn observation(
        &self,
        state: &str,
        receipt: Option<serde_json::Value>,
        diagnostic: Option<String>,
    ) -> serde_json::Value {
        let mut value = self.binding.clone();
        value["state"] = serde_json::json!(state);
        value["createdAt"] = serde_json::json!(
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
        );
        value["passed"] = serde_json::json!(false);
        value["executionRecords"] = receipt
            .as_ref()
            .map(|receipt| receipt["executionRecords"].clone())
            .unwrap_or_else(|| serde_json::json!([]));
        value["processesSpawned"] = receipt
            .as_ref()
            .map(|receipt| receipt["processesSpawned"].clone())
            .unwrap_or_else(|| {
                if state == "execution_prepared" {
                    serde_json::json!(0)
                } else {
                    serde_json::Value::Null
                }
            });
        value["receipt"] = serde_json::json!(receipt);
        if let Some(diagnostic) = diagnostic {
            value["diagnostic"] = serde_json::json!({
                "code": "executor_outcome_unavailable",
                "message": truncate_diagnostic_text(diagnostic, MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES),
            });
        }
        value
    }

    fn publish(&self, mut value: serde_json::Value) -> Result<serde_json::Value, ObserverError> {
        self.require_current_destination()?;
        value["createdAt"] = serde_json::json!(
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
        );
        value["passed"] = serde_json::json!(false);
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: self.root.clone(),
                message: error.to_string(),
            })?;
        value["checkpointId"] = serde_json::json!(digest);
        let bytes = serde_json::to_vec_pretty(&value).map_err(|error| ObserverError::State {
            path: self.root.clone(),
            message: error.to_string(),
        })?;
        if bytes.len() as u64 > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES {
            return Err(ObserverError::State {
                path: self.root.join(".ai/evidence"),
                message: "execution checkpoint exceeds its byte limit".into(),
            });
        }
        let name = format!(
            "{}.verification-attempt.{}.json",
            self.binding["workItemId"]
                .as_str()
                .expect("typed Work Item"),
            digest
                .to_string()
                .strip_prefix("sha256:")
                .expect("SHA-256 digest")
        );
        #[cfg(test)]
        BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
            if let Some(hook) = pending.take() {
                hook(&name);
            }
        });
        super::evidence_store::write_cap_immutable(
            &self.evidence,
            &name,
            &self.root.join(".ai/evidence").join(&name),
            &bytes,
        )?;
        self.require_current_destination()?;
        Ok(value)
    }
}

#[cfg(all(test, unix))]
mod execution_checkpoint_publication_tests {
    use super::*;
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

    fn checkpoint_fixture() -> (tempfile::TempDir, VerificationExecutionCheckpoint) {
        let directory = tempfile::Builder::new()
            .prefix("checkpoint publication with spaces ")
            .tempdir()
            .expect("fixture");
        let root = fs::canonicalize(directory.path()).expect("canonical fixture root");
        fs::create_dir_all(root.join(".ai/evidence")).expect("evidence directory");
        let pinned_root =
            super::super::legacy_closeout_source::PinnedRoot::open(&root).expect("pin root");
        let evidence = pinned_root
            .directory()
            .expect("root capability")
            .open_dir(".ai/evidence")
            .expect("evidence capability");
        let checkpoint = VerificationExecutionCheckpoint {
            root,
            pinned_root,
            evidence,
            binding: serde_json::json!({"workItemId": "WI-CHECKPOINT-IO-FIXTURE"}),
        };
        (directory, checkpoint)
    }

    #[cfg(unix)]
    #[test]
    fn replaced_evidence_during_publish_is_not_a_success() {
        let (_directory, checkpoint) = checkpoint_fixture();
        let evidence = checkpoint.root.join(".ai/evidence");
        let retained = checkpoint.root.join(".ai/evidence-retained");
        let replace = evidence.clone();
        let destination = retained.clone();
        BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
            *pending = Some(Box::new(move |_| {
                fs::rename(&replace, &destination).expect("replace after the precheck");
                fs::create_dir(&replace).expect("new evidence directory");
            }));
        });
        let result = checkpoint.persist("execution_prepared", None, None);
        assert!(
            result.is_err(),
            "publication into a detached directory cannot report success"
        );
        assert!(
            result
                .expect_err("must fail")
                .to_string()
                .contains("execution checkpoint evidence directory changed")
        );
        assert_eq!(fs::read_dir(evidence).expect("current evidence").count(), 0);
        assert_eq!(
            fs::read_dir(retained)
                .expect("retained actual facts")
                .count(),
            1
        );
    }
    #[test]
    fn publication_conflict_keeps_existing_bytes_and_fails() {
        let (_directory, checkpoint) = checkpoint_fixture();
        let evidence = checkpoint.root.join(".ai/evidence");
        let target = evidence.clone();
        BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
            *pending = Some(Box::new(move |name| {
                fs::write(target.join(name), b"retained conflicting bytes").expect("conflict");
            }));
        });
        let result = checkpoint.persist("execution_prepared", None, None);
        assert!(
            result
                .expect_err("must not overwrite")
                .to_string()
                .contains("immutable receipt already exists")
        );
        let entries = fs::read_dir(evidence)
            .expect("retained evidence")
            .collect::<Result<Vec<_>, _>>()
            .expect("entries");
        assert_eq!(
            entries.len(),
            1,
            "temporary publication data must be removed"
        );
        assert_eq!(
            fs::read(entries[0].path()).expect("conflict bytes"),
            b"retained conflicting bytes"
        );
    }

    fn run_fault_child(mode: &str) {
        let executable = std::env::current_exe().expect("test executable");
        let command = cockpit_verification::VerificationCommand::new(
            "owned-checkpoint-io-fault",
            executable.to_str().expect("UTF-8 fixture executable"),
            vec!["--exact".into(),
                "lifecycle::execution_checkpoint_publication_tests::execution_checkpoint_fault_child".into(),
                "--nocapture".into(), "--test-threads=1".into()],
            cockpit_verification::VerificationReusePolicy::NeverReuse,
        )
        .with_environment(vec![("AI_COCKPIT_WI1114_IO_FAULT_CHILD".into(), mode.into())])
        .with_timeout_seconds(5);
        let receipt = cockpit_verification::execute_bounded(vec![command], 1)
            .expect("bounded owned fixture execution");
        assert_eq!(receipt.processes_spawned, 1);
        assert_eq!(receipt.nodes_executed, 1);
        assert_eq!(receipt.execution_records.len(), 1);
        let record = &receipt.execution_records[0];
        let stdout = hex::decode(&record.stdout_hex).expect("stdout");
        let stderr = hex::decode(&record.stderr_hex).expect("stderr");
        assert!(
            receipt.passed,
            "{mode} fixture failed: {}\n{}",
            String::from_utf8_lossy(&stdout),
            String::from_utf8_lossy(&stderr)
        );
        assert!(!record.timed_out && !record.stdout_truncated && !record.stderr_truncated);
        assert!(
            String::from_utf8_lossy(&stdout)
                .contains(&format!("checkpoint fault observed: {mode}")),
            "a real child case must have executed"
        );
    }

    #[test]
    fn actual_write_failure_cleans_temporary_data_and_fails() {
        run_fault_child("write");
    }

    #[test]
    fn fifo_publication_conflict_is_bounded_and_cleans_temporary_data() {
        run_fault_child("fifo");
    }

    #[test]
    fn actual_sync_setup_failure_is_not_reported_as_success() {
        run_fault_child("sync");
    }

    #[test]
    fn execution_checkpoint_fault_child() {
        let Ok(mode) = std::env::var("AI_COCKPIT_WI1114_IO_FAULT_CHILD") else {
            return;
        };
        assert!(
            std::env::args().any(|argument| argument == "--exact"),
            "fault injection requires the isolated exact child case"
        );
        let (_directory, checkpoint) = checkpoint_fixture();
        let evidence = checkpoint.root.join(".ai/evidence");
        match mode.as_str() {
            "write" => {
                let mut limit = libc::rlimit {
                    rlim_cur: 0,
                    rlim_max: 0,
                };
                let (signal, result) = unsafe {
                    assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit), 0);
                    let signal = libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
                    assert_ne!(signal, libc::SIG_ERR);
                    let reduced = libc::rlimit {
                        rlim_cur: 0,
                        rlim_max: limit.rlim_max,
                    };
                    assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &reduced), 0);
                    let result = checkpoint.persist("execution_prepared", None, None);
                    assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
                    (signal, result)
                };
                unsafe {
                    libc::signal(libc::SIGXFSZ, signal);
                }
                match result.expect_err("the real file write must fail") {
                    ObserverError::Read { source, .. } => {
                        assert_eq!(source.raw_os_error(), Some(libc::EFBIG))
                    }
                    error => panic!("expected real EFBIG, got {error}"),
                }
                assert_eq!(fs::read_dir(&evidence).expect("evidence").count(), 0);
            }
            "fifo" => {
                let target = evidence.clone();
                BEFORE_EXECUTION_CHECKPOINT_PUBLISH.with_borrow_mut(|pending| {
                    *pending = Some(Box::new(move |name| {
                        let path = std::ffi::CString::new(target.join(name).as_os_str().as_bytes())
                            .expect("path");
                        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
                    }));
                });
                assert!(
                    checkpoint
                        .persist("execution_prepared", None, None)
                        .is_err()
                );
                let entries = fs::read_dir(&evidence)
                    .expect("evidence")
                    .collect::<Result<Vec<_>, _>>()
                    .expect("entries");
                assert_eq!(
                    entries.len(),
                    1,
                    "failed FIFO comparison must clean its temporary file"
                );
                assert!(!entries[0].file_type().expect("FIFO type").is_file());
            }
            "sync" => {
                assert_ne!(
                    unsafe { libc::geteuid() },
                    0,
                    "permission fault needs an unprivileged fixture"
                );
                let original = fs::metadata(&evidence).expect("permissions").permissions();
                let target = evidence.clone();
                super::super::evidence_store::BEFORE_IMMUTABLE_DIRECTORY_SYNC.with_borrow_mut(
                    |pending| {
                        *pending = Some(Box::new(move || {
                            fs::set_permissions(target, fs::Permissions::from_mode(0o0))
                                .expect("deny sync setup")
                        }));
                    },
                );
                let result = checkpoint.persist("execution_prepared", None, None);
                fs::set_permissions(&evidence, original)
                    .expect("restore owned fixture permissions");
                match result.expect_err("real sync setup must fail") {
                    ObserverError::Read { source, .. } => {
                        assert_eq!(source.raw_os_error(), Some(libc::EACCES))
                    }
                    error => panic!("expected real sync-setup EACCES, got {error}"),
                }
                assert_eq!(
                    fs::read_dir(&evidence)
                        .expect("published fact retained")
                        .count(),
                    1
                );
            }
            _ => panic!("unsupported private fault mode"),
        }
        println!("checkpoint fault observed: {mode}");
    }
}

#[allow(clippy::too_many_arguments)]
pub fn persist_verification_attempt(
    root: &Path,
    work_item_id: &str,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    state: &str,
    diagnostic: Option<(&str, &str)>,
    receipt: Option<&serde_json::Value>,
) -> Result<serde_json::Value, ObserverError> {
    persist_verification_attempt_internal(
        root,
        work_item_id,
        requests,
        snapshot,
        runtime,
        state,
        diagnostic,
        receipt,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn persist_verification_attempt_superseding(
    root: &Path,
    work_item_id: &str,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    state: &str,
    diagnostic: Option<(&str, &str)>,
    receipt: Option<&serde_json::Value>,
    supersedes_attempt_id: &str,
) -> Result<serde_json::Value, ObserverError> {
    persist_verification_attempt_internal(
        root,
        work_item_id,
        requests,
        snapshot,
        runtime,
        state,
        diagnostic,
        receipt,
        Some(supersedes_attempt_id),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn persist_verification_attempt_internal(
    root: &Path,
    work_item_id: &str,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    state: &str,
    diagnostic: Option<(&str, &str)>,
    receipt: Option<&serde_json::Value>,
    supersedes_attempt_id: Option<&str>,
    local_run_id: Option<&str>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if state.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "verification attempt state must not be empty".into(),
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
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract_digest_value = fs::symlink_metadata(&contract_path)
        .ok()
        .filter(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
        .and_then(|_| contract_digest(&contract_path).ok())
        .map(|digest| serde_json::json!(digest));
    let contract_scope_digest_value = contract_execution_scope_digest(&contract_path)
        .ok()
        .map(|digest| serde_json::json!(digest));
    if let Some(supersedes_attempt_id) = supersedes_attempt_id {
        validate_verification_attempt_supersession(
            &root,
            work_item_id,
            snapshot,
            runtime,
            &contract_digest_value,
            &contract_scope_digest_value,
            supersedes_attempt_id,
        )?;
    }
    let command_values = requests
        .iter()
        .map(|request| verification_attempt_command_value(&root, request, snapshot))
        .collect::<Vec<_>>();
    let bound_receipt = bind_verification_attempt_receipt(&root, work_item_id, runtime, receipt)?;
    let execution_records = bound_receipt
        .as_ref()
        .and_then(|value| value.get("executionRecords"))
        .cloned()
        .unwrap_or_else(|| serde_json::json!([]));
    let passed = bound_receipt
        .as_ref()
        .and_then(|value| value.get("passed"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let cleanup_unknown = bound_receipt
        .as_ref()
        .and_then(|value| {
            serde_json::from_value::<cockpit_verification::VerificationReceipt>(value.clone()).ok()
        })
        .is_some_and(|receipt| {
            receipt
                .execution_records
                .iter()
                .any(|record| record.cleanup_uncertainty.is_some())
        });
    let state = if state == "execution_failed" && !passed && cleanup_unknown {
        "cleanup_unknown"
    } else {
        state
    };
    let processes_spawned = bound_receipt
        .as_ref()
        .and_then(|value| value.get("processesSpawned"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_default();
    if matches!(state, "execution_completed" | "formal_receipt_rejected") && !passed {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: format!("verification attempt state {state} requires a passed execution"),
        });
    }
    let (node_execution_facts, local_node_link_state) = if state == "execution_completed" && passed
    {
        match local_node_fact_links(&root, work_item_id, &execution_records) {
            Ok(links) => (links, "available"),
            Err(_) => (serde_json::json!([]), "unavailable"),
        }
    } else {
        (serde_json::json!([]), "not_applicable")
    };
    let mut value = serde_json::json!({
        "protocolVersion": 1,
        "schemaVersion": VERIFICATION_ATTEMPT_SCHEMA_VERSION,
        "kind": "verification_attempt",
        "state": state,
        "workItemId": work_item_id,
        "repositoryId": repository_id(&root),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "contractDigest": contract_digest_value,
        "contractExecutionScopeDigest": contract_scope_digest_value,
        "repositorySnapshotDigest": snapshot_digest(snapshot)?,
        "commands": command_values,
        "passed": passed,
        "processesSpawned": processes_spawned,
        "executionRecords": execution_records,
        "nodeExecutionFacts": node_execution_facts,
        "localNodeLinkState": local_node_link_state,
        "receipt": bound_receipt,
        "createdAt": now(),
    });
    if let Some(run_id) = local_run_id.filter(|id| valid_sha256_digest(id)) {
        value["runId"] = serde_json::json!(run_id);
    }
    if let Some(supersedes_attempt_id) = supersedes_attempt_id {
        value["supersedesAttemptId"] = serde_json::json!(supersedes_attempt_id);
    }
    if let Some((code, message)) = diagnostic {
        value["diagnostic"] = serde_json::json!({
            "code": code,
            "message": truncate_diagnostic_text(
                message.to_owned(),
                MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES,
            ),
        });
    }
    let attempt_id =
        cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?;
    value["attemptId"] = serde_json::json!(attempt_id);
    let evidence_dir = root.join(".ai/evidence");
    match fs::symlink_metadata(&evidence_dir) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ObserverError::State {
                path: evidence_dir,
                message: "verification attempt evidence directory must be a real directory".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(&evidence_dir).map_err(|source| ObserverError::Read {
                path: evidence_dir.clone(),
                source,
            })?;
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: evidence_dir,
                source,
            });
        }
    }
    let attempt_id_string = attempt_id.to_string();
    let suffix = attempt_id_string
        .strip_prefix("sha256:")
        .unwrap_or(&attempt_id_string);
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification-attempt.{suffix}.json"));
    if fs::symlink_metadata(&path)
        .ok()
        .is_some_and(|metadata| metadata.file_type().is_symlink())
    {
        return Err(ObserverError::State {
            path,
            message: "verification attempt record must not be a symlink".into(),
        });
    }
    atomic_json(&path, &value)?;
    Ok(serde_json::json!({
        "attemptId": attempt_id,
        "path": repository_relative_path(&root, &path),
        "state": state,
        "processesSpawned": processes_spawned,
        "passed": passed,
    }))
}

#[allow(clippy::too_many_arguments)]
fn validate_verification_attempt_supersession(
    root: &Path,
    work_item_id: &str,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    contract_digest_value: &Option<serde_json::Value>,
    contract_scope_digest_value: &Option<serde_json::Value>,
    supersedes_attempt_id: &str,
) -> Result<(), ObserverError> {
    if !valid_sha256_digest(supersedes_attempt_id) {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "superseded verification attempt ID must be a SHA-256 digest".into(),
        });
    }
    let suffix = supersedes_attempt_id
        .strip_prefix("sha256:")
        .expect("valid SHA-256 digest has prefix");
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification-attempt.{suffix}.json"));
    let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES
    {
        return Err(ObserverError::State {
            path,
            message: "superseded verification attempt must be a bounded regular file".into(),
        });
    }
    let previous: serde_json::Value = read_json(&path)?;
    if !verification_attempt_content_digest_matches(&previous)
        || previous["attemptId"] != serde_json::json!(supersedes_attempt_id)
        || previous["schemaVersion"] != serde_json::json!(VERIFICATION_ATTEMPT_SCHEMA_VERSION)
        || previous["kind"] != serde_json::json!("verification_attempt")
        || previous["state"] != serde_json::json!("execution_completed")
        || previous["workItemId"] != serde_json::json!(work_item_id)
        || previous["repositoryId"] != serde_json::json!(repository_id(root))
        || previous.get("contractDigest").cloned() != *contract_digest_value
        || previous.get("contractExecutionScopeDigest").cloned() != *contract_scope_digest_value
        || previous["repositorySnapshotDigest"] != serde_json::json!(snapshot_digest(snapshot)?)
        || previous["runtimeVersion"] != serde_json::json!(runtime.runtime_version)
        || previous["runtimeDigest"] != serde_json::json!(runtime.runtime_digest)
        || previous["passed"] != serde_json::json!(true)
        || previous["processesSpawned"].as_u64().unwrap_or_default() == 0
    {
        return Err(ObserverError::State {
            path,
            message: "superseded verification attempt is not a valid matching execution completion"
                .into(),
        });
    }
    Ok(())
}

pub fn load_reusable_verification_attempt(
    root: &Path,
    work_item_id: &str,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<Option<serde_json::Value>, ObserverError> {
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
    let Some(current_scope_digest) = contract_execution_scope_digest(&contract_path).ok() else {
        return Ok(None);
    };
    let directory = root.join(".ai/evidence");
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ObserverError::Read {
                path: directory,
                source,
            });
        }
    };
    let prefix = format!("{work_item_id}.verification-attempt.");
    let mut paths = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".json"))
        })
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths.into_iter().rev() {
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            continue;
        }
        let value = read_json(&path)?;
        if !verification_attempt_path_matches(&path, &value) {
            continue;
        }
        if verification_attempt_matches(
            &root,
            work_item_id,
            requests,
            snapshot,
            runtime,
            &current_scope_digest,
            &value,
        ) {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

fn verification_attempt_path_matches(path: &Path, attempt: &serde_json::Value) -> bool {
    let Some(attempt_id) = attempt.get("attemptId").and_then(serde_json::Value::as_str) else {
        return false;
    };
    let Some(suffix) = attempt_id.strip_prefix("sha256:") else {
        return false;
    };
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(&format!(".{suffix}.json")))
}

fn verification_attempt_command_value(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
) -> serde_json::Value {
    let timeout_seconds = effective_verification_timeout_seconds(request);
    let (command_digest, preparation_error) =
        match prepare_repository_verification_command(root, request, snapshot) {
            Ok(prepared) => (Some(prepared.command.command_digest()), None),
            Err(error) => (None, Some(error.to_string())),
        };
    let mut value = serde_json::json!({
        "nodeId": request.node_id,
        "program": request.program,
        "args": request.args,
        "scope": request.scope,
        "stage": request.stage,
        "runner": request.runner,
        "runtimeDigest": request.runtime_digest,
        "baseCommit": request.base_commit,
        "timeoutSeconds": timeout_seconds,
        "commandDigest": command_digest,
    });
    if let Some(error) = preparation_error {
        value["preparationError"] = serde_json::json!(error);
    }
    value
}

fn bind_verification_attempt_receipt(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    receipt: Option<&serde_json::Value>,
) -> Result<Option<serde_json::Value>, ObserverError> {
    let Some(receipt) = receipt else {
        return Ok(None);
    };
    let Some(mut bound) = receipt.as_object().cloned() else {
        return Ok(Some(receipt.clone()));
    };
    let expected = [
        ("workItemId", serde_json::json!(work_item_id)),
        (
            "repositoryId",
            serde_json::json!(repository_id(root).to_string()),
        ),
        ("runtimeVersion", serde_json::json!(runtime.runtime_version)),
        (
            "runtimeDigest",
            serde_json::json!(runtime.runtime_digest.to_string()),
        ),
    ];
    for (key, expected_value) in expected {
        if let Some(existing) = bound.get(key)
            && !existing.is_null()
            && existing != &expected_value
        {
            return Err(ObserverError::State {
                path: root.join(".ai/evidence"),
                message: format!("verification attempt receipt {key} does not match its binding"),
            });
        }
        bound.insert(key.into(), expected_value);
    }
    Ok(Some(serde_json::Value::Object(bound)))
}

fn contract_execution_scope_digest(path: &Path) -> Result<Digest, ObserverError> {
    let value = read_json(path)?;
    cockpit_protocol::digest_json(&serde_json::json!({
        "scope": value
            .get("scope")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([])),
    }))
    .map_err(|error| ObserverError::State {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

fn verification_attempt_matches(
    root: &Path,
    work_item_id: &str,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    current_scope_digest: &Digest,
    attempt: &serde_json::Value,
) -> bool {
    if !verification_attempt_content_digest_matches(attempt)
        || attempt["schemaVersion"] != serde_json::json!(VERIFICATION_ATTEMPT_SCHEMA_VERSION)
        || attempt["kind"] != serde_json::json!("verification_attempt")
        || attempt["workItemId"] != serde_json::json!(work_item_id)
        || attempt["repositoryId"] != serde_json::json!(repository_id(root))
        || attempt["runtimeVersion"] != serde_json::json!(runtime.runtime_version)
        || attempt["runtimeDigest"] != serde_json::json!(runtime.runtime_digest)
        || attempt["contractExecutionScopeDigest"] != serde_json::json!(current_scope_digest)
        || attempt["repositorySnapshotDigest"]
            != serde_json::json!(
                snapshot_digest(snapshot)
                    .ok()
                    .map(|digest| digest.to_string())
            )
        || !matches!(
            attempt["state"].as_str(),
            Some("execution_completed" | "formal_receipt_rejected")
        )
        || attempt["passed"] != serde_json::json!(true)
    {
        return false;
    }
    let expected_commands = requests
        .iter()
        .map(|request| verification_attempt_command_value(root, request, snapshot))
        .collect::<Vec<_>>();
    if expected_commands
        .iter()
        .any(|command| command["commandDigest"].as_str().is_none())
        || attempt["commands"] != serde_json::json!(expected_commands)
    {
        return false;
    }
    let Some(receipt) = attempt.get("receipt") else {
        return false;
    };
    if receipt["passed"] != serde_json::json!(true)
        || receipt["workItemId"] != serde_json::json!(work_item_id)
        || receipt["repositoryId"] != serde_json::json!(repository_id(root).to_string())
        || receipt["runtimeVersion"] != serde_json::json!(runtime.runtime_version)
        || receipt["runtimeDigest"] != serde_json::json!(runtime.runtime_digest.to_string())
        || attempt["executionRecords"] != receipt["executionRecords"]
        || attempt["processesSpawned"] != receipt["processesSpawned"]
    {
        return false;
    }
    let Some(records) = attempt["executionRecords"].as_array() else {
        return false;
    };
    let expected_digests = expected_commands
        .iter()
        .filter_map(|command| {
            Some((
                command.get("nodeId")?.as_str()?,
                command.get("commandDigest")?.as_str()?,
            ))
        })
        .collect::<BTreeMap<_, _>>();
    let mut seen = BTreeSet::new();
    records.iter().all(|record| {
        let Some(node_id) = record.get("nodeId").and_then(serde_json::Value::as_str) else {
            return false;
        };
        seen.insert(node_id)
            && expected_digests.get(node_id).copied()
                == record
                    .get("commandDigest")
                    .and_then(serde_json::Value::as_str)
            && record["spawned"] == serde_json::json!(true)
            && record["passed"] == serde_json::json!(true)
            && record["timedOut"] == serde_json::json!(false)
            && record["stdoutTruncated"] == serde_json::json!(false)
            && record["stderrTruncated"] == serde_json::json!(false)
            && record.get("exitCode").is_some_and(|value| !value.is_null())
    }) && seen.len() == expected_digests.len()
}

fn verification_attempt_content_digest_matches(attempt: &serde_json::Value) -> bool {
    let Some(attempt_id) = attempt
        .get("attemptId")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
    else {
        return false;
    };
    let mut unsigned = attempt.clone();
    let Some(object) = unsigned.as_object_mut() else {
        return false;
    };
    object.remove("attemptId");
    cockpit_protocol::digest_json(&unsigned).is_ok_and(|digest| digest == attempt_id)
}

pub(crate) struct CurrentVerificationAttemptProjection {
    pub state: String,
    pub attempt_id: String,
    pub path: String,
    pub command_result: Option<String>,
    pub diagnostic_code: Option<String>,
    pub diagnostic_message: Option<String>,
    pub snapshot_digest: String,
}

fn observed_attempt_command_result(record: &serde_json::Value) -> Option<&'static str> {
    let observed = if record["timedOut"] != serde_json::json!(false) {
        "unknown"
    } else if record["terminationSignal"].as_i64().is_some() {
        "failed"
    } else if !record["terminationSignal"].is_null() {
        "unknown"
    } else {
        match record["exitCode"].as_i64() {
            Some(0) => "succeeded",
            Some(_) => "failed",
            None => "unknown",
        }
    };
    match record.get("commandResult") {
        Some(value) if value.as_str() != Some(observed) => None,
        None if record["cleanupUncertainty"].is_object() => None,
        _ => Some(observed),
    }
}

fn summarize_cleanup_unknown_command_results(
    records: &[serde_json::Value],
) -> Option<&'static str> {
    if !records
        .iter()
        .any(|record| record["cleanupUncertainty"].is_object())
    {
        return None;
    }
    let observed = records
        .iter()
        .map(observed_attempt_command_result)
        .collect::<Option<Vec<_>>>()?;
    if observed.contains(&"failed") {
        Some("failed")
    } else if observed.contains(&"unknown") {
        Some("unknown")
    } else {
        Some("succeeded")
    }
}

fn select_current_verification_attempt_projection(
    mut candidates: Vec<(String, Option<String>, CurrentVerificationAttemptProjection)>,
) -> Option<CurrentVerificationAttemptProjection> {
    let completed_attempt_ids = candidates
        .iter()
        .filter(|(_, _, projection)| projection.state == "execution_completed")
        .map(|(_, _, projection)| projection.attempt_id.clone())
        .collect::<BTreeSet<_>>();
    let superseded_attempt_ids = candidates
        .iter()
        .filter(|(_, _, projection)| projection.state == "formal_receipt_rejected")
        .filter_map(|(_, supersedes, _)| supersedes.as_ref())
        .filter(|attempt_id| completed_attempt_ids.contains(*attempt_id))
        .cloned()
        .collect::<BTreeSet<_>>();
    candidates
        .retain(|(_, _, projection)| !superseded_attempt_ids.contains(&projection.attempt_id));

    candidates
        .into_iter()
        .max_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.2.attempt_id.cmp(&right.2.attempt_id))
        })
        .map(|(_, _, projection)| projection)
}

pub(crate) fn current_verification_attempt_projection(
    root: &Path,
    work_item_id: &str,
    contract_path: &Path,
    snapshot: &RepositorySnapshot,
    runtime: Option<&RuntimeContext>,
) -> Result<Option<CurrentVerificationAttemptProjection>, ObserverError> {
    let evidence_dir = root.join(".ai/evidence");
    match fs::symlink_metadata(&evidence_dir) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ObserverError::State {
                path: evidence_dir,
                message: "verification attempt evidence directory must be a real directory".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ObserverError::Read {
                path: evidence_dir,
                source,
            });
        }
    }
    let entries = match fs::read_dir(&evidence_dir) {
        Ok(entries) => entries,
        Err(source) => {
            return Err(ObserverError::Read {
                path: evidence_dir,
                source,
            });
        }
    };
    let expected_contract_digest = contract_digest(contract_path)?.to_string();
    let expected_scope_digest = contract_execution_scope_digest(contract_path)?.to_string();
    let expected_snapshot_digest = snapshot_digest(snapshot)?.to_string();
    let expected_repository_id = repository_id(root).to_string();
    let filename_prefix = format!("{work_item_id}.verification-attempt.");
    let mut candidates = Vec::new();

    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: evidence_dir.clone(),
            source,
        })?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(filename_digest) = name
            .strip_prefix(&filename_prefix)
            .and_then(|value| value.strip_suffix(".json"))
        else {
            continue;
        };
        let file_type = entry.file_type().map_err(|source| ObserverError::Read {
            path: entry.path(),
            source,
        })?;
        if !file_type.is_file() || file_type.is_symlink() {
            continue;
        }
        let metadata = entry.metadata().map_err(|source| ObserverError::Read {
            path: entry.path(),
            source,
        })?;
        if metadata.len() > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES {
            continue;
        }
        let bytes =
            super::read_governance_bytes(entry.path()).map_err(|source| ObserverError::Read {
                path: entry.path(),
                source,
            })?;
        let Ok(attempt) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let attempt_state = attempt["state"].as_str().unwrap_or_default();
        let cleanup_unknown =
            attempt_state == "cleanup_unknown" && attempt["passed"] == serde_json::json!(false);
        let completed = matches!(
            attempt_state,
            "execution_completed" | "formal_receipt_rejected"
        ) && attempt["passed"] == serde_json::json!(true);
        if !verification_attempt_content_digest_matches(&attempt)
            || attempt["attemptId"]
                .as_str()
                .and_then(|value| value.strip_prefix("sha256:"))
                != Some(filename_digest)
            || attempt["schemaVersion"] != serde_json::json!(VERIFICATION_ATTEMPT_SCHEMA_VERSION)
            || attempt["kind"] != serde_json::json!("verification_attempt")
            || attempt["workItemId"] != serde_json::json!(work_item_id)
            || attempt["repositoryId"] != serde_json::json!(expected_repository_id)
            || attempt["contractDigest"] != serde_json::json!(expected_contract_digest)
            || attempt["contractExecutionScopeDigest"] != serde_json::json!(expected_scope_digest)
            || attempt["repositorySnapshotDigest"] != serde_json::json!(expected_snapshot_digest)
            || !(completed || cleanup_unknown)
            || attempt["processesSpawned"].as_u64().unwrap_or_default() == 0
        {
            continue;
        }
        if let Some(runtime) = runtime
            && (attempt["runtimeVersion"] != serde_json::json!(runtime.runtime_version)
                || attempt["runtimeDigest"] != serde_json::json!(runtime.runtime_digest))
        {
            continue;
        }
        let Some(commands) = attempt["commands"].as_array() else {
            continue;
        };
        let Some(records) = attempt["executionRecords"].as_array() else {
            continue;
        };
        let receipt = &attempt["receipt"];
        if commands.is_empty()
            || records.is_empty()
            || receipt["passed"] != attempt["passed"]
            || receipt["workItemId"] != serde_json::json!(work_item_id)
            || receipt["repositoryId"] != serde_json::json!(expected_repository_id)
            || receipt["runtimeVersion"] != attempt["runtimeVersion"]
            || receipt["runtimeDigest"] != attempt["runtimeDigest"]
            || receipt["executionRecords"] != attempt["executionRecords"]
            || receipt["processesSpawned"] != attempt["processesSpawned"]
            || commands.iter().any(|command| {
                let node_id = command.get("nodeId").and_then(serde_json::Value::as_str);
                command
                    .get("commandDigest")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|value| value.parse::<Digest>().ok())
                    .is_none()
                    || node_id.is_none()
            })
            || records.iter().any(|record| {
                record
                    .get("commandDigest")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|value| value.parse::<Digest>().ok())
                    .is_none()
                    || !commands
                        .iter()
                        .any(|command| command.get("nodeId") == record.get("nodeId"))
                    || record["spawned"] != serde_json::json!(true)
                    || (completed
                        && (record["passed"] != serde_json::json!(true)
                            || record["timedOut"] != serde_json::json!(false)))
            })
            || (cleanup_unknown && summarize_cleanup_unknown_command_results(records).is_none())
        {
            continue;
        }
        if cleanup_unknown
            && serde_json::from_value::<cockpit_verification::VerificationReceipt>(receipt.clone())
                .is_err()
        {
            continue;
        }
        let state = attempt_state;
        let command_result = cleanup_unknown
            .then(|| summarize_cleanup_unknown_command_results(records))
            .flatten()
            .map(str::to_owned);
        let diagnostic = attempt.get("diagnostic");
        let (diagnostic_code, diagnostic_message) = if state == "formal_receipt_rejected" {
            let Some(code) = diagnostic
                .and_then(|value| value.get("code"))
                .and_then(serde_json::Value::as_str)
                .filter(|value| {
                    !value.is_empty()
                        && value.len() <= 128
                        && value
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                })
            else {
                continue;
            };
            let Some(message) = diagnostic
                .and_then(|value| value.get("message"))
                .and_then(serde_json::Value::as_str)
                .filter(|value| value.len() <= MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES)
            else {
                continue;
            };
            (Some(code.to_owned()), Some(message.to_owned()))
        } else {
            (None, None)
        };
        let Some(created_at) = attempt.get("createdAt").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let attempt_id = attempt["attemptId"].as_str().unwrap_or_default().to_owned();
        candidates.push((
            created_at.to_owned(),
            attempt
                .get("supersedesAttemptId")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
            CurrentVerificationAttemptProjection {
                state: state.to_owned(),
                attempt_id,
                path: repository_relative_path(root, &entry.path()),
                command_result,
                diagnostic_code,
                diagnostic_message,
                snapshot_digest: expected_snapshot_digest.clone(),
            },
        ));
    }

    Ok(select_current_verification_attempt_projection(candidates))
}

const MAX_VERIFICATION_ATTEMPT_RECORD_BYTES: u64 = 4 * 1024 * 1024;

pub fn record_verification_with_snapshot(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime_version: &str,
    runtime_digest: &Digest,
    snapshot: &RepositorySnapshot,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (runtime_version, runtime_digest),
        snapshot,
        None,
        VerificationRecordingContext {
            caller: None,
            attempt: None,
        },
    )
}

pub fn record_verification_with_runtime(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (&runtime.runtime_version, &runtime.runtime_digest),
        snapshot,
        Some(runtime),
        VerificationRecordingContext {
            caller: None,
            attempt: None,
        },
    )
}

pub fn record_verification_with_caller(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (&runtime.runtime_version, &runtime.runtime_digest),
        snapshot,
        Some(runtime),
        VerificationRecordingContext {
            caller,
            attempt: None,
        },
    )
}

pub fn record_verification_with_attempt(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    snapshot: &RepositorySnapshot,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    attempt: &serde_json::Value,
) -> Result<serde_json::Value, ObserverError> {
    record_verification_internal(
        root,
        work_item_id,
        receipt,
        (&runtime.runtime_version, &runtime.runtime_digest),
        snapshot,
        Some(runtime),
        VerificationRecordingContext {
            caller,
            attempt: Some(attempt),
        },
    )
}

fn project_verification_json(
    guard: Option<&super::LifecycleLockGuard>,
    path: &Path,
    value: &serde_json::Value,
) -> Result<(), ObserverError> {
    match guard {
        None => atomic_json(path, value),
        Some(guard) => {
            let bytes = serde_json::to_vec_pretty(value).map_err(|error| ObserverError::State {
                path: path.into(),
                message: error.to_string(),
            })?;
            guard.project_verification(path, &bytes)
        }
    }
}

struct VerificationRecordTransaction<'a> {
    publication: &'a super::LifecycleLockGuard,
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    needs_rollback: bool,
    recoverable: bool,
}

impl<'a> VerificationRecordTransaction<'a> {
    fn capture(
        publication: &'a super::LifecycleLockGuard,
        recoverable: bool,
        paths: &[PathBuf],
    ) -> Result<Self, ObserverError> {
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let original = match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(ObserverError::State {
                        path: path.clone(),
                        message: "verification projection path must not be a symlink".into(),
                    });
                }
                Ok(metadata) if !metadata.is_file() => {
                    return Err(ObserverError::State {
                        path: path.clone(),
                        message: "verification projection path must be a regular file".into(),
                    });
                }
                Ok(_) => Some(super::read_governance_bytes(path).map_err(|source| {
                    ObserverError::Read {
                        path: path.clone(),
                        source,
                    }
                })?),
                Err(source) if source.kind() == std::io::ErrorKind::NotFound => None,
                Err(source) => {
                    return Err(ObserverError::Read {
                        path: path.clone(),
                        source,
                    });
                }
            };
            files.push((path.clone(), original));
        }
        Ok(Self {
            publication,
            files,
            needs_rollback: false,
            recoverable,
        })
    }

    fn original(&self, path: &Path) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(original, _)| original == path)?
            .1
            .as_deref()
    }

    fn publish_evidence(
        &mut self,
        path: &Path,
        evidence: &serde_json::Value,
    ) -> Result<(), ObserverError> {
        if self.recoverable {
            self.publication.begin_generation()?;
        } else {
            self.publication.begin_verification()?;
        }
        self.needs_rollback = true;
        project_verification_json(self.recoverable.then_some(self.publication), path, evidence)?;
        #[cfg(test)]
        publication_test_point(PublicationPoint::Evidence);
        Ok(())
    }

    fn commit(&mut self) -> Result<(), ObserverError> {
        if self.recoverable {
            self.publication.commit_generation()?;
        } else {
            self.publication.finish_verification()?;
        }
        self.needs_rollback = false;
        Ok(())
    }

    fn rollback(&mut self) -> Result<(), String> {
        if !self.needs_rollback {
            return Ok(());
        }
        if self.recoverable {
            self.publication
                .recover_generation()
                .map_err(|error| error.to_string())?;
            self.needs_rollback = false;
            return Ok(());
        }
        let mut failures = Vec::new();
        for (path, original) in self.files.iter().rev() {
            let result = match original {
                Some(bytes) => atomic_write(path, bytes),
                None => match fs::symlink_metadata(path) {
                    Ok(metadata) if metadata.file_type().is_symlink() => Err(
                        ObserverError::State {
                            path: path.clone(),
                            message: "rollback found a symlink where a new regular projection was written".into(),
                        },
                    ),
                    Ok(metadata) if metadata.is_file() => {
                        fs::remove_file(path).map_err(|source| ObserverError::Read {
                            path: path.clone(),
                            source,
                        })
                    }
                    Ok(_) => Err(ObserverError::State { path: path.clone(), message: "rollback expected an absent or regular projection".into() }),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(source) => Err(ObserverError::Read {
                        path: path.clone(),
                        source,
                    }),
                },
            };
            if let Err(error) = result {
                failures.push(format!("{}: {error}", path.display()));
            }
        }
        self.needs_rollback = false;
        if failures.is_empty() {
            self.publication
                .finish_verification()
                .map_err(|error| error.to_string())
        } else {
            Err(failures.join("; "))
        }
    }
}

impl Drop for VerificationRecordTransaction<'_> {
    fn drop(&mut self) {
        let _ = self.rollback();
    }
}

#[cfg(test)]
type PublicationObserver = fn(&Path, &GovernanceDecision);

#[cfg(test)]
std::thread_local! {
    static BEFORE_VERIFICATION_PUBLICATION: std::cell::Cell<Option<PublicationObserver>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PublicationPoint {
    Prepared,
    FileStaged,
    FileCommitted,
    Evidence,
    Projected,
    BeforeFence,
    AfterFence,
    Report,
    Selected,
    Committed,
}

#[cfg(test)]
std::thread_local! {
    static LEGACY_PUBLICATION_FIXTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static EXIT_AT_PUBLICATION: std::cell::Cell<Option<PublicationPoint>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn publication_test_point(point: PublicationPoint) {
    if EXIT_AT_PUBLICATION.get() == Some(point) {
        std::process::exit(73);
    }
}

#[cfg(test)]
pub(super) fn verification_before_fence() {
    publication_test_point(PublicationPoint::BeforeFence);
}

#[cfg(test)]
pub(super) fn verification_after_fence() {
    publication_test_point(PublicationPoint::AfterFence);
}

#[cfg(test)]
pub(super) fn verification_report_projected() {
    publication_test_point(PublicationPoint::Report);
}

#[cfg(test)]
pub(super) fn verification_generation_selected() {
    publication_test_point(PublicationPoint::Selected);
}

#[cfg(test)]
pub(super) fn verification_file_staged() {
    publication_test_point(PublicationPoint::FileStaged);
}

struct VerificationRecordingContext<'a> {
    caller: Option<&'a cockpit_protocol::TaskAuthorizationCaller>,
    attempt: Option<&'a serde_json::Value>,
}

fn record_verification_internal(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime_identity: (&str, &Digest),
    snapshot: &RepositorySnapshot,
    current_runtime: Option<&RuntimeContext>,
    context: VerificationRecordingContext<'_>,
) -> Result<serde_json::Value, ObserverError> {
    let VerificationRecordingContext { caller, attempt } = context;
    let (runtime_version, runtime_digest) = runtime_identity;
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let lifecycle = acquire_lifecycle_lock(&root, work_item_id)?;
    if let Some(runtime) = current_runtime {
        super::task_authorization::require_task_caller(
            &root,
            work_item_id,
            "run_verification",
            runtime,
            caller,
        )?;
    } else {
        super::task_authorization::reject_legacy_task_write(&root, work_item_id)?;
    }
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let active_contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !active_contract.is_file() {
        return Err(ObserverError::State {
            path: active_contract,
            message: "verification evidence requires an active work item contract".into(),
        });
    }
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let summary: serde_json::Value = read_json(&summary_path)?;
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let prior_evidence_present = fs::symlink_metadata(&evidence_path).is_ok();
    let contract = read_contract(&active_contract)?;
    if contract
        .evidence_class_stages()
        .map_err(|message| ObserverError::State {
            path: active_contract.clone(),
            message,
        })?
        .is_some()
    {
        super::require_verification_custom_evidence(&root, &contract, &summary)?;
    }
    if !matches!(
        summary["state"].as_str(),
        Some("checkpointed" | "finish_ready")
    ) || summary["checkpointCount"] != serde_json::json!(1)
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "verification requires exactly one completed checkpoint and an active lifecycle state".into(),
        });
    }
    let recovery_retry_pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    let contract_amendment_pending = summary
        .get("verificationInvalidatedByContractAmendment")
        .is_some();
    require_current_retry_recovery_binding(&root, work_item_id, &summary, current_runtime)?;
    if !matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
        && !recovery_retry_pending
        && !contract_amendment_pending
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "verification requires a recorded non-red preflight result unless an explicit recovery retry is pending".into(),
        });
    }
    if receipt["passed"] != serde_json::Value::Bool(true) {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "failed verification cannot be recorded as completion evidence".into(),
        });
    }
    if receipt
        .get("workItemId")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|receipt_id| receipt_id != work_item_id)
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "verification receipt belongs to another work item".into(),
        });
    }
    if let Some(runtime) = current_runtime
        && (runtime.runtime_version != runtime_version || runtime.runtime_digest != *runtime_digest)
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message:
                "verification receipt Runtime identity arguments do not match the current Runtime"
                    .into(),
        });
    }
    let expected_repository_id = repository_id(&root).to_string();
    let typed_receipt = bind_typed_verification_receipt(
        receipt,
        work_item_id,
        &expected_repository_id,
        runtime_version,
        runtime_digest,
    )?;
    if current_runtime.is_some() && typed_receipt.is_none() {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence"),
            message: "current Runtime requires a strict typed verification receipt".into(),
        });
    }
    let current_contract_digest = contract_digest(&active_contract)?;
    let same_version_runtime_transition = if prior_evidence_present
        && current_runtime.is_some()
        && summary["state"] == "checkpointed"
    {
        (|| -> Option<bool> {
            let previous = read_json(&evidence_path).ok()?;
            let previous_digest: Digest = previous["runtimeDigest"].as_str()?.parse().ok()?;
            if previous["runtimeVersion"].as_str()? != runtime_version
                || previous_digest == *runtime_digest
                || previous["contractDigest"].as_str()? != current_contract_digest.to_string()
                || previous["repositorySnapshotDigest"].as_str()?
                    != snapshot_digest(snapshot).ok()?.to_string()
            {
                return Some(false);
            }
            let old_policy = super::new_task_outcome_projection_policy(
                &expected_repository_id,
                work_item_id,
                current_contract_digest.clone(),
                snapshot_digest(snapshot).ok()?,
                runtime_version,
                previous_digest,
            );
            if summary.get("taskOutcomeProjectionPolicy")?
                != &serde_json::to_value(old_policy).ok()?
            {
                return Some(false);
            }
            Some(
                super::verification_evidence_state(
                    &root,
                    &contract,
                    snapshot,
                    false,
                    current_runtime,
                )
                .ok()?
                    == EvidenceState::Stale,
            )
        })()
        .unwrap_or(false)
    } else {
        false
    };
    let checkpointed_source_transition = if prior_evidence_present
        && current_runtime.is_some()
        && summary["state"] == "checkpointed"
    {
        (|| -> Option<bool> {
            let previous = read_json(&evidence_path).ok()?;
            let envelope: super::VerificationEvidenceEnvelope =
                serde_json::from_value(previous.clone()).ok()?;
            if envelope.runtime_version != runtime_version
                || envelope.runtime_digest != *runtime_digest
                || envelope.contract_digest.as_ref() != Some(&current_contract_digest)
                || envelope.repository_snapshot_digest == snapshot_digest(snapshot).ok()?
                || envelope.capture_mode != VerificationCaptureMode::FullCapture
            {
                return Some(false);
            }
            let old_policy = super::new_task_outcome_projection_policy(
                &expected_repository_id,
                work_item_id,
                current_contract_digest.clone(),
                envelope.repository_snapshot_digest.clone(),
                runtime_version,
                runtime_digest.clone(),
            );
            if summary.get("taskOutcomeProjectionPolicy")?
                != &serde_json::to_value(old_policy).ok()?
            {
                return Some(false);
            }
            Some(
                super::verification_evidence_state_from_value_with_predecessor(
                    &root,
                    &contract,
                    snapshot,
                    false,
                    current_runtime,
                    previous,
                    super::VerificationEvidenceContext::SourcePredecessor,
                )
                .ok()?
                    == EvidenceState::Complete,
            )
        })()
        .unwrap_or(false)
    } else {
        false
    };
    let retention_policy = read_evidence_retention_policy(&root, work_item_id)?;
    let (stored_receipt, capture_mode) = match retention_policy
        .as_ref()
        .map(|policy| &policy.retention.persistence)
    {
        Some(EvidencePersistence::NoPersistence) => {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/evidence")
                    .join(format!("{work_item_id}.retention.json")),
                message:
                    "no_persistence cannot produce completion evidence; use an external evidence owner or change the policy".into(),
            });
        }
        Some(EvidencePersistence::DigestOnly) => (None, VerificationCaptureMode::DigestOnly),
        Some(EvidencePersistence::RedactedCapture) => (
            Some(redact_verification_receipt(
                typed_receipt.as_ref().unwrap_or(receipt),
            )),
            VerificationCaptureMode::RedactedCapture,
        ),
        Some(EvidencePersistence::FullCapture) | None => (
            Some(typed_receipt.clone().unwrap_or_else(|| receipt.clone())),
            if typed_receipt.is_some() {
                VerificationCaptureMode::FullCapture
            } else {
                VerificationCaptureMode::LegacyUntyped
            },
        ),
    };
    let receipt_digest = cockpit_protocol::digest_json(stored_receipt.as_ref().unwrap_or(receipt))
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?;
    let mut evidence = serde_json::json!({
        "protocolVersion": 1,
        "evidenceSchemaVersion": 2,
        "workItemId": work_item_id,
        "repositoryId": expected_repository_id,
        "runtimeVersion": runtime_version,
        "runtimeDigest": runtime_digest,
        "contractDigest": current_contract_digest,
        "repositorySnapshotDigest": snapshot_digest(snapshot)?,
        "passed": true,
        "receiptDigest": receipt_digest,
        "captureMode": serde_json::to_value(&capture_mode).expect("capture mode serializes"),
        "createdAt": now(),
    });
    if let Some(receipt) = stored_receipt {
        evidence["receipt"] = receipt;
    }
    if let Some(host) = super::verification_admission::verification_admission_host()
        && let Some(attempt) = attempt
        && capture_mode == VerificationCaptureMode::FullCapture
        && super::effective_resource_context(&root, work_item_id, &contract)?.is_some_and(
            |context| context.provider == cockpit_protocol::gitlab_finalization::PROVIDER,
        )
    {
        let signed_attempt =
            super::verification_admission::load_recorded_attempt(&root, work_item_id, attempt)?;
        let attempt_id =
            super::verification_admission::exact_attempt(&root, &evidence, &signed_attempt)?;
        if prior_evidence_present
            && read_json(&evidence_path)?["verificationAdmission"]["binding"]["attemptId"].as_str()
                == Some(attempt_id.as_str())
        {
            return Err(ObserverError::State {
                path: evidence_path,
                message: "verification admission attempt already recorded; existing evidence can be rechecked".into(),
            });
        }
        super::verification_admission::attest(
            &root,
            host.as_ref(),
            &mut evidence,
            attempt_id,
            caller,
            &snapshot.changed_paths,
        )?;
    }
    if let Some(policy) = retention_policy {
        evidence["retention"] =
            serde_json::to_value(policy).map_err(|error| ObserverError::State {
                path: root.join(".ai/evidence"),
                message: error.to_string(),
            })?;
    }
    let active = root.join(".ai/work-items/active");
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let events_path = active.join(format!("{work_item_id}.events.jsonl"));
    let ordinary_evidence = super::custom_required_evidence_classes(&contract).is_empty();
    let recoverable = current_runtime.is_some()
        && ordinary_evidence
        && capture_mode == VerificationCaptureMode::FullCapture
        && evidence.get("retention").is_none();
    #[cfg(test)]
    let recoverable = recoverable && !LEGACY_PUBLICATION_FIXTURE.get();
    let mut transaction = VerificationRecordTransaction::capture(
        &lifecycle,
        recoverable,
        &[
            evidence_path.clone(),
            summary_path.clone(),
            outcome_path,
            report_path,
            markdown_path,
            events_path,
        ],
    )?;
    let mut stable_repeat = false;
    let mut exact_replay = false;
    if let Some(runtime) = current_runtime
        && ordinary_evidence
        && capture_mode == VerificationCaptureMode::FullCapture
        && evidence.get("retention").is_none()
        && summary["state"] == "checkpointed"
        && !recovery_retry_pending
        && !contract_amendment_pending
        && let Some(bytes) = transaction.original(&evidence_path)
        && super::verification_evidence_state_from_bytes(
            &root,
            &contract,
            snapshot,
            false,
            Some(runtime),
            bytes,
        )? == EvidenceState::Complete
        && let Ok(mut previous) = serde_json::from_slice::<serde_json::Value>(bytes)
        && previous["captureMode"] == evidence["captureMode"]
        && previous.get("retention").is_none()
    {
        stable_repeat = true;
        let issued_at = previous["createdAt"].take();
        previous["createdAt"] = evidence["createdAt"].clone();
        if previous == evidence {
            evidence["createdAt"] = issued_at;
            exact_replay = true;
        }
    }
    let defer_publication = stable_repeat || (!prior_evidence_present && ordinary_evidence);
    let result = (|| -> Result<serde_json::Value, ObserverError> {
        if !defer_publication {
            transaction.publish_evidence(&evidence_path, &evidence)?;
        }

        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        let contract = read_contract(&contract_path)?;
        let git =
            cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
        let refreshed_snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        let raw_decision = super::governance_decision_with_verification_source(
            &root,
            &contract,
            &refreshed_snapshot,
            current_runtime,
            None,
            super::VerificationEvidenceSource::Candidate(&evidence),
        )?;
        let decision =
            apply_preflight_review_evidence(&root, &contract, raw_decision.clone(), false)?;
        let reconcile_blocked_outcome = recovery_retry_pending
            || contract_amendment_pending
            || (!prior_evidence_present && decision.state != DecisionState::Red);
        let decision_value =
            serde_json::to_value(&raw_decision).map_err(|error| ObserverError::State {
                path: contract_path.clone(),
                message: error.to_string(),
            })?;
        let mut summary: serde_json::Value = read_json(&summary_path)?;
        summary["changedPaths"] = serde_json::json!(snapshot.changed_paths);
        let observed = snapshot.head.as_deref().and_then(|head| {
            if refreshed_snapshot.head.as_deref() != Some(head)
                || !git
                    .is_ancestor_bounded(&contract.base_revision, head, 1024)
                    .ok()?
            {
                return None;
            }
            let comparison = git
                .source_snapshot_against_bounded(&contract.base_revision, 4 * 1024 * 1024)
                .ok()?;
            if comparison.head.as_deref() != Some(head) {
                return None;
            }
            let paths = comparison
                .changed_paths
                .iter()
                .map(String::as_str)
                .filter(|path| {
                    !path.is_empty()
                        && *path != ".ai"
                        && !path.starts_with(".ai/")
                        && !path.chars().any(char::is_control)
                })
                .collect::<std::collections::BTreeSet<_>>();
            Some(paths.into_iter().map(str::to_owned).collect::<Vec<_>>())
        });
        if let Some(observed) = observed {
            summary["verifiedSourceChangedPaths"] = serde_json::json!(observed);
        } else {
            summary
                .as_object_mut()
                .expect("Work Item Summary is an object")
                .remove("verifiedSourceChangedPaths");
        }
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("verificationInvalidatedByContractAmendment");
        let verification_entries = summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .entry("verification")
            .or_insert_with(|| serde_json::json!([]));
        let verification_entries =
            verification_entries
                .as_array_mut()
                .ok_or_else(|| ObserverError::State {
                    path: summary_path.clone(),
                    message: "Summary.verification must be an array".into(),
                })?;
        if let Some(results) = receipt.get("results").and_then(serde_json::Value::as_array) {
            for result in results {
                let Some(node_id) = result.get("nodeId").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                let value = serde_json::json!({
                    "check": node_id,
                    "result": if result.get("passed") == Some(&serde_json::Value::Bool(true)) {
                        "passed"
                    } else {
                        "failed"
                    },
                });
                verification_entries.retain(|item| {
                    item.get("check").and_then(serde_json::Value::as_str) != Some(node_id)
                });
                verification_entries.push(value);
            }
        }
        summary["preflightState"] = decision_state_name(decision.state.clone()).into();
        summary["preflightDecisionDigest"] = cockpit_protocol::digest_json(&decision_value)
            .map_err(|error| ObserverError::State {
                path: contract_path.clone(),
                message: error.to_string(),
            })?
            .to_string()
            .into();
        summary["preflightRepositorySnapshotDigest"] =
            snapshot_digest(&refreshed_snapshot)?.to_string().into();
        summary["preflightContractDigest"] = contract_digest(&contract_path)?.to_string().into();
        if reconcile_blocked_outcome {
            if recovery_retry_pending {
                let decision_path = summary["recoveryRetryDecisionPath"]
                    .as_str()
                    .filter(|value| !value.trim().is_empty())
                    .ok_or_else(|| ObserverError::State {
                        path: summary_path.clone(),
                        message: "pending retry is missing its exact decision path".into(),
                    })?;
                let decision_digest = summary["recoveryRetryDecisionDigest"]
                    .as_str()
                    .filter(|value| valid_sha256_digest(value))
                    .ok_or_else(|| ObserverError::State {
                        path: summary_path.clone(),
                        message: "pending retry is missing its exact decision digest".into(),
                    })?;
                let verification_evidence_digest = cockpit_protocol::digest_json(&evidence)
                    .map_err(|error| ObserverError::State {
                        path: evidence_path.clone(),
                        message: error.to_string(),
                    })?;
                summary["recoveryRetryConsumed"] = serde_json::json!({
                    "schemaVersion": 1,
                    "decisionPath": decision_path,
                    "decisionDigest": decision_digest,
                    "contractDigest": contract_digest(&contract_path)?.to_string(),
                    "verificationEvidenceDigest": verification_evidence_digest.to_string(),
                    "repositorySnapshotDigest": evidence["repositorySnapshotDigest"],
                    "runtimeVersion": evidence["runtimeVersion"],
                    "runtimeDigest": evidence["runtimeDigest"],
                    "consumedAt": now(),
                });
            }
            let summary_object = summary
                .as_object_mut()
                .expect("Work Item Summary is an object");
            summary_object.remove("recoveryRetryCommit");
            summary_object.remove("recoveryRetryPending");
            summary_object.remove("recoveryRetryDecisionPath");
            summary_object.remove("recoveryRetryDecisionDigest");
            summary_object.remove("recoveryRetryContractDigest");
            summary["verificationRecoveryReconciled"] = cockpit_protocol::digest_json(&evidence)
                .map_err(|error| ObserverError::State {
                    path: summary_path.clone(),
                    message: error.to_string(),
                })?
                .to_string()
                .into();
        }
        summary["checkpointContractDigest"] = contract_digest(&contract_path)?.to_string().into();
        summary["checkpointRepositorySnapshotDigest"] =
            snapshot_digest(&refreshed_snapshot)?.to_string().into();
        let projection_policy = super::new_task_outcome_projection_policy(
            &expected_repository_id,
            work_item_id,
            current_contract_digest.clone(),
            snapshot_digest(snapshot)?,
            runtime_version,
            runtime_digest.clone(),
        );
        if let Some(existing) = summary.get("taskOutcomeProjectionPolicy") {
            let existing: cockpit_protocol::TaskOutcomeProjectionPolicy =
                serde_json::from_value(existing.clone()).map_err(|error| ObserverError::State {
                    path: summary_path.clone(),
                    message: format!("existing Task Outcome projection policy is invalid: {error}"),
                })?;
            if existing != projection_policy {
                let source_or_contract_changed = existing.source_snapshot_digest
                    != projection_policy.source_snapshot_digest
                    || existing.contract_digest != projection_policy.contract_digest;
                if source_or_contract_changed
                    && summary["state"] == "finish_ready"
                    && prior_evidence_present
                    && !recovery_retry_pending
                    && !contract_amendment_pending
                {
                    return Err(ObserverError::State {
                        path: summary_path.clone(),
                        message: "source or Contract change after finish requires the native retry, current preflight, replacement verification, and explicit finish lifecycle".into(),
                    });
                }
                if !recovery_retry_pending
                    && !contract_amendment_pending
                    && !same_version_runtime_transition
                    && !checkpointed_source_transition
                {
                    return Err(ObserverError::State {
                        path: summary_path.clone(),
                        message: "Task Outcome projection policy changed outside the native retry or Contract-amendment path".into(),
                    });
                }
            }
        }
        summary["taskOutcomeProjectionPolicy"] =
            serde_json::to_value(&projection_policy).map_err(|error| ObserverError::State {
                path: summary_path.clone(),
                message: error.to_string(),
            })?;
        if reconcile_blocked_outcome && let Some(facts) = summary["lifecycleFacts"].as_object_mut()
        {
            facts.remove("taskOutcomeProjectionFinishBinding");
        }
        summary["preflightAt"] = now().into();
        #[cfg(test)]
        if let Some(inspect) = BEFORE_VERIFICATION_PUBLICATION.take() {
            inspect(&evidence_path, &decision);
        }
        #[cfg(test)]
        publication_test_point(PublicationPoint::Prepared);
        if stable_repeat {
            use super::lifecycle_lock_guard::VerificationFile;
            lifecycle.discard_verification_stages()?;
            let encode = |path: &Path, value: &serde_json::Value| {
                serde_json::to_vec_pretty(value).map_err(|error| ObserverError::State {
                    path: path.into(),
                    message: error.to_string(),
                })
            };
            let summary_bytes = encode(&summary_path, &summary)?;
            let single = if exact_replay {
                Some((VerificationFile::Summary, summary_bytes))
            } else if transaction.original(&summary_path) == Some(summary_bytes.as_slice()) {
                Some((
                    VerificationFile::Evidence,
                    encode(&evidence_path, &evidence)?,
                ))
            } else {
                None
            };
            if let Some((destination, bytes)) = single {
                lifecycle.publish_single_verification_file(destination, &bytes)?;
                #[cfg(test)]
                publication_test_point(PublicationPoint::FileCommitted);
                return Ok(evidence);
            }
        }
        if defer_publication {
            transaction.publish_evidence(&evidence_path, &evidence)?;
        }
        let generation = recoverable.then_some(&lifecycle);
        project_verification_json(generation, &summary_path, &summary)?;
        if summary["state"] == serde_json::json!("finish_ready") {
            refresh_active_outcome_verification_binding(
                generation,
                &root,
                work_item_id,
                &evidence,
                &snapshot_digest(&refreshed_snapshot)?,
            )?;
        } else if reconcile_blocked_outcome {
            refresh_active_outcome_after_recovery_verification(
                recoverable,
                &lifecycle,
                &root,
                work_item_id,
                current_runtime,
                &refreshed_snapshot,
                &snapshot_digest(&refreshed_snapshot)?,
            )?;
        }
        #[cfg(test)]
        publication_test_point(PublicationPoint::Projected);
        transaction.commit()?;
        #[cfg(test)]
        publication_test_point(PublicationPoint::Committed);
        Ok(evidence)
    })();
    match result {
        Ok(evidence) => Ok(evidence),
        Err(error) => match transaction.rollback() {
            Ok(()) => Err(error),
            Err(rollback_error) => Err(ObserverError::State {
                path: root.join(".ai/evidence"),
                message: format!(
                    "{error}; verification projection rollback failed: {rollback_error}"
                ),
            }),
        },
    }
}

fn refresh_active_outcome_verification_binding(
    generation: Option<&super::LifecycleLockGuard>,
    root: &Path,
    work_item_id: &str,
    evidence: &serde_json::Value,
    current_snapshot_digest: &Digest,
) -> Result<(), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let summary = read_json(&summary_path)?;
    let policy: cockpit_protocol::TaskOutcomeProjectionPolicy =
        serde_json::from_value(summary["taskOutcomeProjectionPolicy"].clone()).map_err(|error| {
            ObserverError::State {
                path: summary_path.clone(),
                message: format!(
                    "finish-ready verification refresh requires a valid Task Outcome projection policy: {error}"
                ),
            }
        })?;
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    if !is_regular_non_symlink(&outcome_path)? {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "finish-ready verification retry requires a regular Outcome".into(),
        });
    }
    let mut outcome = read_json(&outcome_path)?;
    if outcome["state"] != serde_json::json!("finish_ready")
        || outcome["verification"]["status"] != serde_json::json!("verified")
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "finish-ready verification retry requires a verified Outcome".into(),
        });
    }
    let finish_binding_value = &summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"];
    if finish_binding_value.is_null() {
        return Err(ObserverError::State {
            path: summary_path,
            message: "finish-ready verification refresh cannot synthesize a missing finish binding; use the native retry and explicit finish lifecycle".into(),
        });
    }
    let finish_binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding =
        serde_json::from_value(finish_binding_value.clone()).map_err(|error| {
            ObserverError::State {
                path: summary_path.clone(),
                message: format!(
                    "finish-ready verification refresh has an invalid finish binding: {error}"
                ),
            }
        })?;
    let policy_digest =
        cockpit_protocol::digest_json(&policy).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    if policy_digest != finish_binding.projection_policy_digest
        || policy.source_snapshot_digest != *current_snapshot_digest
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "a source-changing retry cannot refresh a frozen finish projection; use the native retry/re-finish lifecycle so the predecessor remains preserved".into(),
        });
    }
    outcome["evidenceDigest"] = cockpit_protocol::digest_json(evidence)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?
        .to_string()
        .into();

    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    if is_regular_non_symlink(&report_path)? {
        let report: TaskOutcomeReport =
            serde_json::from_value(read_json(&report_path)?).map_err(|error| {
                ObserverError::State {
                    path: report_path.clone(),
                    message: format!("invalid active Task Outcome report: {error}"),
                }
            })?;
        if report.work_item_id != work_item_id
            || report.bindings.repository_snapshot_digest.as_ref()
                != Some(&policy.source_snapshot_digest)
        {
            return Err(ObserverError::State {
                path: report_path,
                message: "frozen Task Outcome report identity or source snapshot differs from its projection policy".into(),
            });
        }
        let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
        let report_bytes =
            super::read_governance_bytes(&report_path).map_err(|source| ObserverError::Read {
                path: report_path.clone(),
                source,
            })?;
        let markdown_bytes =
            super::read_governance_bytes(&markdown_path).map_err(|source| ObserverError::Read {
                path: markdown_path.clone(),
                source,
            })?;
        if Digest::sha256_bytes(&report_bytes) != finish_binding.task_report_json_digest
            || Digest::sha256_bytes(&markdown_bytes) != finish_binding.task_report_markdown_digest
        {
            return Err(ObserverError::State {
                path: report_path,
                message: "frozen Task Outcome bytes do not match their finish binding".into(),
            });
        }
    }
    project_verification_json(generation, &outcome_path, &outcome)
}

const MAX_RECOVERY_UNKNOWN_ITEMS: usize = 8;
const MAX_RECOVERY_UNKNOWN_ENTRY_BYTES: usize = 96;
const MAX_RECOVERY_UNKNOWN_DIAGNOSTIC_BYTES: usize = 1024;
const MAX_RECOVERY_PROJECTION_MESSAGE_BYTES: usize = 2048;
const MAX_VERIFICATION_ATTEMPT_DIAGNOSTIC_BYTES: usize = 1024;

fn truncate_diagnostic_text(mut value: String, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value;
    }
    let ellipsis = "…";
    let mut end = max_bytes.saturating_sub(ellipsis.len());
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value.truncate(end);
    value.push_str(ellipsis);
    value
}

fn bounded_recovery_unknowns(unknowns: &[String]) -> String {
    let rendered = unknowns
        .iter()
        .take(MAX_RECOVERY_UNKNOWN_ITEMS)
        .map(|unknown| {
            truncate_diagnostic_text(format!("{unknown:?}"), MAX_RECOVERY_UNKNOWN_ENTRY_BYTES)
        })
        .collect::<Vec<_>>();
    let omitted = unknowns.len().saturating_sub(rendered.len());
    let suffix = if omitted == 0 {
        String::new()
    } else {
        format!(" (+{omitted} omitted)")
    };
    truncate_diagnostic_text(
        format!("[{}]{suffix}", rendered.join(", ")),
        MAX_RECOVERY_UNKNOWN_DIAGNOSTIC_BYTES,
    )
}

fn bounded_recovery_projection_message(message: String) -> String {
    truncate_diagnostic_text(message, MAX_RECOVERY_PROJECTION_MESSAGE_BYTES)
}

fn recovery_projection_rejection(
    evidence_path: PathBuf,
    outcome: &OutcomeV2,
    evidence: &serde_json::Value,
    snapshot_digest: &Digest,
) -> Option<ObserverError> {
    if outcome.state == OutcomeState::Verified
        && outcome.decision_state == Some(DecisionState::Green)
    {
        return None;
    }

    let bounded_unknowns = bounded_recovery_unknowns(&outcome.unknowns);
    let bounded_evidence_field = |name: &str| {
        evidence[name]
            .as_str()
            .filter(|value| value.len() <= 128)
            .unwrap_or("<missing-or-invalid>")
    };
    Some(ObserverError::State {
        path: evidence_path,
        message: bounded_recovery_projection_message(format!(
            "fresh recovery verification did not produce a green Outcome projection (state={:?}, decision_state={:?}, unknowns={}, current_snapshot={}, evidence_snapshot={}, evidence_contract={}, evidence_runtime={})",
            outcome.state,
            outcome.decision_state,
            bounded_unknowns,
            snapshot_digest,
            bounded_evidence_field("repositorySnapshotDigest"),
            bounded_evidence_field("contractDigest"),
            bounded_evidence_field("runtimeDigest"),
        )),
    })
}

fn refresh_active_outcome_after_recovery_verification(
    recoverable: bool,
    guard: &super::LifecycleLockGuard,
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot: &RepositorySnapshot,
    snapshot_digest: &Digest,
) -> Result<(), ObserverError> {
    guard.require_subject(root, work_item_id)?;
    let active = root.join(".ai/work-items/active");
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    if fs::symlink_metadata(&outcome_path).is_err() {
        return Ok(());
    }
    if !is_regular_non_symlink(&outcome_path)? {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "recovery verification requires a regular active Outcome".into(),
        });
    }
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence = read_json(&evidence_path)?;
    let outcome = super::outcome_v2_in_view(
        root,
        work_item_id,
        current_runtime,
        Some((snapshot, snapshot_digest)),
    )?;
    if let Some(error) =
        recovery_projection_rejection(evidence_path.clone(), &outcome, &evidence, snapshot_digest)
    {
        return Err(error);
    }
    let task_report = outcome
        .task_outcome_report
        .as_ref()
        .ok_or_else(|| ObserverError::State {
            path: outcome_path.clone(),
            message: "green recovery Outcome is missing its task report".into(),
        })?;
    let (task_report_digest, task_report_markdown_digest) =
        super::write_task_outcome_artifacts_with(
            root,
            work_item_id,
            task_report,
            true,
            recoverable.then_some(guard),
        )?;
    let mut value = serde_json::to_value(outcome).map_err(|error| ObserverError::State {
        path: outcome_path.clone(),
        message: error.to_string(),
    })?;
    value["protocolVersion"] = serde_json::json!(1);
    value["workItemId"] = serde_json::json!(work_item_id);
    value["state"] = serde_json::json!("checkpointed");
    value["verification"] = serde_json::json!({
        "status": "verified",
        "required": true,
        "evidencePath": format!(".ai/evidence/{work_item_id}.verification.json"),
    });
    value["evidenceDigest"] = cockpit_protocol::digest_json(&evidence)
        .map_err(|error| ObserverError::State {
            path: evidence_path,
            message: error.to_string(),
        })?
        .to_string()
        .into();
    value["taskReportDigest"] = task_report_digest.to_string().into();
    value["taskReportMarkdownDigest"] = task_report_markdown_digest.to_string().into();
    project_verification_json(recoverable.then_some(guard), &outcome_path, &value)
}

fn bind_typed_verification_receipt(
    receipt: &serde_json::Value,
    work_item_id: &str,
    repository_id: &str,
    runtime_version: &str,
    runtime_digest: &Digest,
) -> Result<Option<serde_json::Value>, ObserverError> {
    let Some(object) = receipt.as_object() else {
        return Ok(None);
    };
    if object.get("passed") != Some(&serde_json::Value::Bool(true)) {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/evidence"),
            message: "failed verification cannot be recorded as completion evidence".into(),
        });
    }
    let mut bound = receipt.clone();
    let Some(bound_object) = bound.as_object_mut() else {
        return Ok(None);
    };
    bound_object.remove("runtimeVersion");
    bound_object.remove("runtimeDigest");
    for (key, expected) in [
        ("workItemId", serde_json::Value::String(work_item_id.into())),
        (
            "repositoryId",
            serde_json::Value::String(repository_id.into()),
        ),
        (
            "runtimeVersion",
            serde_json::Value::String(runtime_version.into()),
        ),
        (
            "runtimeDigest",
            serde_json::Value::String(runtime_digest.to_string()),
        ),
    ] {
        if let Some(existing) = bound_object.get(key)
            && existing != &expected
        {
            return Err(ObserverError::State {
                path: PathBuf::from(".ai/evidence"),
                message: format!("verification receipt {key} does not match its binding"),
            });
        }
        bound_object.insert(key.into(), expected);
    }
    let typed: cockpit_verification::VerificationReceipt =
        match serde_json::from_value(bound.clone()) {
            Ok(value) => value,
            Err(_) => return Ok(None),
        };
    if !typed.passed
        || typed.work_item_id.as_deref() != Some(work_item_id)
        || typed.repository_id.as_deref() != Some(repository_id)
        || typed.runtime_version.as_deref() != Some(runtime_version)
        || typed.runtime_digest.as_deref() != Some(runtime_digest.to_string().as_str())
    {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/evidence"),
            message: "typed verification receipt has missing or mismatched identity".into(),
        });
    }
    Ok(Some(bound))
}

fn redact_verification_receipt(receipt: &serde_json::Value) -> serde_json::Value {
    match receipt {
        serde_json::Value::Object(map) => {
            let mut redacted = serde_json::Map::new();
            for (key, value) in map {
                let lowered = key.to_ascii_lowercase();
                if matches!(lowered.as_str(), "output" | "stdout" | "stderr" | "command")
                    || lowered.contains("log")
                {
                    redacted.insert(key.clone(), serde_json::Value::String("[redacted]".into()));
                } else {
                    redacted.insert(key.clone(), redact_verification_receipt(value));
                }
            }
            serde_json::Value::Object(redacted)
        }
        serde_json::Value::Array(values) => {
            serde_json::Value::Array(values.iter().map(redact_verification_receipt).collect())
        }
        other => other.clone(),
    }
}

#[cfg(test)]
mod recovery_retry_consumption_tests {
    use super::*;
    use crate::{
        RepositoryVerificationPolicy, finish_work_item_with_runtime, outcome_v2_with_runtime,
        require_verification_preconditions, run_repository_verification,
        work_item_status_snapshot_with_runtime,
    };
    use std::process::Command;

    #[test]
    fn mixed_cleanup_unknown_records_preserve_observed_command_results() {
        let clean_exit = serde_json::json!({
            "spawned": true,
            "timedOut": false,
            "exitCode": 0,
            "terminationSignal": null
        });
        let uncertain_exit = serde_json::json!({
            "spawned": true,
            "timedOut": false,
            "exitCode": 0,
            "terminationSignal": null,
            "commandResult": "succeeded",
            "cleanupUncertainty": {"phase": "mac_descendant_boundary"}
        });
        assert_eq!(
            summarize_cleanup_unknown_command_results(&[
                clean_exit.clone(),
                uncertain_exit.clone(),
            ]),
            Some("succeeded")
        );

        let failed = serde_json::json!({
            "spawned": true,
            "timedOut": false,
            "exitCode": 7,
            "terminationSignal": null
        });
        assert_eq!(
            summarize_cleanup_unknown_command_results(&[failed, uncertain_exit.clone()]),
            Some("failed")
        );

        let timed_out = serde_json::json!({
            "spawned": true,
            "timedOut": true,
            "exitCode": null,
            "terminationSignal": null
        });
        assert_eq!(
            summarize_cleanup_unknown_command_results(&[timed_out, uncertain_exit.clone()]),
            Some("unknown")
        );

        let mut contradictory = uncertain_exit;
        contradictory["commandResult"] = serde_json::json!("failed");
        assert_eq!(
            summarize_cleanup_unknown_command_results(&[clean_exit.clone(), contradictory]),
            None
        );
        assert_eq!(
            summarize_cleanup_unknown_command_results(&[clean_exit]),
            None
        );
    }

    #[test]
    fn explicit_supersession_overrides_tied_attempt_digest_order() {
        let execution_id = format!("sha256:{}", "f".repeat(64));
        let rejection_id = format!("sha256:{}", "0".repeat(64));
        let projection = |state: &str, attempt_id: &str| CurrentVerificationAttemptProjection {
            state: state.into(),
            attempt_id: attempt_id.into(),
            path: ".ai/evidence/attempt.json".into(),
            command_result: None,
            diagnostic_code: None,
            diagnostic_message: None,
            snapshot_digest: "sha256:snapshot".into(),
        };

        let selected = select_current_verification_attempt_projection(vec![
            (
                "2026-09-27T00:00:00Z".into(),
                None,
                projection("execution_completed", &execution_id),
            ),
            (
                "2026-09-27T00:00:00Z".into(),
                Some(execution_id),
                projection("formal_receipt_rejected", &rejection_id),
            ),
        ]);
        let Some(selected) = selected else {
            panic!("an unsuperseded rejection must remain the current attempt");
        };

        assert_eq!(selected.state, "formal_receipt_rejected");
        assert_eq!(selected.attempt_id, rejection_id);
    }

    #[test]
    fn recovery_rejection_diagnostics_are_bounded() {
        let unknowns = (0..100)
            .map(|index| format!("untrusted-{index}-{}", "x".repeat(2048)))
            .collect::<Vec<_>>();
        let rendered_unknowns = bounded_recovery_unknowns(&unknowns);
        assert!(
            rendered_unknowns.len() <= MAX_RECOVERY_UNKNOWN_DIAGNOSTIC_BYTES,
            "unknown list must have a strict byte bound: {} bytes",
            rendered_unknowns.len()
        );
        assert!(
            rendered_unknowns.contains("+92 omitted"),
            "truncation must report omitted unknowns: {rendered_unknowns}"
        );
        let rendered_message = bounded_recovery_projection_message("x".repeat(10_000));
        assert!(
            rendered_message.len() <= MAX_RECOVERY_PROJECTION_MESSAGE_BYTES,
            "the final recovery diagnostic must have a strict byte bound"
        );
    }

    #[test]
    fn recovery_rejection_diagnostics_are_bounded_for_rejected_projection() {
        let unknowns = (0..100)
            .map(|index| format!("untrusted-{index}-{}", "x".repeat(2048)))
            .collect::<Vec<_>>();
        let outcome = OutcomeV2 {
            schema_version: 2,
            repository_id: "repository".into(),
            work_item_id: "WI-RECOVERY-DIAGNOSTIC".into(),
            state: OutcomeState::NotReady,
            decision_state: Some(DecisionState::Yellow),
            summary: "verification is not current".into(),
            acceptance_results: Vec::new(),
            unknowns,
            evidence_refs: Vec::new(),
            human_benefit_report: cockpit_protocol::HumanBenefitReport {
                state: OutcomeState::Unknown,
                user_visible_changes: Vec::new(),
                affected_users: Vec::new(),
                unknowns: Vec::new(),
                evidence_refs: Vec::new(),
            },
            task_outcome_report: None,
            failed_gate: None,
            recovery_condition: None,
            recovery_decision: None,
            historical_status: None,
            governance_reasons: Vec::new(),
            finalization: None,
        };
        let evidence = serde_json::json!({
            "repositorySnapshotDigest": "sha256:current",
            "contractDigest": "sha256:contract",
            "runtimeDigest": "sha256:runtime"
        });
        let snapshot_digest = Digest::sha256_bytes(b"current snapshot");

        let error = recovery_projection_rejection(
            PathBuf::from(".ai/evidence/WI-RECOVERY-DIAGNOSTIC.verification.json"),
            &outcome,
            &evidence,
            &snapshot_digest,
        )
        .expect("a non-green recovery projection must be rejected");
        let ObserverError::State { message, .. } = error else {
            panic!("rejected projection must preserve its structured state error");
        };
        assert!(
            message.len() <= MAX_RECOVERY_PROJECTION_MESSAGE_BYTES,
            "the composed rejected-projection diagnostic must be bounded: {} bytes",
            message.len()
        );
        assert!(
            message.contains("+92 omitted"),
            "the composed diagnostic must report omitted unknowns: {message}"
        );
        assert!(
            !message.contains(&"x".repeat(128)),
            "the composed diagnostic must truncate each untrusted unknown entry"
        );
    }

    fn repository() -> tempfile::TempDir {
        let directory = tempfile::tempdir().expect("repository tempdir");
        let output = Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .output()
            .expect("git init");
        assert!(
            output.status.success(),
            "git init failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    "fixture baseline",
                ])
                .current_dir(directory.path())
                .status()
                .expect("git commit baseline")
                .success()
        );
        attach(directory.path()).expect("attach repository");
        directory
    }

    #[test]
    fn retry_accepts_partial_unbound_projection_but_rejects_partial_bound_finish() {
        let directory = tempfile::tempdir().expect("fixture directory");
        let root = directory.path();
        let active = root.join(".ai/work-items/active");
        std::fs::create_dir_all(&active).expect("active directory");
        let work_item_id = "WI-PARTIAL-RETRY-PROJECTION";
        let report_path = active.join(format!("{work_item_id}.task-report.json"));
        std::fs::write(&report_path, br#"{"schemaVersion":1}"#).expect("partial report");
        let mut unbound_summary = serde_json::json!({
            "state": "checkpointed",
            "lifecycleFacts": {}
        });

        super::preserve_task_outcome_projection_predecessor(
            root,
            work_item_id,
            &mut unbound_summary,
        )
        .expect("an unbound checkpointed projection is provisional and replaceable");
        assert!(unbound_summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"].is_null());

        let mut bound_summary = serde_json::json!({
            "state": "checkpointed",
            "lifecycleFacts": {
                "taskOutcomeProjectionFinishBinding": {"schemaVersion": 1}
            }
        });
        let error = super::preserve_task_outcome_projection_predecessor(
            root,
            work_item_id,
            &mut bound_summary,
        )
        .expect_err("a finish-bound projection with missing artifacts is damaged");
        assert!(
            error
                .to_string()
                .contains("incomplete predecessor Task Outcome projection"),
            "bound partial projection must remain an explicit failure: {error}"
        );
    }

    fn publication_runtime() -> RuntimeContext {
        RuntimeContext {
            runtime_version: "test-runtime".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"publication-fixture"),
        }
    }

    fn prepare_publication(root: &Path, id: &str, runtime: &RuntimeContext) {
        start_work_item_with_options(
            root,
            id,
            "verify a local command",
            "record its result",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["local command succeeds".into()],
                required_evidence_classes: vec!["verification".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start");
        let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
        preflight_work_item_with_runtime(root, &contract, runtime).expect("preflight");
        checkpoint_work_item(root, id).expect("checkpoint");
    }

    fn publication_receipt(
        root: &Path,
        id: &str,
        runtime: &RuntimeContext,
    ) -> (serde_json::Value, RepositorySnapshot) {
        let run = run_repository_verification(
            root,
            &RepositoryVerificationRequest {
                node_id: "local-status".into(),
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                scope: vec!["src/**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: Some(id.into()),
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .expect("verify");
        let mut receipt = serde_json::to_value(&run.receipt).expect("receipt");
        receipt["runtimeVersion"] = runtime.runtime_version.clone().into();
        receipt["runtimeDigest"] = runtime.runtime_digest.to_string().into();
        (receipt, run.final_snapshot)
    }

    #[test]
    fn first_verification_decides_before_publishing_its_receipt() {
        let directory = repository();
        let root = directory.path();
        let id = "WI-FIRST-PUBLICATION";
        let runtime = publication_runtime();
        prepare_publication(root, id, &runtime);
        let (receipt, snapshot) = publication_receipt(root, id, &runtime);
        BEFORE_VERIFICATION_PUBLICATION.set(Some(|path, decision| {
            assert!(!path.try_exists().expect("evidence path"));
            assert_eq!(decision.state, DecisionState::Green, "{decision:?}");
        }));
        let evidence = record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot)
            .expect("record");
        assert!(BEFORE_VERIFICATION_PUBLICATION.take().is_none());
        let path = root.join(format!(".ai/evidence/{id}.verification.json"));
        assert_eq!(read_json(&path).expect("committed evidence"), evidence);
    }

    #[cfg(target_os = "linux")]
    fn publication_dependencies(
        root: &Path,
        provider: &str,
        runtime: &RuntimeContext,
    ) -> crate::CoordinationStore {
        use cockpit_protocol::{
            CollaborationDeclaration, ConsumedOutcome, OutcomeStage, ProvidedOutcome,
            RuntimeCapabilityBinding, WorktreeRegistration,
        };
        let consumer = "WI-PUBLICATION-CONSUMER";
        start_work_item_with_options(
            root,
            consumer,
            "consume a local result",
            "observe the provider",
            &["docs/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let git = cockpit_git::GitRepository::discover(root).unwrap();
        let topology = git.topology().unwrap();
        let head = topology.head.unwrap();
        let binding = RuntimeCapabilityBinding {
            schema_version: 1,
            runtime_version: runtime.runtime_version.clone(),
            runtime_digest: runtime.runtime_digest.clone(),
            capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
        };
        let store = crate::CoordinationStore::open(&git, binding.clone()).unwrap();
        let provided = ProvidedOutcome {
            outcome_id: "checked".into(),
            interface_contract: "result".into(),
            behavior_contract: "local check".into(),
            published_head: head.clone(),
            stage: OutcomeStage::ComposableHead,
            evidence_refs: vec![format!(".ai/evidence/{provider}.verification.json")],
        };
        let consumed = ConsumedOutcome {
            provider_work_item_id: provider.into(),
            outcome_id: "checked".into(),
            minimum_stage: OutcomeStage::ComposableHead,
            verification_required: true,
        };
        for (id, declaration) in [
            (
                provider,
                CollaborationDeclaration {
                    provided_outcomes: vec![provided],
                    ..Default::default()
                },
            ),
            (
                consumer,
                CollaborationDeclaration {
                    consumed_outcomes: vec![consumed],
                    ..Default::default()
                },
            ),
        ] {
            let document =
                read_json(&root.join(format!(".ai/work-items/active/{id}.contract.json"))).unwrap();
            store
                .register(WorktreeRegistration {
                    schema_version: 1,
                    repository_id: crate::repository_id(root),
                    work_item_id: id.into(),
                    contract_digest: cockpit_protocol::digest_json(&document).unwrap(),
                    worktree_path: topology.repository_root.to_str().unwrap().into(),
                    branch: topology.branch.clone().unwrap(),
                    head: head.clone(),
                    generation: 1,
                    declaration,
                    runtime: binding.clone(),
                    environment: None,
                })
                .unwrap();
        }
        store
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn process_exit_selects_only_committed_verification_outcomes() {
        const ID: &str = "WI-PUBLICATION-EXIT";
        const CHILD: &str = "COCKPIT_TEST_VERIFICATION_PUBLICATION_CUT";
        let runtime = publication_runtime();
        if let Some(cut) = std::env::var_os(CHILD) {
            let root = std::env::current_dir().unwrap();
            let runtime =
                if let Some(cli) = std::env::var_os("COCKPIT_TEST_PUBLICATION_INSPECT_CLI") {
                    let inspected = Command::new(cli)
                        .args(["inspect", "--repo", ".", "--json"])
                        .output()
                        .unwrap();
                    assert!(inspected.status.success());
                    serde_json::from_slice(&inspected.stdout).unwrap()
                } else {
                    runtime
                };
            let (receipt, snapshot) = publication_receipt(&root, ID, &runtime);
            let point = match cut.to_str().unwrap() {
                "prepared" => PublicationPoint::Prepared,
                "evidence" => {
                    LEGACY_PUBLICATION_FIXTURE.set(true);
                    PublicationPoint::Evidence
                }
                "before-fence" => PublicationPoint::BeforeFence,
                "after-fence" => PublicationPoint::AfterFence,
                "partial" => PublicationPoint::Evidence,
                "report" => PublicationPoint::Report,
                "projected" => PublicationPoint::Projected,
                "selected" => PublicationPoint::Selected,
                "committed" => PublicationPoint::Committed,
                _ => panic!("unknown cut"),
            };
            EXIT_AT_PUBLICATION.set(Some(point));
            record_verification_with_runtime(&root, ID, &receipt, &runtime, &snapshot).unwrap();
            panic!("record returned past the cut");
        }
        for cut in ["prepared", "evidence", "committed"] {
            let dir = repository();
            let root = dir.path();
            prepare_publication(root, ID, &runtime);
            let read = || crate::outcome_render_input_with_runtime(root, ID, &runtime);
            let before = read().expect("original Outcome");
            let summary = root.join(format!(".ai/work-items/active/{ID}.summary.json"));
            let original_summary = fs::read(&summary).unwrap();
            exit_record_process(root, cut);
            let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
            assert_eq!(evidence.try_exists().unwrap(), cut != "prepared");
            if cut != "committed" {
                assert_eq!(fs::read(&summary).unwrap(), original_summary);
            }
            let status = work_item_status_snapshot_with_runtime(root, ID, &runtime);
            let contract =
                read_contract(&root.join(format!(".ai/work-items/active/{ID}.contract.json")))
                    .unwrap();
            let snapshot = cockpit_git::GitRepository::discover(root)
                .unwrap()
                .snapshot()
                .unwrap();
            let decision = crate::governance_decision_for_contract_with_runtime(
                root, &contract, &snapshot, &runtime,
            );
            let direct_evidence = crate::evidence_state_for_contract_with_runtime(
                root, &contract, &snapshot, &runtime,
            );
            let index = crate::work_item_status_index_with_runtime(root, &runtime).unwrap();
            let entry = index
                .items
                .iter()
                .find(|item| item.work_item_id == ID)
                .unwrap();
            if cut == "evidence" {
                let code = "verification_publication_incomplete";
                eprintln!(
                    "status={:?}, governance={:?}, evidence={direct_evidence:?}",
                    status.as_ref().map(|s| &s.evidence_freshness.state),
                    decision.as_ref().map(|d| &d.state)
                );
                assert!(status.unwrap_err().to_string().contains(code));
                assert!(decision.unwrap_err().to_string().contains(code));
                assert!(direct_evidence.unwrap_err().to_string().contains(code));
                assert!(
                    entry.status.is_none() && entry.diagnostics.iter().any(|d| d.contains(code))
                );
            } else if cut == "committed" {
                assert_eq!(status.unwrap().evidence_freshness.state, "fresh");
                assert_eq!(entry.status.as_ref().unwrap().verification, "verified");
                assert_eq!(decision.unwrap().state, DecisionState::Green);
                assert_eq!(direct_evidence.unwrap(), EvidenceState::Complete);
            } else {
                assert_eq!(status.unwrap().evidence_freshness.state, "missing");
            }
            match cut {
                "prepared" => assert_eq!(read().unwrap().outcome, before.outcome),
                "evidence" => {
                    for error in [
                        read().unwrap_err(),
                        outcome_v2_with_runtime(root, ID, &runtime).unwrap_err(),
                    ] {
                        assert!(
                            error
                                .to_string()
                                .contains("verification_publication_incomplete"),
                            "{error}"
                        );
                    }
                    assert!(
                        matches!(acquire_lifecycle_lock(root, ID), Err(ObserverError::State { message, .. }) if message == "verification_publication_incomplete")
                    );
                }
                _ => {
                    let after = read().unwrap();
                    assert_ne!(before.outcome.state, after.outcome.state);
                    assert_eq!(
                        after.outcome.state,
                        cockpit_protocol::OutcomeState::Verified
                    );
                    assert_eq!(
                        read_json(&summary).unwrap()["verification"][0]["result"],
                        "passed"
                    );
                    assert!(after.assembly.is_some());
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn interrupted_first_verification_recovers_at_the_normal_entry() {
        let id = "WI-PUBLICATION-EXIT";
        let dir = repository();
        let root = dir.path();
        let runtime = publication_runtime();
        prepare_publication(root, id, &runtime);
        let before = crate::outcome_render_input_with_runtime(root, id, &runtime).unwrap();
        exit_record_process(root, "partial");
        let recovered = crate::outcome_render_input_with_runtime(root, id, &runtime).unwrap();
        assert_eq!(recovered.outcome, before.outcome);
        let (receipt, snapshot) = publication_receipt(root, id, &runtime);
        record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot).unwrap();
        assert_eq!(
            work_item_status_snapshot_with_runtime(root, id, &runtime)
                .unwrap()
                .verification,
            "verified"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn unfenced_verification_records_stay_out_of_git_inventory() {
        let id = "WI-PUBLICATION-EXIT";
        let runtime = publication_runtime();
        for cut in ["before-fence", "partial", "after-fence"] {
            let dir = repository();
            let root = dir.path();
            prepare_publication(root, id, &runtime);
            exit_record_process(root, cut);
            assert_eq!(
                root.join(format!(".ai/locks/{id}.verification-pending"))
                    .exists(),
                cut == "partial"
            );
            assert!(
                root.join(format!(
                    ".ai/evidence/.cockpit-transactions/.{id}.verification-previous"
                ))
                .is_file()
            );
            fs::write(root.join("ordinary-change.txt"), b"ordinary change").unwrap();
            let git = cockpit_git::GitRepository::discover(root).unwrap();
            for paths in [
                git.snapshot().unwrap().changed_paths,
                git.source_snapshot_bounded(1048576).unwrap().changed_paths,
            ] {
                assert!(paths.iter().any(|path| path == "ordinary-change.txt"));
                assert!(
                    !paths
                        .iter()
                        .any(|path| path.contains(".cockpit-transactions")
                            || path.ends_with(".verification-pending")
                            || path.contains(&format!(".{id}.verification-")))
                );
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn interrupted_report_set_selects_one_complete_generation() {
        let id = "WI-PUBLICATION-EXIT";
        let runtime = publication_runtime();
        for cut in [
            "report",
            "projected",
            "selected",
            "committed",
            "prepared",
            "partial",
        ] {
            let dir = repository();
            let root = dir.path();
            prepare_publication(root, id, &runtime);
            let (verified, snapshot) = publication_receipt(root, id, &runtime);
            record_verification_with_runtime(root, id, &verified, &runtime, &snapshot).unwrap();
            finish_work_item_with_runtime(root, id, &runtime).unwrap();
            let request = ordinary_retry_request(root, id, &runtime);
            record_recovery_decision(root, id, &request, &runtime).unwrap();
            let files = || {
                let active = root.join(".ai/work-items/active");
                [
                    root.join(format!(".ai/evidence/{id}.verification.json")),
                    active.join(format!("{id}.summary.json")),
                    active.join(format!("{id}.outcome.json")),
                    active.join(format!("{id}.task-report.json")),
                    active.join(format!("{id}.task-report.md")),
                ]
                .map(|path| fs::read(path).unwrap())
            };
            let old = files();
            exit_record_process(root, cut);
            let physical = files();
            let changed = physical
                .iter()
                .zip(&old)
                .map(|(a, b)| a != b)
                .collect::<Vec<_>>();
            eprintln!(
                "cut={cut} physical changes [evidence, summary, outcome, report, markdown]={changed:?}"
            );
            if cut == "report" {
                assert!(changed[0] && changed[1] && changed[3]);
                assert!(!changed[2] && !changed[4]);
            }
            let _ = crate::outcome_render_input_with_runtime(root, id, &runtime).unwrap();
            if matches!(cut, "selected" | "committed") {
                assert_eq!(files(), physical);
                assert!(changed.iter().all(|item| *item));
            } else {
                assert_eq!(files(), old);
                let (receipt, snapshot) = publication_receipt(root, id, &runtime);
                record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot).unwrap();
            }
            let status = work_item_status_snapshot_with_runtime(root, id, &runtime).unwrap();
            assert_eq!(status.verification, "verified");
            let image = files();
            let value = |i: usize| serde_json::from_slice::<serde_json::Value>(&image[i]).unwrap();
            assert_eq!(
                value(1)["recoveryRetryConsumed"]["decisionDigest"],
                serde_json::json!(cockpit_protocol::digest_json(&request).unwrap())
            );
            assert_eq!(
                value(2)["taskReportDigest"],
                serde_json::json!(Digest::sha256_bytes(&image[3]))
            );
            assert_eq!(
                value(2)["taskReportMarkdownDigest"],
                serde_json::json!(Digest::sha256_bytes(&image[4]))
            );
            assert_eq!(
                value(2)["evidenceDigest"],
                serde_json::json!(cockpit_protocol::digest_json(&value(0)).unwrap())
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exact_receipt_replay_recovers_after_process_exit() {
        use std::process::Stdio;
        const ID: &str = "WI-PUBLICATION-REPLAY";
        const CHILD: &str = "COCKPIT_TEST_EXACT_RECEIPT_CUT";
        let runtime = publication_runtime();
        if let Ok(cut) = std::env::var(CHILD) {
            let root = std::env::current_dir().unwrap();
            let receipt: serde_json::Value = serde_json::from_reader(std::io::stdin()).unwrap();
            let snapshot = cockpit_git::GitRepository::discover(&root)
                .unwrap()
                .snapshot()
                .unwrap();
            EXIT_AT_PUBLICATION.set(Some(match cut.as_str() {
                "prepared" => PublicationPoint::Prepared,
                "staged" => PublicationPoint::FileStaged,
                "committed" => PublicationPoint::FileCommitted,
                _ => panic!("unexpected cut"),
            }));
            record_verification_with_runtime(&root, ID, &receipt, &runtime, &snapshot).unwrap();
            panic!("process continued past publication");
        }
        for cut in ["prepared", "staged", "committed"] {
            let directory = repository();
            let root = directory.path();
            prepare_publication(root, ID, &runtime);
            let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
            let evidence =
                record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
            let active = root.join(".ai/work-items/active");
            let summary = active.join(format!("{ID}.summary.json"));
            let canonical = root.join(format!(".ai/evidence/{ID}.verification.json"));
            let old_files = || {
                let mut files = vec![Some(fs::read(&canonical).unwrap())];
                for suffix in [
                    "outcome.json",
                    "task-report.json",
                    "task-report.md",
                    "events.jsonl",
                ] {
                    let path = active.join(format!("{ID}.{suffix}"));
                    files.push(match fs::read(path) {
                        Ok(bytes) => Some(bytes),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                        Err(e) => panic!("{e}"),
                    });
                }
                files
            };
            let before = old_files();
            let old_summary = fs::read(&summary).unwrap();
            let observed_changes = cockpit_git::GitRepository::discover(root)
                .unwrap()
                .snapshot()
                .unwrap()
                .changed_paths;
            let old_time = read_json(&summary).unwrap()["preflightAt"]
                .as_str()
                .unwrap()
                .to_owned();
            while now() == old_time {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "lifecycle::recovery_retry_consumption_tests::exact_receipt_replay_recovers_after_process_exit"])
                .env(CHILD, cut).current_dir(root).stdin(Stdio::piped()).spawn().unwrap();
            serde_json::to_writer(child.stdin.take().unwrap(), &receipt).unwrap();
            assert_eq!(child.wait().unwrap().code(), Some(73));
            assert!(
                old_files() == before,
                "{cut}: canonical evidence or projections changed"
            );
            let current = fs::read(&summary).unwrap();
            assert_eq!(current == old_summary, cut != "committed");
            if cut == "committed" {
                let mut expected: serde_json::Value = serde_json::from_slice(&old_summary).unwrap();
                let published = read_json(&summary).unwrap();
                assert_ne!(published["preflightAt"], old_time);
                expected["preflightAt"] = published["preflightAt"].clone();
                expected["changedPaths"] = serde_json::json!(observed_changes);
                assert_eq!(published, expected);
            }
            let stage = active
                .join(".cockpit-transactions")
                .join(format!(".{ID}.summary.json.stage"));
            assert_eq!(stage.try_exists().unwrap(), cut == "staged");
            let status = work_item_status_snapshot_with_runtime(root, ID, &runtime).unwrap();
            assert_eq!(status.evidence_freshness.state, "fresh");
            assert_eq!(status.verification, "verified");
            let retried =
                record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
            assert_eq!(retried, evidence);
            assert!(!stage.try_exists().unwrap());
            assert_eq!(old_files(), before);
            let (fresh, next_snapshot) = publication_receipt(root, ID, &runtime);
            assert_ne!(receipt, fresh);
            let new = record_verification_with_runtime(root, ID, &fresh, &runtime, &next_snapshot)
                .unwrap();
            assert_eq!(read_json(&canonical).unwrap(), new);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn fresh_receipt_with_unchanged_summary_recovers_after_process_exit() {
        use std::process::Stdio;
        const ID: &str = "WI-PUBLICATION-FRESH";
        const CHILD: &str = "COCKPIT_TEST_FRESH_RECEIPT_CUT";
        let runtime = publication_runtime();
        if let Ok(cut) = std::env::var(CHILD) {
            let root = std::env::current_dir().unwrap();
            let input: serde_json::Value = serde_json::from_reader(std::io::stdin()).unwrap();
            let snapshot = cockpit_git::GitRepository::discover(&root)
                .unwrap()
                .snapshot()
                .unwrap();
            EXIT_AT_PUBLICATION.set(Some(match cut.as_str() {
                "staged" => PublicationPoint::FileStaged,
                "committed" => PublicationPoint::FileCommitted,
                _ => panic!("unexpected cut"),
            }));
            record_verification_with_runtime(&root, ID, &input, &runtime, &snapshot).unwrap();
            return;
        }
        for cut in ["staged", "committed"] {
            let mut observed = false;
            for _ in 0..3 {
                let directory = repository();
                let root = directory.path();
                prepare_publication(root, ID, &runtime);
                let (first, initial) = publication_receipt(root, ID, &runtime);
                let original =
                    record_verification_with_runtime(root, ID, &first, &runtime, &initial).unwrap();
                let (second, current) = publication_receipt(root, ID, &runtime);
                assert_ne!(first, second);
                let mut bound = second.clone();
                bound["workItemId"] = ID.into();
                let summary = root.join(format!(".ai/work-items/active/{ID}.summary.json"));
                let evidence = root.join(format!(".ai/evidence/{ID}.verification.json"));
                let stage = evidence
                    .parent()
                    .unwrap()
                    .join(".cockpit-transactions")
                    .join(format!(".{ID}.verification.json.stage"));
                while chrono::Utc::now().timestamp_subsec_millis() > 75 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                record_verification_with_runtime(root, ID, &first, &runtime, &current).unwrap();
                let previous = fs::read(&summary).unwrap();
                let primed = read_json(&summary).unwrap()["preflightAt"].clone();
                let mut child = Command::new(std::env::current_exe().unwrap())
                    .args(["--exact","lifecycle::recovery_retry_consumption_tests::fresh_receipt_with_unchanged_summary_recovers_after_process_exit"])
                    .env(CHILD,cut).current_dir(root).stdin(Stdio::piped()).spawn().unwrap();
                serde_json::to_writer(child.stdin.take().unwrap(), &second).unwrap();
                let code = child.wait().unwrap().code();
                if code == Some(0) && primed != now() {
                    continue;
                }
                assert_eq!(code, Some(73), "{cut}");
                assert_eq!(previous, fs::read(&summary).unwrap());
                assert_eq!(stage.try_exists().unwrap(), cut == "staged");
                let raw = read_json(&evidence).unwrap();
                if cut == "staged" {
                    assert_eq!(raw, original);
                } else {
                    assert_ne!(raw["receiptDigest"], original["receiptDigest"]);
                    assert_eq!(raw["receipt"], bound);
                }
                assert_eq!(
                    work_item_status_snapshot_with_runtime(root, ID, &runtime)
                        .unwrap()
                        .verification,
                    "verified"
                );
                let completed =
                    record_verification_with_runtime(root, ID, &second, &runtime, &current)
                        .unwrap();
                assert_eq!(completed["receipt"], bound);
                assert_eq!(completed, read_json(&evidence).unwrap());
                assert!(!stage.try_exists().unwrap());
                eprintln!(
                    "fresh verification {cut}: child=73, prior Summary bytes retained, normal retry recorded receipt"
                );
                observed = true;
                break;
            }
            assert!(
                observed,
                "{cut}: no single-file publication observed in three real clock windows"
            );
        }
    }

    #[cfg(target_os = "linux")]
    fn ordinary_retry_request(
        root: &Path,
        id: &str,
        runtime: &RuntimeContext,
    ) -> serde_json::Value {
        let active = root.join(".ai/work-items/active");
        let contract_path = active.join(format!("{id}.contract.json"));
        let summary_path = active.join(format!("{id}.summary.json"));
        let mut request = serde_json::json!({
            "schemaVersion":1,"decisionId":"work-item-recovery","decision":"retry","workItemId":id,
            "predecessorWorkItemId":id,"repositoryId":repository_id(root),
            "predecessorContractDigest":contract_digest(&contract_path).unwrap(),
            "predecessorSummaryDigest":cockpit_protocol::digest_json(&read_json(&summary_path).unwrap()).unwrap(),
            "runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest,
            "actor":"human:fixture","authoritySource":"repository-local","reason":"repeat ordinary local verification",
            "evidenceRefs":[],"policyRefs":[],"decidedAt":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),"resumeCondition":"ordinary command succeeds"
        });
        let outcome = active.join(format!("{id}.outcome.json"));
        if outcome.is_file() {
            request["predecessorOutcomeDigest"] = serde_json::json!(
                cockpit_protocol::digest_json(&read_json(&outcome).unwrap()).unwrap()
            );
        }
        let events = active.join(format!("{id}.events.jsonl"));
        if events.is_file() {
            request["predecessorEventsDigest"] =
                serde_json::json!(Digest::sha256_bytes(&fs::read(events).unwrap()));
        }
        request
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn retry_preparation_preserves_state_on_ordinary_precondition_changes() {
        const ID: &str = "WI-RETRY-PRECONDITION";
        let directory = repository();
        let root = directory.path();
        let runtime = publication_runtime();
        start_work_item_with_options(
            root,
            ID,
            "prepare ordinary retry",
            "retry local verification",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["local check succeeds".into()],
                ..Default::default()
            },
        )
        .unwrap();
        let active = root.join(".ai/work-items/active");
        let contract = active.join(format!("{ID}.contract.json"));
        let summary = active.join(format!("{ID}.summary.json"));
        preflight_work_item_with_runtime(root, &contract, &runtime).unwrap();
        let request = ordinary_retry_request(root, ID, &runtime);
        let before = fs::read(&summary).unwrap();
        let denied = record_recovery_decision(root, ID, &request, &runtime).unwrap_err();
        assert!(
            denied
                .to_string()
                .contains("retry recovery requires finish_ready state"),
            "{denied}"
        );
        assert_eq!(before, fs::read(&summary).unwrap());
        checkpoint_work_item(root, ID).unwrap();
        let checkpoint = fs::read(&summary).unwrap();
        let changed = record_recovery_decision(root, ID, &request, &runtime).unwrap_err();
        assert!(
            changed.to_string().contains("predecessor_summary_mismatch"),
            "{changed}"
        );
        assert_eq!(checkpoint, fs::read(&summary).unwrap());
        assert!(
            !root
                .join(format!(".ai/decisions/{ID}.recovery.json"))
                .exists()
        );
        assert!(
            super::load_recovery_decision(root, ID, Some(&runtime))
                .unwrap()
                .is_none()
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn retry_decision_process_exit_and_resubmission() {
        use std::process::Stdio;
        const ID: &str = "WI-RETRY-DECISION";
        const CHILD: &str = "COCKPIT_TEST_RETRY_DECISION_CUT";
        let runtime = publication_runtime();
        if let Ok(cut) = std::env::var(CHILD) {
            let root = std::env::current_dir().unwrap();
            let runtime = if let Some(cli) = std::env::var_os("COCKPIT_TEST_RETRY_INSPECT_CLI") {
                let inspected = Command::new(cli)
                    .args(["inspect", "--repo", ".", "--json"])
                    .output()
                    .unwrap();
                assert!(inspected.status.success());
                serde_json::from_slice(&inspected.stdout).unwrap()
            } else {
                runtime
            };
            let request = serde_json::from_reader(std::io::stdin()).unwrap();
            EXIT_AT_RETRY_WRITE.set(Some(match cut.as_str() {
                "prepared" => RetryWritePoint::Prepared,
                "bound" | "versioned" => RetryWritePoint::Bound,
                "committed" => RetryWritePoint::Committed,
                _ => panic!("unexpected cut"),
            }));
            record_recovery_decision(&root, ID, &request, &runtime).unwrap();
            panic!("writer returned past the cut");
        }
        for cut in ["bound", "versioned", "prepared", "committed"] {
            let directory = repository();
            let root = directory.path();
            prepare_publication(root, ID, &runtime);
            let active = root.join(".ai/work-items/active");
            let summary_path = active.join(format!("{ID}.summary.json"));
            let contract_path = active.join(format!("{ID}.contract.json"));
            let canonical = root.join(format!(".ai/decisions/{ID}.recovery.json"));
            let previous = (cut == "versioned").then(|| {
                let first = ordinary_retry_request(root, ID, &runtime);
                record_recovery_decision(root, ID, &first, &runtime).unwrap();
                let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
                record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
                fs::read(&canonical).unwrap()
            });
            let before = fs::read(&summary_path).unwrap();
            let request = ordinary_retry_request(root, ID, &runtime);
            let file = if previous.is_some() {
                versioned_recovery_path(
                    &root.join(".ai/decisions"),
                    ID,
                    &cockpit_protocol::digest_json(&request).unwrap(),
                )
            } else {
                canonical.clone()
            };
            let relative = repository_relative_path(root, &file);
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact","lifecycle::recovery_retry_consumption_tests::retry_decision_process_exit_and_resubmission"])
                .current_dir(root).env(CHILD,cut).stdin(Stdio::piped()).spawn().unwrap();
            serde_json::to_writer(child.stdin.take().unwrap(), &request).unwrap();
            assert_eq!(child.wait().unwrap().code(), Some(74));
            let observed = super::load_recovery_decision(root, ID, Some(&runtime));
            let after_exit = fs::read(&summary_path).unwrap();
            let receipt_was_visible = file.try_exists().unwrap();
            if matches!(cut, "bound" | "versioned") {
                let committed = read_json(&summary_path).unwrap();
                assert_eq!(committed["recoveryRetryCommit"]["receipt"], request);
                assert!(
                    require_current_retry_recovery_binding(root, ID, &committed, Some(&runtime))
                        .is_err()
                );
                let rebuilt = RuntimeContext {
                    runtime_digest: Digest::sha256_bytes(b"ordinary rebuild"),
                    ..runtime.clone()
                };
                let refused = record_recovery_decision(root, ID, &request, &rebuilt).unwrap_err();
                assert!(
                    refused.to_string().contains("runtime_mismatch"),
                    "{refused}"
                );
                assert!(!file.exists());
                assert_eq!(after_exit, fs::read(&summary_path).unwrap());
            }
            let again = record_recovery_decision(root, ID, &request, &runtime);
            eprintln!(
                "cut={cut} original_summary={} reader={:?} resubmission={:?}",
                after_exit == before,
                observed
                    .as_ref()
                    .map(|r| r.is_some())
                    .map_err(ToString::to_string),
                again.as_ref().map(|_| ()).map_err(ToString::to_string)
            );
            match cut {
                "bound" | "versioned" => {
                    assert!(!receipt_was_visible);
                    let bound: serde_json::Value = serde_json::from_slice(&after_exit).unwrap();
                    assert_eq!(bound["recoveryRetryPending"], true);
                    assert_eq!(bound["recoveryRetryDecisionPath"], relative);
                    assert_eq!(
                        bound["recoveryRetryDecisionDigest"],
                        serde_json::json!(cockpit_protocol::digest_json(&request).unwrap())
                    );
                    assert_eq!(
                        bound["recoveryRetryContractDigest"],
                        serde_json::json!(contract_digest(&contract_path).unwrap())
                    );
                    assert!(
                        observed
                            .unwrap_err()
                            .to_string()
                            .contains("retry_binding_missing")
                    );
                    assert_eq!(after_exit, fs::read(&summary_path).unwrap());
                    assert!(
                        again.is_ok(),
                        "same request after atomic Summary commit: {again:?}"
                    );
                }
                "prepared" => {
                    assert!(!receipt_was_visible);
                    assert_eq!(after_exit, before);
                    assert!(observed.unwrap().is_none());
                }
                _ => {
                    assert!(receipt_was_visible);
                    assert!(observed.unwrap().is_some());
                }
            }
            let value = again.unwrap();
            assert_eq!(read_json(&file).unwrap(), value);
            let summary = read_json(&summary_path).unwrap();
            assert_eq!(summary["recoveryRetryDecisionPath"], relative);
            assert_eq!(
                summary["recoveryRetryDecisionDigest"],
                serde_json::json!(cockpit_protocol::digest_json(&value).unwrap())
            );
            assert_eq!(
                summary["recoveryRetryContractDigest"],
                serde_json::json!(contract_digest(&contract_path).unwrap())
            );
            assert!(
                super::load_recovery_decision(root, ID, Some(&runtime))
                    .unwrap()
                    .is_some()
            );
            let projected = fs::read(&file).unwrap();
            let published = fs::read(&summary_path).unwrap();
            assert_eq!(
                record_recovery_decision(root, ID, &request, &runtime).unwrap(),
                value
            );
            assert_eq!(fs::read(&file).unwrap(), projected);
            assert_eq!(fs::read(&summary_path).unwrap(), published);
            let (receipt, snapshot) = publication_receipt(root, ID, &runtime);
            record_verification_with_runtime(root, ID, &receipt, &runtime, &snapshot).unwrap();
            let consumed = read_json(&summary_path).unwrap();
            assert!(consumed.get("recoveryRetryCommit").is_none());
            if let Some(previous) = previous {
                assert_eq!(fs::read(canonical).unwrap(), previous);
            }
            assert_ne!(consumed["recoveryRetryPending"], true);
            assert_eq!(
                consumed["recoveryRetryConsumed"]["decisionDigest"],
                summary["recoveryRetryDecisionDigest"]
            );
        }
    }

    #[cfg(target_os = "linux")]
    fn exit_record_process(root: &Path, cut: &str) {
        let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "lifecycle::recovery_retry_consumption_tests::process_exit_selects_only_committed_verification_outcomes", "--nocapture"])
                .current_dir(root).env("COCKPIT_TEST_VERIFICATION_PUBLICATION_CUT", cut).output().unwrap();
        assert_eq!(output.status.code(), Some(73), "{cut}: {output:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn registered_provider_requires_committed_verification() {
        let id = "WI-PUBLICATION-EXIT";
        let dir = repository();
        let root = dir.path();
        let runtime = publication_runtime();
        prepare_publication(root, id, &runtime);
        let (receipt, snapshot) = publication_receipt(root, id, &runtime);
        record_verification_with_runtime(root, id, &receipt, &runtime, &snapshot).unwrap();
        let store = publication_dependencies(root, id, &runtime);
        crate::publish_outcome(&store, id, 1, "checked").unwrap();
        let blockers = || {
            crate::collaboration_projection(&store)
                .unwrap()
                .blockers
                .get("WI-PUBLICATION-CONSUMER")
                .cloned()
                .unwrap_or_default()
        };
        assert!(blockers().is_empty());
        {
            let _held = acquire_lifecycle_lock(root, id).unwrap();
            assert_eq!(
                work_item_status_snapshot_with_runtime(root, id, &runtime)
                    .unwrap()
                    .verification,
                "verified"
            );
            assert!(blockers().is_empty());
            std::thread::scope(|threads| {
                let busy = threads.spawn(blockers).join().unwrap();
                assert!(
                    busy.iter()
                        .any(|reason| reason.contains("verification_publication_busy")),
                    "{busy:?}"
                );
            });
        }
        assert!(blockers().is_empty());
        let summary = root.join(format!(".ai/work-items/active/{id}.summary.json"));
        let prior_time = read_json(&summary).unwrap()["preflightAt"].clone();
        while prior_time == now() {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let before = store.inspect().unwrap().events;
        exit_record_process(root, "evidence");
        let rejected = crate::publish_outcome(&store, id, 1, "checked");
        let incomplete = blockers();
        eprintln!(
            "provider projection={incomplete:?}, publication={:?}",
            rejected.as_ref().map(|event| &event.event_id)
        );
        assert!(
            incomplete
                .iter()
                .any(|s| s.contains("verification_publication_incomplete")),
            "{incomplete:?}"
        );
        assert!(
            rejected
                .unwrap_err()
                .to_string()
                .contains("verification_publication_incomplete")
        );
        assert_eq!(before, store.inspect().unwrap().events);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn already_started_outcome_read_keeps_its_precommit_view() {
        use std::sync::mpsc::sync_channel;
        let directory = repository();
        let root = directory.path();
        let id = "WI-PUBLICATION-READ";
        let runtime = publication_runtime();
        prepare_publication(root, id, &runtime);
        let (receipt, snapshot) = publication_receipt(root, id, &runtime);
        let read = || {
            crate::read_work_item_outcome(
                root,
                id,
                &runtime,
                "en",
                crate::OutcomeRenderView::Full,
                None,
            )
        };
        let before = read().unwrap();
        let (start, wait_start) = sync_channel(0);
        let (contended, wait_contended) = sync_channel(0);
        let during = std::thread::scope(|threads| {
            let runtime_ref = &runtime;
            let writer = threads.spawn(move || {
                wait_start.recv().unwrap();
                let lock = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(root.join(format!(".ai/locks/{id}.lifecycle.lock")))
                    .unwrap();
                assert!(matches!(
                    lock.try_lock(),
                    Err(std::fs::TryLockError::WouldBlock)
                ));
                contended.send(()).unwrap();
                record_verification_with_runtime(root, id, &receipt, runtime_ref, &snapshot)
                    .unwrap();
            });
            crate::lifecycle_lock_guard::ON_COMMITTED_READ.with(|hook| {
                hook.replace(Some(Box::new(move || {
                    start.send(()).unwrap();
                    wait_contended.recv().unwrap();
                })));
            });
            let during = read().unwrap();
            writer.join().unwrap();
            during
        });
        assert_eq!(during.input.outcome, before.input.outcome);
        assert_eq!(during.input.legacy_outcome, before.input.legacy_outcome);
        assert_eq!(during.input.assembly, before.input.assembly);
        assert_eq!(during.human_handoff, before.human_handoff);
        assert_eq!(during.collaboration, before.collaboration);
        let after = read().unwrap();
        assert_eq!(
            after.input.outcome.state,
            cockpit_protocol::OutcomeState::Verified
        );
        assert_ne!(
            during.input.assembly.unwrap().facts_digest,
            after.input.assembly.unwrap().facts_digest
        );
    }

    #[test]
    fn consumed_retry_receipt_remains_valid_after_verification() {
        let directory = repository();
        let root = directory.path();
        let work_item_id = "WI-CONSUMED-RETRY";
        let prior_runtime = RuntimeContext {
            runtime_version: "0.2.113-test".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"prior-runtime-binary"),
        };
        let runtime = RuntimeContext {
            runtime_version: prior_runtime.runtime_version.clone(),
            protocol_version: prior_runtime.protocol_version,
            runtime_digest: Digest::sha256_bytes(b"rebuilt-runtime-binary"),
        };
        start_work_item_with_options(
            root,
            work_item_id,
            "preserve a consumed retry receipt",
            "fresh read-only projections accept the exact completed retry",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["retry consumption is identity-bound".into()],
                required_evidence_classes: vec!["verification".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start Work Item");
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        preflight_work_item_with_runtime(root, &contract_path, &prior_runtime)
            .expect("preflight before the first verification");
        checkpoint_work_item(root, work_item_id).expect("checkpoint");

        let blocked = finish_work_item_with_runtime(root, work_item_id, &prior_runtime)
            .expect_err("finish without verification must persist a blocked Outcome");
        assert!(blocked.to_string().contains("verification"));

        let summary_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.summary.json"));
        let contract: serde_json::Value = read_json(&contract_path).expect("Contract");
        let summary: serde_json::Value = read_json(&summary_path).expect("Summary");
        let outcome_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.outcome.json"));
        let outcome: serde_json::Value = read_json(&outcome_path).expect("blocked Outcome");
        let mut retry = serde_json::json!({
            "schemaVersion": 1,
            "decisionId": "work-item-recovery",
            "decision": "retry",
            "workItemId": work_item_id,
            "repositoryId": repository_id(root).to_string(),
            "predecessorWorkItemId": work_item_id,
            "predecessorContractDigest": cockpit_protocol::digest_json(&contract)
                .expect("Contract digest")
                .to_string(),
            "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary)
                .expect("Summary digest")
                .to_string(),
            "predecessorOutcomeDigest": cockpit_protocol::digest_json(&outcome)
                .expect("Outcome digest")
                .to_string(),
            "runtimeVersion": prior_runtime.runtime_version,
            "runtimeDigest": prior_runtime.runtime_digest.to_string(),
            "actor": "human:test",
            "authoritySource": "test",
            "reason": "retry the one failed lifecycle verification",
            "evidenceRefs": [],
            "policyRefs": [],
            "decidedAt": now(),
            "resumeCondition": "one replacement verification succeeds"
        });
        let events_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.events.jsonl"));
        if events_path.is_file() {
            retry["predecessorEventsDigest"] = serde_json::json!(
                Digest::sha256_bytes(&fs::read(&events_path).expect("Events bytes")).to_string()
            );
        }
        record_recovery_decision(root, work_item_id, &retry, &prior_runtime)
            .expect("record the exact one-time retry");
        amend_work_item_contract(
            root,
            work_item_id,
            &serde_json::json!({
                "sourcesAppend": [{
                    "path": "src/revision.rs",
                    "reason": "the replacement verification must bind the amended Contract"
                }]
            }),
            "bind the retry to the additive lifecycle Contract amendment",
        )
        .expect("append the authorized Contract amendment");

        let initial_snapshot = cockpit_git::GitRepository::discover(root)
            .expect("git repository")
            .snapshot()
            .expect("initial snapshot");
        require_verification_preconditions(root, work_item_id, &runtime, &initial_snapshot)
            .expect("the current retry admits its one replacement verification");
        #[cfg(windows)]
        let (program, args) = ("cmd", vec!["/C".into(), "exit 0".into()]);
        #[cfg(not(windows))]
        let (program, args) = ("sh", vec!["-c".into(), "exit 0".into()]);
        let run = run_repository_verification(
            root,
            &RepositoryVerificationRequest {
                node_id: "retry-consumption-check".into(),
                program: program.into(),
                args,
                scope: vec!["src/**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: Some(work_item_id.into()),
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .expect("replacement verification process");
        let mut verification_receipt =
            serde_json::to_value(&run.receipt).expect("verification receipt JSON");
        verification_receipt["runtimeVersion"] = runtime.runtime_version.clone().into();
        verification_receipt["runtimeDigest"] = runtime.runtime_digest.to_string().into();
        record_verification_with_runtime(
            root,
            work_item_id,
            &verification_receipt,
            &runtime,
            &run.final_snapshot,
        )
        .expect("successful retry must persist a green Outcome projection");

        let summary: serde_json::Value = read_json(&summary_path).expect("consumed Summary");
        assert_ne!(summary["recoveryRetryPending"], serde_json::json!(true));
        assert!(summary["recoveryRetryConsumed"].is_object());
        let outcome =
            outcome_v2_with_runtime(root, work_item_id, &runtime).expect("fresh Outcome query");
        assert_eq!(outcome.state, OutcomeState::Verified);
        assert_eq!(outcome.decision_state, Some(DecisionState::Green));
        let status = work_item_status_snapshot_with_runtime(root, work_item_id, &runtime)
            .expect("fresh status query");
        assert!(
            !status.blocking,
            "status must remain non-blocking: {status:?}"
        );
        assert!(
            !status
                .unknowns
                .iter()
                .any(|unknown| unknown == "recovery_decision_invalid"),
            "consumed retry must not become invalid in status: {status:?}"
        );

        fs::create_dir_all(root.join("src")).expect("source directory");
        fs::write(root.join("src/changed.rs"), "// new generation\n")
            .expect("change source snapshot");
        let changed_snapshot = cockpit_git::GitRepository::discover(root)
            .expect("git repository")
            .snapshot()
            .expect("changed snapshot");
        let projection_error = refresh_active_outcome_after_recovery_verification(
            false,
            &acquire_lifecycle_lock(root, work_item_id).unwrap(),
            root,
            work_item_id,
            Some(&runtime),
            &changed_snapshot,
            &crate::snapshot_digest(&changed_snapshot).expect("changed snapshot digest"),
        )
        .expect_err("a changed source snapshot must keep the old verification blocked");
        let projection_message = projection_error.to_string();
        assert!(
            projection_message.contains("state=NotReady")
                && projection_message.contains("decision_state=Some(Yellow)")
                && projection_message.contains("evidence_stale")
                && projection_message.contains("current_snapshot=")
                && projection_message.contains("evidence_snapshot="),
            "recovery rejection must expose the computed projection state, not mask it: {projection_message}"
        );
        let second_attempt =
            require_verification_preconditions(root, work_item_id, &runtime, &changed_snapshot)
                .expect_err("consumed retry must not authorize a second stale-snapshot run");
        assert!(second_attempt.to_string().contains("preflight result"));

        let consumed_path = root.join(
            summary["recoveryRetryConsumed"]["decisionPath"]
                .as_str()
                .expect("consumed receipt path"),
        );
        fs::write(&consumed_path, b"{}\n").expect("tamper only the test receipt");
        let tampered = outcome_v2_with_runtime(root, work_item_id, &runtime)
            .expect("invalid receipt remains a visible Outcome");
        assert_eq!(tampered.decision_state, Some(DecisionState::Red));
        assert!(
            tampered
                .unknowns
                .iter()
                .any(|unknown| { unknown == "recovery_decision_invalid" })
        );
    }

    #[test]
    fn verification_after_failed_finish_requires_retry() {
        let directory = repository();
        let root = directory.path();
        let work_item_id = "WI-FAILED-FINISH-VERIFY-GATE";
        let runtime = RuntimeContext {
            runtime_version: "0.2.113-test".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"failed-finish-verification-runtime"),
        };
        start_work_item_with_options(
            root,
            work_item_id,
            "require explicit recovery after a failed finish",
            "ordinary verification cannot overwrite a failed lifecycle projection",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec![
                    "verification after a failed finish requires a Runtime retry".into(),
                ],
                required_evidence_classes: vec!["verification".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start Work Item");
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        preflight_work_item_with_runtime(root, &contract_path, &runtime)
            .expect("preflight before checkpoint");
        checkpoint_work_item(root, work_item_id).expect("checkpoint");
        finish_work_item_with_runtime(root, work_item_id, &runtime)
            .expect_err("finish without verification must persist its failure");

        let active = root.join(".ai/work-items/active");
        let summary_path = active.join(format!("{work_item_id}.summary.json"));
        let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
        let verification_path = root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json"));
        let summary_before = fs::read(&summary_path).expect("failed Summary bytes");
        let outcome_before = fs::read(&outcome_path).expect("failed Outcome bytes");
        let verification_before = fs::read(&verification_path).ok();
        let snapshot = cockpit_git::GitRepository::discover(root)
            .expect("git repository")
            .snapshot()
            .expect("current snapshot");
        let spawned_marker = root.join(".unapproved-verification-spawned");
        #[cfg(windows)]
        let (program, args) = (
            "cmd",
            vec![
                "/C".into(),
                "echo spawned > .unapproved-verification-spawned".into(),
            ],
        );
        #[cfg(not(windows))]
        let (program, args) = (
            "sh",
            vec![
                "-c".into(),
                "printf spawned > .unapproved-verification-spawned".into(),
            ],
        );
        let admission = require_verification_preconditions(root, work_item_id, &runtime, &snapshot);
        if admission.is_ok() {
            run_repository_verification(
                root,
                &RepositoryVerificationRequest {
                    node_id: "unapproved-followup-verification".into(),
                    program: program.into(),
                    args,
                    scope: vec!["src/**".into()],
                    stage: "task".into(),
                    runner: "local".into(),
                    runtime_digest: runtime.runtime_digest.to_string(),
                    base_commit: None,
                    workers: 1,
                    work_item_id: Some(work_item_id.into()),
                    timeout_seconds: None,
                    policy: RepositoryVerificationPolicy::NeverReuse,
                },
            )
            .expect("the deliberately attempted unapproved child process");
        }

        assert!(
            admission.is_err(),
            "ordinary verification after persisted finish failure must require an explicit retry"
        );
        let rejection = admission
            .as_ref()
            .expect_err("verification must be blocked")
            .to_string();
        assert!(
            rejection.contains("admission=NeedsHumanDecision")
                && rejection.contains("lifecycle_gate_failed"),
            "the Work Item action admission must explain the persisted lifecycle blocker: {rejection}"
        );
        assert!(
            !spawned_marker.exists(),
            "the verifier child must not start without a pending retry"
        );
        assert_eq!(
            fs::read(&summary_path).expect("Summary after rejected verification"),
            summary_before,
            "rejected verification must not change Summary recovery markers"
        );
        assert_eq!(
            fs::read(&outcome_path).expect("Outcome after rejected verification"),
            outcome_before,
            "rejected verification must preserve the failed Outcome"
        );
        assert_eq!(
            fs::read(&verification_path).ok(),
            verification_before,
            "rejected verification must preserve current verification evidence"
        );
    }
}

#[cfg(test)]
mod cross_checkout_closeout_tests {
    use super::*;
    use crate::{
        RepositoryVerificationPolicy, RepositoryVerificationRequest,
        archive_work_item_with_runtime, checkpoint_work_item,
        close_work_item_with_structured_decision_and_runtime, finish_work_item_with_runtime,
        preflight_work_item, record_verification_with_runtime, run_repository_verification,
        start_work_item_with_options,
    };
    use cockpit_protocol::{HumanDecision, PROTOCOL_VERSION};
    use std::process::Command;
    use tempfile::TempDir;

    const WORK_ITEM_ID: &str = "WI-CLOSEOUT-TRANSACTION-TEST";
    const CHILD_SOURCE: &str = "AI_COCKPIT_CLOSEOUT_CRASH_SOURCE";
    const CHILD_DESTINATION: &str = "AI_COCKPIT_CLOSEOUT_CRASH_DESTINATION";

    struct Fixture {
        source: TempDir,
        destination: TempDir,
        runtime: RuntimeContext,
    }

    fn runtime() -> RuntimeContext {
        RuntimeContext {
            runtime_version: "1.0.0-closeout-recovery-test".into(),
            protocol_version: PROTOCOL_VERSION,
            runtime_digest: Digest::sha256_bytes(b"closeout-recovery-test-runtime"),
        }
    }

    fn observed_path_state(path: &Path) -> String {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_dir() => "directory".into(),
            Ok(metadata) if metadata.file_type().is_file() => "regular_file".into(),
            Ok(metadata) if metadata.file_type().is_symlink() => "symlink".into(),
            Ok(_) => "other".into(),
            Err(error) => format!("error({:?}, os={:?})", error.kind(), error.raw_os_error()),
        }
    }

    fn clone_failure_path_state(program: &str, args: &[&str], stderr: &str) -> String {
        if program != "git" || args.first() != Some(&"clone") || args.len() < 3 {
            return String::new();
        }
        let source = Path::new(args[args.len() - 2]);
        let destination = Path::new(args[args.len() - 1]);
        let destination_parent = destination.parent().unwrap_or(destination);
        let mut state = format!(
            " after clone exit: source={}, source_objects={}, destination_parent={}, destination={}, destination_objects={}",
            observed_path_state(source),
            observed_path_state(&source.join(".git/objects")),
            observed_path_state(destination_parent),
            observed_path_state(destination),
            observed_path_state(&destination.join(".git/objects")),
        );
        if let Some((_, suffix)) = stderr.rsplit_once("/.git/objects/") {
            let object = suffix
                .chars()
                .take_while(|character| character.is_ascii_hexdigit() || *character == '/')
                .collect::<String>();
            if let Some((directory, file)) = object.split_once('/')
                && directory.len() == 2
                && file.len() == 38
                && directory
                    .chars()
                    .all(|character| character.is_ascii_hexdigit())
                && file.chars().all(|character| character.is_ascii_hexdigit())
            {
                state.push_str(&format!(
                    ", source_object={}, destination_object_parent={}, destination_object={}",
                    observed_path_state(&source.join(".git/objects").join(&object)),
                    observed_path_state(&destination.join(".git/objects").join(directory)),
                    observed_path_state(&destination.join(".git/objects").join(&object)),
                ));
            }
        }
        state
    }

    fn command(root: &Path, program: &str, args: &[&str]) {
        let output = Command::new(program)
            .args(args)
            .current_dir(root)
            .output()
            .expect("run fixture command");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let clone_path_state = if output.status.success() {
            String::new()
        } else {
            clone_failure_path_state(program, args, &stderr)
        };
        assert!(
            output.status.success(),
            "{program} {args:?} failed: {stderr}{clone_path_state}"
        );
    }

    fn git(root: &Path, args: &[&str]) {
        command(root, "git", args);
    }

    fn assert_independent_fixture_clone(source: &Path, destination: &Path) {
        let head = |root: &Path| {
            let output = Command::new("git")
                .args(["rev-parse", "--verify", "HEAD^{commit}"])
                .current_dir(root)
                .output()
                .expect("read fixture HEAD");
            assert!(output.status.success(), "fixture HEAD must resolve");
            output.stdout
        };
        assert_eq!(head(source), head(destination), "clone must retain HEAD");
        assert_ne!(
            fs::canonicalize(source.join(".git")).expect("source Git directory"),
            fs::canonicalize(destination.join(".git")).expect("clone Git directory"),
            "clones must not share a Git directory"
        );
        assert!(
            !destination.join(".git/objects/info/alternates").exists(),
            "clone must not depend on source objects"
        );
        assert_eq!(
            fs::read(source.join("seed.txt")).expect("source seed"),
            fs::read(destination.join("seed.txt")).expect("clone seed"),
            "committed fixture bytes must match"
        );
        for relative in [
            format!(".ai/work-items/archive/{WORK_ITEM_ID}.contract.json"),
            format!(".ai/work-items/archive/{WORK_ITEM_ID}.archive.json"),
            format!(".ai/evidence/{WORK_ITEM_ID}.verification.json"),
        ] {
            assert_eq!(
                fs::read(source.join(&relative)).expect("source committed evidence"),
                fs::read(destination.join(&relative)).expect("clone committed evidence"),
                "fixture evidence differs: {relative}"
            );
        }
    }

    fn fixture() -> Fixture {
        let source = tempfile::tempdir().expect("source repository");
        git(source.path(), &["init", "--quiet"]);
        attach(source.path()).expect("attach fixture repository");
        git(
            source.path(),
            &["config", "user.name", "Closeout Recovery Test"],
        );
        git(
            source.path(),
            &[
                "config",
                "user.email",
                "closeout-recovery-test@example.invalid",
            ],
        );
        fs::write(source.path().join("seed.txt"), "baseline\n").expect("write seed");
        git(source.path(), &["add", "-A"]);
        git(
            source.path(),
            &["commit", "--quiet", "-m", "fixture baseline"],
        );

        let runtime = runtime();
        start_work_item_with_options(
            source.path(),
            WORK_ITEM_ID,
            "recover an exact verified closeout",
            "preserve closeout identity across distinct checkouts",
            &[".ai/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["closeout recovery is identity-bound".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start source Work Item");
        let contract = source.path().join(format!(
            ".ai/work-items/active/{WORK_ITEM_ID}.contract.json"
        ));
        preflight_work_item(source.path(), &contract).expect("preflight source");
        checkpoint_work_item(source.path(), WORK_ITEM_ID).expect("checkpoint source");
        let execution = run_repository_verification(
            source.path(),
            &RepositoryVerificationRequest {
                node_id: "closeout-transaction-source-verification".into(),
                program: "true".into(),
                args: Vec::new(),
                scope: vec![".ai/**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: Some(WORK_ITEM_ID.into()),
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::NeverReuse,
            },
        )
        .expect("verify source");
        record_verification_with_runtime(
            source.path(),
            WORK_ITEM_ID,
            &serde_json::to_value(execution.receipt).expect("verification receipt"),
            &runtime,
            &execution.final_snapshot,
        )
        .expect("record source verification");
        finish_work_item_with_runtime(source.path(), WORK_ITEM_ID, &runtime)
            .expect("finish source");
        archive_work_item_with_runtime(source.path(), WORK_ITEM_ID, &runtime)
            .expect("archive source");
        git(source.path(), &["add", "-A"]);
        git(
            source.path(),
            &["commit", "--quiet", "-m", "archive verified Work Item"],
        );

        let destination = tempfile::tempdir().expect("destination parent");
        let destination_path = destination.path().join("clone");
        git(
            source.path(),
            &[
                "clone",
                "--quiet",
                "--no-local",
                "--config",
                "core.autocrlf=false",
                source.path().to_str().expect("source path"),
                destination_path.to_str().expect("destination path"),
            ],
        );
        assert_independent_fixture_clone(source.path(), &destination_path);
        close_work_item_with_structured_decision_and_runtime(
            source.path(),
            WORK_ITEM_ID,
            &HumanDecision {
                decision: "approved".into(),
                actor: "test-human".into(),
                authority_source: "closeout recovery transaction test".into(),
                reason: "source closeout is verified".into(),
                evidence_refs: vec![format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")],
                policy_refs: Vec::new(),
                decided_at: "2026-10-02T00:00:00Z".into(),
                resume_condition: None,
            },
            &runtime,
        )
        .expect("close source Work Item");

        Fixture {
            source,
            destination,
            runtime,
        }
    }

    fn destination(fixture: &Fixture) -> PathBuf {
        fixture.destination.path().join("clone")
    }

    fn close_path() -> PathBuf {
        PathBuf::from(format!(".ai/decisions/{WORK_ITEM_ID}.close.json"))
    }

    fn missing_import_paths(fixture: &Fixture) -> Vec<String> {
        let plan = plan_cross_checkout_closeout_recovery(
            &destination(fixture),
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .expect("read-only source plan");
        let paths = plan["files"]
            .as_array()
            .expect("plan file list")
            .iter()
            .filter_map(|file| file["path"].as_str())
            .filter(|path| *path != close_path().to_string_lossy())
            .filter(|path| {
                !path.ends_with(&format!("{WORK_ITEM_ID}.contract.json"))
                    && !path.ends_with(&format!("{WORK_ITEM_ID}.archive.json"))
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let root = destination(fixture);
        for relative in &paths {
            let path = root.join(relative);
            if path.exists() {
                fs::remove_file(path).expect("remove fixture destination copy");
            }
        }
        assert!(!paths.is_empty(), "fixture needs missing payload files");
        paths
    }

    fn assert_no_closeout_commit(fixture: &Fixture) {
        let root = destination(fixture);
        assert!(
            !root.join(close_path()).exists(),
            "failed or interrupted recovery must not install the close marker"
        );
        if let Ok(status) =
            work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
        {
            assert_ne!(status.lifecycle_phase, "closed");
            assert!(status.blocking, "an incomplete closeout remains blocked");
        }
    }

    fn injected_failure(root: &Path) -> ObserverError {
        closeout_recovery_error(root, "closeout_recovery_test_injected", "injected failure")
    }

    #[test]
    fn failed_recovery_preserves_installed_payload_for_safe_retry() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let first = missing
            .first()
            .expect("fixture needs a missing payload")
            .clone();
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                    return Err(injected_failure(&root));
                }
                Ok(())
            },
        );
        assert!(result.is_err());
        assert!(
            root.join(&first).is_file(),
            "a published path must not be unlinked after a separate identity check"
        );
        assert_no_closeout_commit(&fixture);
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .expect("same-byte retry completes preserved partial payload");
    }

    #[test]
    fn postcommit_reporting_error_preserves_close_marker_for_read_only_recheck() {
        let fixture = fixture();
        let root = destination(&fixture);
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if matches!(step, CloseoutRecoveryStep::CloseDecisionInstalled) {
                    return Err(injected_failure(&root));
                }
                Ok(())
            },
        );
        let error = result.expect_err("postcommit reporting fault must surface");
        assert!(
            error
                .to_string()
                .contains("closeout_recovery_committed_reporting_error"),
            "postcommit error must acknowledge that the close decision was installed: {error}"
        );
        assert!(
            root.join(close_path()).is_file(),
            "a committed close marker must not be unlinked"
        );
        let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .expect("read-only recheck of committed lifecycle");
        assert_eq!(status.lifecycle_phase, "closed");
    }

    #[test]
    fn postcommit_status_read_failure_reports_commit_without_unlinking_marker() {
        let fixture = fixture();
        let root = destination(&fixture);
        let contract = root.join(format!(
            ".ai/work-items/archive/{WORK_ITEM_ID}.contract.json"
        ));
        let hidden_contract = root.join(format!(
            ".ai/work-items/archive/{WORK_ITEM_ID}.contract.json.test-hidden"
        ));
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if matches!(step, CloseoutRecoveryStep::CloseDecisionInstalled) {
                    fs::rename(&contract, &hidden_contract)
                        .expect("simulate postcommit status I/O failure");
                }
                Ok(())
            },
        );
        let error = result.expect_err("status must fail after Contract becomes unreadable");
        assert!(
            error
                .to_string()
                .contains("closeout_recovery_committed_projection_unavailable"),
            "status read failure must be distinguished from an uncommitted attempt: {error}"
        );
        assert!(
            root.join(close_path()).is_file(),
            "close marker is already committed"
        );
        fs::rename(hidden_contract, contract).expect("restore test fixture Contract");
        let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .expect("read-only recheck after I/O recovers");
        assert_eq!(status.lifecycle_phase, "closed");
    }

    #[test]
    fn runtime_error_before_commit_preserves_partial_files_and_retry_completes() {
        let first = fixture();
        let import_paths = missing_import_paths(&first);
        let failure_points = import_paths.len() + 4;
        drop(first);

        for fail_on in 1..=failure_points {
            let fixture = fixture();
            let missing = missing_import_paths(&fixture);
            let root = destination(&fixture);
            let mut writes_seen = 0;
            let result = recover_cross_checkout_closeout_with_hook(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
                |step, _| {
                    let (origin, receipt) = proof_paths(&root);
                    if step == CloseoutRecoveryStep::OriginBindingInstalled {
                        assert!(origin.is_file());
                        assert!(!receipt.exists());
                        assert!(!root.join(close_path()).exists());
                    }
                    if step == CloseoutRecoveryStep::RecoveryReceiptInstalled {
                        assert!(origin.is_file());
                        assert!(receipt.is_file());
                        assert!(!root.join(close_path()).exists());
                    }
                    writes_seen += 1;
                    if writes_seen == fail_on {
                        return Err(injected_failure(&root));
                    }
                    Ok(())
                },
            );
            assert!(result.is_err(), "injected write point {fail_on} must fail");
            assert!(
                root.join(&missing[0]).is_file(),
                "first installed payload must be preserved"
            );
            if fail_on < failure_points {
                assert_no_closeout_commit(&fixture);
                recover_cross_checkout_closeout(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime,
                )
                .expect("same-byte retry completes precommit failure");
            } else {
                assert!(
                    root.join(close_path()).is_file(),
                    "postcommit reporting failure must preserve close marker"
                );
            }
            let status =
                work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
                    .expect("read-only lifecycle recheck");
            assert_eq!(status.lifecycle_phase, "closed");
        }
    }

    #[test]
    fn detected_destination_addition_preserves_partial_recovery_and_user_file() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let user_path = root.join("user-race.txt");
        let mut injected = false;
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if !injected && matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                    fs::write(&user_path, "concurrent user change\n")
                        .expect("simulate concurrent destination addition");
                    injected = true;
                }
                Ok(())
            },
        );
        assert!(result.is_err(), "destination race must fail closed");
        assert!(user_path.exists(), "concurrent user file must be preserved");
        for relative in missing {
            assert!(
                root.join(relative).exists(),
                "published recovery evidence must remain for a safe retry"
            );
        }
        assert_no_closeout_commit(&fixture);
    }

    #[test]
    fn preexisting_payload_deleted_before_commit_cannot_leave_close_marker() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let relative = missing
            .iter()
            .find(|path| path.ends_with(".task-report.md"))
            .expect("fixture needs a nonessential historical payload")
            .clone();
        fs::copy(fixture.source.path().join(&relative), root.join(&relative))
            .expect("seed identical preexisting payload");
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if matches!(step, CloseoutRecoveryStep::BeforeCloseDecision) {
                    fs::remove_file(root.join(&relative))
                        .expect("simulate concurrent deletion of preexisting payload");
                }
                Ok(())
            },
        );
        assert!(
            result.is_err(),
            "missing planned payload must reject commit"
        );
        assert_no_closeout_commit(&fixture);
    }

    #[test]
    fn recovered_close_is_not_projected_closed_after_only_receipt_disappears() {
        let fixture = fixture();
        let root = destination(&fixture);
        let plan = build_closeout_recovery_plan(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .expect("independent-checkout source plan");
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .expect("complete genuine recovery");
        let baseline =
            work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
                .expect("baseline status");
        assert_eq!(baseline.lifecycle_phase, "closed");
        assert!(!baseline.blocking);
        fs::remove_file(root.join(format!(
            ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
        )))
        .expect("remove only the required receipt");
        for file in &plan.files {
            assert_eq!(fs::read(root.join(&file.path)).unwrap(), file.bytes);
            assert_eq!(
                fs::read(fixture.source.path().join(&file.path)).unwrap(),
                file.bytes
            );
        }
        let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .expect("read-only status remains queryable");
        assert_eq!(
            status.lifecycle_phase, "archived",
            "sole receipt deletion must revoke closed projection"
        );
        assert!(status.blocking);
        assert!(status.unknowns.contains(&"close_decision_invalid".into()));
        let error = start_work_item_with_options(
            &root,
            "WI-OVERLAPPING-CLOSEOUT",
            "overlapping change",
            "must wait for close integrity",
            &[".ai/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect_err("incomplete archived close must not release overlapping work");
        assert!(
            error.to_string().contains(WORK_ITEM_ID),
            "must diagnose the incomplete predecessor, not an unrelated dirty tree: {error}"
        );
    }

    fn proof_paths(root: &Path) -> (PathBuf, PathBuf) {
        (
            root.join(format!(
                ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-origin.json"
            )),
            root.join(format!(
                ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
            )),
        )
    }

    #[test]
    fn closeout_recovery_preflight_preserves_all_receipt_binding_checks() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let plan = build_closeout_recovery_plan(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        let origin = closeout_recovery_origin(&root, &plan, &fixture.runtime)
            .unwrap()
            .unwrap();
        let binding = serde_json::json!({
            "path": origin.path, "digest": Digest::sha256_bytes(&origin.bytes),
        });
        closeout_recovery_receipt(&root, &plan, &fixture.runtime, Some(binding)).unwrap();
        let (_, receipt_path) = proof_paths(&root);
        let receipt_bytes = fs::read(&receipt_path).unwrap();
        let receipt: serde_json::Value = serde_json::from_slice(&receipt_bytes).unwrap();
        for field in [
            "schemaVersion",
            "kind",
            "workItemId",
            "sourceRepositoryId",
            "destinationRepositoryId",
            "sourceSnapshotDigest",
            "contractDigest",
            "providerFacts",
            "runtimeVersion",
            "runtimeDigest",
            "fileDigests",
            "originBinding",
            "createdAt",
            "destinationSnapshotDigest",
        ] {
            let mut invalid = receipt.clone();
            invalid[field] = if receipt[field].is_null() {
                serde_json::json!("different binding")
            } else {
                serde_json::Value::Null
            };
            assert_ne!(
                invalid[field], receipt[field],
                "{field} must actually change"
            );
            let bytes = serde_json::to_vec(&invalid).unwrap();
            fs::write(&receipt_path, &bytes).unwrap();
            for result in [
                plan_cross_checkout_closeout_recovery(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime,
                ),
                recover_cross_checkout_closeout(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime,
                ),
            ] {
                let error = result.expect_err("a missing receipt binding is rejected");
                assert!(
                    error
                        .to_string()
                        .contains("closeout_recovery_receipt_conflict"),
                    "field {field}: {error}"
                );
            }
            assert_eq!(fs::read(&receipt_path).unwrap(), bytes);
            for relative in &missing {
                assert!(!root.join(relative).exists(), "{field}: {relative}");
            }
            assert_no_closeout_commit(&fixture);
        }
        fs::write(&receipt_path, receipt_bytes).unwrap();
        let result = recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .expect("the exact existing v2 binding remains valid");
        assert_eq!(result["state"], "recovered");
    }

    #[test]
    fn closeout_recovery_preflight_rejects_invalid_sidecars_without_payload_writes() {
        for origin_case in [true, false] {
            for invalid in ["malformed", "directory", "large_invalid_bytes"] {
                let fixture = fixture();
                let missing = missing_import_paths(&fixture);
                let root = destination(&fixture);
                let (origin, receipt) = proof_paths(&root);
                let path = if origin_case { origin } else { receipt };
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                match invalid {
                    "malformed" => fs::write(&path, b"{malformed").unwrap(),
                    "directory" => fs::create_dir(&path).unwrap(),
                    "large_invalid_bytes" => {
                        let file = fs::File::create(&path).unwrap();
                        file.set_len(MAX_EXTERNAL_EVIDENCE_BYTES as u64 + 1)
                            .unwrap();
                    }
                    _ => unreachable!(),
                }
                for result in [
                    plan_cross_checkout_closeout_recovery(
                        &root,
                        fixture.source.path(),
                        WORK_ITEM_ID,
                        &fixture.runtime,
                    ),
                    recover_cross_checkout_closeout(
                        &root,
                        fixture.source.path(),
                        WORK_ITEM_ID,
                        &fixture.runtime,
                    ),
                ] {
                    assert!(result.is_err(), "{origin_case}: {invalid}");
                }
                for relative in &missing {
                    assert!(
                        !root.join(relative).exists(),
                        "{origin_case}/{invalid}: {relative}"
                    );
                }
                assert_no_closeout_commit(&fixture);
                assert!(path.exists(), "the conflicting sidecar is preserved");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn closeout_recovery_preflight_rejects_sidecar_symlinks_without_following_them() {
        for origin_case in [true, false] {
            let fixture = fixture();
            let missing = missing_import_paths(&fixture);
            let root = destination(&fixture);
            let (origin, receipt) = proof_paths(&root);
            let path = if origin_case { origin } else { receipt };
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let external = tempfile::NamedTempFile::new().unwrap();
            fs::write(external.path(), b"external bytes stay unchanged").unwrap();
            std::os::unix::fs::symlink(external.path(), &path).unwrap();
            assert!(
                plan_cross_checkout_closeout_recovery(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime
                )
                .is_err()
            );
            assert!(
                recover_cross_checkout_closeout(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime
                )
                .is_err()
            );
            for relative in &missing {
                assert!(!root.join(relative).exists());
            }
            assert!(
                fs::symlink_metadata(&path)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(
                fs::read(external.path()).unwrap(),
                b"external bytes stay unchanged"
            );
            assert_no_closeout_commit(&fixture);
        }
    }

    #[test]
    fn closeout_recovery_receipt_race_after_preflight_still_preserves_pending_evidence() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let (_, receipt) = proof_paths(&root);
        let mut injected = false;
        let bytes = b"{\"schemaVersion\":1,\"sourceSnapshotDigest\":\"different\"}";
        let error = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if !injected && matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                    fs::write(&receipt, bytes).unwrap();
                    injected = true;
                }
                Ok(())
            },
        )
        .expect_err("a conflict created after preflight still fails closed");
        assert!(injected, "the race must occur after a real payload install");
        assert!(
            error
                .to_string()
                .contains("closeout_recovery_receipt_conflict")
        );
        assert_eq!(fs::read(receipt).unwrap(), bytes);
        for relative in missing {
            assert!(
                root.join(relative).exists(),
                "partial evidence stays recoverable"
            );
        }
        assert_no_closeout_commit(&fixture);
    }

    fn assert_integrity_blocked(root: &Path, runtime: &RuntimeContext) {
        let status = work_item_status_snapshot_with_runtime(root, WORK_ITEM_ID, runtime).unwrap();
        assert_eq!(status.lifecycle_phase, "archived");
        assert!(status.blocking);
        assert!(status.unknowns.contains(&"close_decision_invalid".into()));
    }

    #[test]
    fn required_origin_and_receipt_reject_invalid_bindings_without_fallback() {
        let fixture = fixture();
        let root = destination(&fixture);
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        let (origin_path, receipt_path) = proof_paths(&root);
        let origin_bytes = fs::read(&origin_path).unwrap();
        let receipt_bytes = fs::read(&receipt_path).unwrap();
        let origin: serde_json::Value = serde_json::from_slice(&origin_bytes).unwrap();
        let receipt: serde_json::Value = serde_json::from_slice(&receipt_bytes).unwrap();
        assert_eq!(receipt["schemaVersion"], 2);
        for path in [&origin_path, &receipt_path] {
            fs::remove_file(path).unwrap();
            assert_integrity_blocked(&root, &fixture.runtime);
            fs::write(path, b"{malformed").unwrap();
            assert_integrity_blocked(&root, &fixture.runtime);
            fs::write(&origin_path, &origin_bytes).unwrap();
            fs::write(&receipt_path, &receipt_bytes).unwrap();
        }
        let wrong = serde_json::json!(Digest::sha256_bytes(b"different binding"));
        for (pointer, value) in [
            ("/schemaVersion", serde_json::json!(1)),
            (
                "/originBinding/path",
                serde_json::json!(".ai/decisions/other.origin.json"),
            ),
            ("/originBinding/digest", wrong.clone()),
            ("/workItemId", serde_json::json!("WI-OTHER")),
            ("/sourceRepositoryId", wrong.clone()),
            ("/destinationRepositoryId", wrong.clone()),
            ("/sourceSnapshotDigest", wrong.clone()),
            ("/contractDigest", wrong.clone()),
            ("/runtimeDigest", wrong.clone()),
            ("/runtimeVersion", serde_json::json!("different-runtime")),
            (
                "/providerFacts",
                serde_json::json!({"provider":"different"}),
            ),
            ("/fileDigests", serde_json::json!([])),
        ] {
            let mut changed = receipt.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            fs::write(&receipt_path, serde_json::to_vec(&changed).unwrap()).unwrap();
            assert_integrity_blocked(&root, &fixture.runtime);
        }
        fs::write(&receipt_path, &receipt_bytes).unwrap();
        for (pointer, value) in [
            ("/schemaVersion", serde_json::json!(2)),
            (
                "/requiredRecoveryReceipt/schemaVersion",
                serde_json::json!(1),
            ),
            (
                "/requiredRecoveryReceipt/path",
                serde_json::json!(".ai/decisions/other.recovery.json"),
            ),
            (
                "/closeDecision/path",
                serde_json::json!(".ai/decisions/other.close.json"),
            ),
            ("/closeDecision/digest", wrong.clone()),
            ("/closeDecision/sizeBytes", serde_json::json!(0)),
            ("/contractDigest", wrong.clone()),
            (
                "/providerFacts",
                serde_json::json!({"provider":"different"}),
            ),
        ] {
            let mut changed = origin.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            let bytes = serde_json::to_vec(&changed).unwrap();
            let mut paired = receipt.clone();
            for key in ["contractDigest", "providerFacts"] {
                paired[key] = changed[key].clone();
            }
            paired["originBinding"]["digest"] = serde_json::json!(Digest::sha256_bytes(&bytes));
            fs::write(&origin_path, bytes).unwrap();
            fs::write(&receipt_path, serde_json::to_vec(&paired).unwrap()).unwrap();
            assert_integrity_blocked(&root, &fixture.runtime);
        }
        let mut changed = origin.clone();
        changed["fileDigests"]
            .as_array_mut()
            .unwrap()
            .retain(|f| !f["path"].as_str().unwrap().ends_with(".task-report.md"));
        assert_ne!(changed["fileDigests"], origin["fileDigests"]);
        let bytes = serde_json::to_vec(&changed).unwrap();
        let mut paired = receipt.clone();
        paired["fileDigests"] = changed["fileDigests"].clone();
        paired["originBinding"]["digest"] = serde_json::json!(Digest::sha256_bytes(&bytes));
        fs::write(&origin_path, bytes).unwrap();
        fs::write(&receipt_path, serde_json::to_vec(&paired).unwrap()).unwrap();
        assert_integrity_blocked(&root, &fixture.runtime);
        fs::write(&origin_path, origin_bytes).unwrap();
        fs::write(&receipt_path, receipt_bytes).unwrap();
        assert_eq!(
            work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
                .unwrap()
                .lifecycle_phase,
            "closed"
        );
    }

    #[test]
    fn required_proof_loss_before_close_preserves_partial_recovery_and_retry() {
        for remove_origin in [true, false] {
            let fixture = fixture();
            let root = destination(&fixture);
            let (origin, receipt) = proof_paths(&root);
            let result = recover_cross_checkout_closeout_with_hook(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
                |step, _| {
                    if step == CloseoutRecoveryStep::BeforeCloseDecision {
                        fs::remove_file(if remove_origin { &origin } else { &receipt }).unwrap();
                    }
                    Ok(())
                },
            );
            assert!(result.is_err());
            assert_no_closeout_commit(&fixture);
            assert!(if remove_origin {
                receipt.is_file()
            } else {
                origin.is_file()
            });
            recover_cross_checkout_closeout(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
            )
            .unwrap();
            assert_eq!(
                work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
                    .unwrap()
                    .lifecycle_phase,
                "closed"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn required_recovery_proofs_reject_symlinks() {
        let fixture = fixture();
        let root = destination(&fixture);
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        let (origin, receipt) = proof_paths(&root);
        for path in [origin, receipt] {
            let bytes = fs::read(&path).unwrap();
            let external = tempfile::NamedTempFile::new().unwrap();
            fs::write(external.path(), &bytes).unwrap();
            fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(external.path(), &path).unwrap();
            assert_integrity_blocked(&root, &fixture.runtime);
            assert!(
                recover_cross_checkout_closeout(
                    &root,
                    fixture.source.path(),
                    WORK_ITEM_ID,
                    &fixture.runtime
                )
                .is_err()
            );
            assert!(
                fs::symlink_metadata(&path)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            fs::remove_file(&path).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }

    #[test]
    fn supported_retry_restores_each_required_proof_and_accepts_a_recovered_source() {
        let fixture = fixture();
        let root = destination(&fixture);
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        let (origin, receipt) = proof_paths(&root);
        let origin_bytes = fs::read(&origin).unwrap();
        for path in [&origin, &receipt] {
            fs::remove_file(path).unwrap();
            assert_integrity_blocked(&root, &fixture.runtime);
            let result = recover_cross_checkout_closeout(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
            )
            .unwrap();
            assert_eq!(result["changedPaths"].as_array().unwrap().len(), 1);
            assert_eq!(fs::read(&origin).unwrap(), origin_bytes);
            let again = recover_cross_checkout_closeout(
                &root,
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime,
            )
            .unwrap();
            assert_eq!(again["changedPaths"], serde_json::json!([]));
        }
        let receipt_bytes = fs::read(&receipt).unwrap();
        fs::write(root.join("second-hop.txt"), "new source context\n").unwrap();
        git(&root, &["add", "second-hop.txt"]);
        git(
            &root,
            &[
                "-c",
                "user.name=Closeout Test",
                "-c",
                "user.email=closeout@example.invalid",
                "commit",
                "--quiet",
                "-m",
                "second-hop source context",
            ],
        );
        let later = tempfile::tempdir().unwrap();
        let later_root = later.path().join("clone");
        git(
            fixture.source.path(),
            &[
                "clone",
                "--quiet",
                "--no-local",
                "--config",
                "core.autocrlf=false",
                fixture.source.path().to_str().unwrap(),
                later_root.to_str().unwrap(),
            ],
        );
        assert_independent_fixture_clone(fixture.source.path(), &later_root);
        recover_cross_checkout_closeout(&later_root, &root, WORK_ITEM_ID, &fixture.runtime)
            .unwrap();
        assert_eq!(fs::read(&origin).unwrap(), origin_bytes);
        assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);
        assert_ne!(fs::read(proof_paths(&later_root).0).unwrap(), origin_bytes);
        assert_eq!(
            work_item_status_snapshot_with_runtime(&later_root, WORK_ITEM_ID, &fixture.runtime)
                .unwrap()
                .lifecycle_phase,
            "closed"
        );
    }

    #[test]
    fn ordinary_close_and_existing_v1_recovery_keep_legacy_semantics_and_bytes() {
        let fixture = fixture();
        assert_eq!(
            work_item_status_snapshot_with_runtime(
                fixture.source.path(),
                WORK_ITEM_ID,
                &fixture.runtime
            )
            .unwrap()
            .lifecycle_phase,
            "closed"
        );
        let root = destination(&fixture);
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        let (origin, receipt) = proof_paths(&root);
        let mut legacy = read_json(&receipt).unwrap();
        legacy["schemaVersion"] = serde_json::json!(1);
        legacy.as_object_mut().unwrap().remove("originBinding");
        let bytes = serde_json::to_vec_pretty(&legacy).unwrap();
        fs::remove_file(&origin).unwrap();
        fs::write(&receipt, &bytes).unwrap();
        assert_eq!(
            work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
                .unwrap()
                .lifecycle_phase,
            "closed"
        );
        let result = recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .unwrap();
        assert_eq!(result["changedPaths"], serde_json::json!([]));
        assert!(!origin.exists());
        assert_eq!(fs::read(&receipt).unwrap(), bytes);
    }

    #[test]
    fn recovered_close_is_not_projected_closed_after_payload_disappears() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let relative = missing
            .iter()
            .find(|path| path.ends_with(".task-report.md"))
            .expect("fixture needs historical payload")
            .clone();
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if matches!(step, CloseoutRecoveryStep::CloseDecisionInstalled) {
                    fs::remove_file(root.join(&relative))
                        .expect("simulate deletion after close marker publication");
                }
                Ok(())
            },
        );
        assert!(
            result.is_err(),
            "recovery must not report success with a missing receipt-bound payload"
        );
        assert!(
            root.join(close_path()).is_file(),
            "postcommit failure must preserve marker"
        );
        let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .expect("read-only status of incomplete recovered close");
        assert_ne!(
            status.lifecycle_phase, "closed",
            "missing receipt-bound evidence must prevent a closed projection"
        );
        assert!(status.unknowns.contains(&"close_decision_invalid".into()));
        assert!(status.unknowns.contains(&"frozen_usage_invalid".into()));
        assert!(
            crate::read_work_item_usage(&root, WORK_ITEM_ID, None).is_err(),
            "direct usage query must still reject the damaged close evidence"
        );
    }

    #[test]
    fn tampered_recovery_receipt_cannot_omit_missing_archived_payload() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .expect("complete recovery");
        let relative = missing
            .iter()
            .find(|path| path.ends_with(".task-report.md"))
            .expect("fixture needs archived task report")
            .clone();
        let receipt_path = root.join(format!(
            ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
        ));
        let mut receipt: serde_json::Value =
            read_json(&receipt_path).expect("read recovery receipt");
        receipt["fileDigests"]
            .as_array_mut()
            .expect("file digests")
            .retain(|file| file["path"] != relative);
        fs::write(
            &receipt_path,
            serde_json::to_vec_pretty(&receipt).expect("serialize receipt"),
        )
        .expect("tamper fixture receipt");
        fs::remove_file(root.join(&relative)).expect("remove omitted archived payload");
        let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .expect("read-only status after tamper");
        assert_ne!(
            status.lifecycle_phase, "closed",
            "receipt omissions cannot launder missing archived evidence"
        );
        assert!(status.unknowns.contains(&"close_decision_invalid".into()));
        assert!(status.unknowns.contains(&"frozen_usage_invalid".into()));
        assert!(
            crate::read_work_item_usage(&root, WORK_ITEM_ID, None).is_err(),
            "direct usage query must still reject the damaged close evidence"
        );
    }

    #[test]
    fn modified_racing_target_and_other_payloads_are_never_unlinked() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let mut modified_path = None;
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if modified_path.is_none()
                    && let CloseoutRecoveryStep::FileInstalled(relative) = step
                {
                    fs::write(root.join(&relative), "concurrent replacement\n")
                        .expect("simulate concurrent write to installed path");
                    modified_path = Some(relative);
                }
                Ok(())
            },
        );
        assert!(
            result.is_err(),
            "modified destination race must fail closed"
        );
        let modified_path = modified_path.expect("race hook ran");
        assert_eq!(
            fs::read_to_string(root.join(&modified_path)).expect("preserved concurrent bytes"),
            "concurrent replacement\n"
        );
        for relative in missing.into_iter().filter(|path| path != &modified_path) {
            assert!(
                root.join(relative).exists(),
                "other published evidence must remain untouched"
            );
        }
        assert_no_closeout_commit(&fixture);
    }

    #[test]
    fn source_change_during_recovery_preserves_pending_destination_writes() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let source_change = fixture.source.path().join("seed.txt");
        let mut injected = false;
        let result = recover_cross_checkout_closeout_with_hook(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
            |step, _| {
                if !injected && matches!(step, CloseoutRecoveryStep::FileInstalled(_)) {
                    fs::write(&source_change, "concurrent source change\n")
                        .expect("simulate concurrent source change");
                    injected = true;
                }
                Ok(())
            },
        );
        assert!(result.is_err(), "source snapshot change must fail closed");
        assert_eq!(
            fs::read_to_string(source_change).expect("external source change remains"),
            "concurrent source change\n"
        );
        for relative in missing {
            assert!(
                root.join(relative).exists(),
                "source drift must leave published destination files for inspection"
            );
        }
        assert_no_closeout_commit(&fixture);
    }

    #[test]
    fn crash_child() {
        let (Some(source), Some(destination)) = (
            std::env::var_os(CHILD_SOURCE),
            std::env::var_os(CHILD_DESTINATION),
        ) else {
            return;
        };
        let source = PathBuf::from(source);
        let destination = PathBuf::from(destination);
        let runtime = runtime();
        let _ = recover_cross_checkout_closeout_with_hook(
            &destination,
            &source,
            WORK_ITEM_ID,
            &runtime,
            |step, _| {
                if matches!(step, CloseoutRecoveryStep::RecoveryReceiptInstalled) {
                    std::process::abort();
                }
                Ok(())
            },
        );
    }

    #[test]
    fn abrupt_exit_before_close_is_pending_and_retry_completes() {
        let fixture = fixture();
        let missing = missing_import_paths(&fixture);
        let root = destination(&fixture);
        let output = Command::new(std::env::current_exe().expect("current test executable"))
            .args([
                "--exact",
                "lifecycle::cross_checkout_closeout_tests::crash_child",
                "--nocapture",
            ])
            .env(CHILD_SOURCE, fixture.source.path())
            .env(CHILD_DESTINATION, &root)
            .output()
            .expect("spawn simulated abrupt-exit child");
        assert!(
            !output.status.success(),
            "child must abort after writing recovery payload and before the close marker"
        );
        for relative in &missing {
            assert!(
                root.join(relative).exists(),
                "the interrupted child should leave its exact atomic payload for retry"
            );
        }
        assert!(
            root.join(format!(
                ".ai/decisions/{WORK_ITEM_ID}.cross-checkout-closeout-recovery.json"
            ))
            .exists(),
            "recovery intent receipt precedes the close marker"
        );
        assert_no_closeout_commit(&fixture);

        recover_cross_checkout_closeout(
            &root,
            fixture.source.path(),
            WORK_ITEM_ID,
            &fixture.runtime,
        )
        .expect("retry completes interrupted recovery");
        let status = work_item_status_snapshot_with_runtime(&root, WORK_ITEM_ID, &fixture.runtime)
            .expect("read completed destination lifecycle");
        assert_eq!(status.lifecycle_phase, "closed");
        assert!(!status.blocking);
    }
}

#[derive(Clone, Debug)]
pub struct LocalNodeCandidate {
    execution_id: String,
    node_id: String,
    parent_attempt_id: String,
    fact_id: String,
    parent_receipt: serde_json::Value,
}

impl LocalNodeCandidate {
    pub fn node_id(&self) -> &str {
        &self.node_id
    }
    pub fn projection(&self) -> serde_json::Value {
        serde_json::json!({"nodeId":self.node_id,"parentAttemptId":self.parent_attempt_id,
            "nodeFactId":self.fact_id,"executionId":self.execution_id,"assurance":"self_declared","producer":"native_local"})
    }
}

#[derive(Clone, Debug)]
pub struct LocalNodeDecision {
    pub node_id: String,
    pub reason: &'static str,
    pub fresh_required: bool,
    pub candidate: Option<LocalNodeCandidate>,
}

fn local_node_error(root: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: root.join(".ai/evidence"),
        message: message.into(),
    }
}

fn local_fact_directory(
    root: &Path,
    wi: &str,
    create: bool,
) -> Result<cap_std::fs::Dir, ObserverError> {
    validate_work_item_id(wi)?;
    let pinned = super::legacy_closeout_source::PinnedRoot::open(root)?;
    let mut directory = pinned.directory()?;
    let mut path = root.to_path_buf();
    for name in [
        ".ai".to_owned(),
        "evidence".into(),
        format!("{wi}.verification-admissions"),
        "local-node-facts".into(),
    ] {
        path.push(&name);
        directory = if create {
            super::evidence_store::create_and_open_cap_directory(&directory, &name, &path)?
        } else {
            super::evidence_store::open_cap_directory_nofollow_strict(&directory, &name, &path)?
        };
    }
    pinned.require_current()?;
    Ok(directory)
}

fn read_local_json_directory(
    root: &Path,
    directory: &cap_std::fs::Dir,
    prefix: &str,
) -> Result<Vec<serde_json::Value>, ObserverError> {
    let mut result = Vec::new();
    let mut total = 0usize;
    let mut scanned = 0usize;
    let entries = directory.entries().map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(local_node_error(root, "non-UTF8 local evidence name"));
        };
        if !name.starts_with(prefix) || !name.ends_with(".json") {
            continue;
        }
        scanned += 1;
        if scanned > 4096 {
            return Err(local_node_error(root, "local evidence inventory limit"));
        }
        let bytes = super::legacy_closeout_source::read_regular_cap_bounded(
            directory,
            name,
            &root.join(name),
            MAX_VERIFICATION_ATTEMPT_RECORD_BYTES,
        )?;
        total = total.saturating_add(bytes.len());
        if total > 32 * 1024 * 1024 {
            return Err(local_node_error(root, "local evidence total byte limit"));
        }
        super::reject_duplicate_json_keys(&bytes)
            .map_err(|_| local_node_error(root, "duplicate local evidence JSON key"))?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| local_node_error(root, "malformed local evidence JSON"))?;
        let id_key = if value["kind"] == "local_node_execution_fact" {
            "factId"
        } else if value["kind"] == "verification_attempt" {
            "attemptId"
        } else if value["kind"] == "verification_run_checkpoint"
            || value["kind"] == "verification_execution_checkpoint"
        {
            "checkpointId"
        } else {
            return Err(local_node_error(root, "unknown local evidence kind"));
        };
        if value["schemaVersion"] != 1 || (id_key != "factId" && value["protocolVersion"] != 1) {
            return Err(local_node_error(root, "unknown local evidence schema"));
        }
        let Some(id) = value[id_key].as_str() else {
            return Err(local_node_error(root, "missing local evidence identity"));
        };
        if !valid_sha256_digest(id)
            || !name.ends_with(&format!("{}.json", id.trim_start_matches("sha256:")))
        {
            return Err(local_node_error(
                root,
                "local evidence name/identity mismatch",
            ));
        }
        let mut unsigned = value.clone();
        unsigned
            .as_object_mut()
            .ok_or_else(|| local_node_error(root, "local evidence is not object"))?
            .remove(id_key);
        if cockpit_protocol::digest_json(&unsigned)
            .map_err(|_| local_node_error(root, "local evidence digest failure"))?
            .to_string()
            != id
        {
            return Err(local_node_error(root, "local evidence content mismatch"));
        }
        result.push(value);
    }
    Ok(result)
}

fn local_facts(root: &Path, wi: &str) -> Result<Vec<serde_json::Value>, ObserverError> {
    validate_work_item_id(wi)?;
    let pinned = super::legacy_closeout_source::PinnedRoot::open(root)?;
    let ai = super::evidence_store::open_cap_directory_nofollow_strict(
        &pinned.directory()?,
        ".ai",
        &root.join(".ai"),
    )?;
    let evidence = super::evidence_store::open_cap_directory_nofollow_strict(
        &ai,
        "evidence",
        &root.join(".ai/evidence"),
    )?;
    let admission_name = format!("{wi}.verification-admissions");
    let admission_path = root.join(".ai/evidence").join(&admission_name);
    let Some(admissions) = super::evidence_store::open_optional_cap_directory_nofollow(
        &evidence,
        &admission_name,
        &admission_path,
    )?
    else {
        pinned.require_current()?;
        return Ok(Vec::new());
    };
    let Some(directory) = super::evidence_store::open_optional_cap_directory_nofollow(
        &admissions,
        "local-node-facts",
        &admission_path.join("local-node-facts"),
    )?
    else {
        pinned.require_current()?;
        return Ok(Vec::new());
    };
    let facts = read_local_json_directory(root, &directory, "")?;
    pinned.require_current()?;
    Ok(facts)
}

pub(crate) fn capture_local_node_input(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    command: &cockpit_verification::VerificationCommand,
    executable: Option<&super::execution_context::ResolvedExecutableIdentity>,
    authorized: Option<&(
        super::ReceiptStoreBinding,
        super::VerificationReuseAuthorization,
    )>,
) -> Result<serde_json::Value, ObserverError> {
    let wi = request
        .work_item_id
        .as_deref()
        .ok_or_else(|| local_node_error(root, "local node requires WI"))?;
    let contract_path = work_item_artifact_path(root, wi, "contract.json")?;
    let contract = read_json(&contract_path)?;
    let input = command.input_identity();
    let request_policy = match &request.policy {
        super::RepositoryVerificationPolicy::ProfileAuthorized => {
            serde_json::json!("profile_authorized")
        }
        super::RepositoryVerificationPolicy::NeverReuse => serde_json::json!("never_reuse"),
        super::RepositoryVerificationPolicy::Protected(class) => {
            serde_json::json!({"protected":class})
        }
    };
    let effective_policy = serde_json::to_value(command.reuse_policy())
        .map_err(|_| local_node_error(root, "encode actual reuse policy"))?;
    let profile_authorization=authorized.map(|(binding,authorization)|serde_json::json!({
        "repositoryId":binding.repository_id,"profileDigest":binding.profile_digest,"nodeId":binding.node_id,
        "context":authorization.context,"configFileDigest":authorization.config_file_digest,
        "profileFileDigest":authorization.profile_file_digest,
    }));
    let typed_contract: cockpit_protocol::Contract = serde_json::from_value(contract.clone())
        .map_err(|_| local_node_error(root, "invalid node Contract"))?;
    let policy = super::effective_policy_for_contract(root, &typed_contract)?;
    Ok(
        serde_json::json!({"schemaVersion":1,"workItemId":wi,"repositoryId":repository_id(root),
        "contractDigest":contract_digest(&contract_path)?,"contractExecutionScopeDigest":contract_execution_scope_digest(&contract_path)?,
        "repositorySnapshotDigest":snapshot_digest(snapshot)?,"runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest,
        "declaredInventoryDigest":cockpit_protocol::digest_json(&contract["verification"]).map_err(|_|local_node_error(root,"inventory digest"))?,
        "policyDigest":cockpit_protocol::digest_json(&policy).map_err(|_|local_node_error(root,"policy digest"))?,
        "requestRuntimeDigest":request.runtime_digest,"nodeId":request.node_id,"program":request.program,"args":request.args,"scope":request.scope,
        "stage":request.stage,"runner":request.runner,"baseCommit":request.base_commit,
        "requestPolicy":request_policy,"effectivePolicy":effective_policy,"profileAuthorization":profile_authorization,
        "executionInput":input,"executablePath":executable.map(|e|&e.path),"executableDigest":executable.map(|e|&e.digest),
        "assurance":"self_declared","producer":"native_local"}),
    )
}

fn current_local_node_input(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    let prepared = super::prepare_repository_verification_command(root, request, snapshot)?;
    capture_local_node_input(
        root,
        request,
        snapshot,
        runtime,
        &prepared.command,
        prepared.execution_identity.as_ref(),
        prepared.authorized_binding.as_ref(),
    )
}

fn successful_local_record(record: &serde_json::Value, node: &str, digest: &str) -> bool {
    record["nodeId"] == node
        && record["commandDigest"] == digest
        && record["spawned"] == true
        && record["passed"] == true
        && record["exitCode"] == 0
        && record["timedOut"] == false
        && record["stdoutTruncated"] == false
        && record["stderrTruncated"] == false
        && record["stdout"].is_string()
        && record["stderr"].is_string()
}

pub(crate) fn publish_validated_local_node(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    before: &serde_json::Value,
    receipt: &cockpit_verification::VerificationReceipt,
    execution_id: &str,
) -> Result<(), ObserverError> {
    if !receipt.passed
        || receipt.nodes_executed != 1
        || receipt.nodes_reused != 0
        || receipt.execution_records.len() != 1
        || receipt.results.len() != 1
    {
        return Ok(());
    }
    if matches!(
        &request.policy,
        super::RepositoryVerificationPolicy::Protected(_)
    ) {
        return Ok(());
    }
    if before["requestPolicy"] != "profile_authorized"
        || before["effectivePolicy"] != "reusable"
        || before["profileAuthorization"].is_null()
    {
        return Ok(());
    }
    let after = current_local_node_input(root, request, snapshot, runtime)?;
    if before != &after
        || !local_dependency_reuse_supported(&after["executionInput"])
        || after["executableDigest"].is_null()
        || after["executionInput"]["environmentComplete"] != true
    {
        return Ok(());
    }
    let record = serde_json::to_value(&receipt.execution_records[0])
        .map_err(|_| local_node_error(root, "encode local record"))?;
    let Some(command_digest) = after["executionInput"]["commandDigest"].as_str() else {
        return Ok(());
    };
    if !successful_local_record(&record, &request.node_id, command_digest)
        || !receipt.results[0].passed
        || receipt.results[0].reused
    {
        return Ok(());
    }
    let wi = request
        .work_item_id
        .as_deref()
        .ok_or_else(|| local_node_error(root, "missing WI"))?;
    let mut fact = serde_json::json!({"schemaVersion":1,"kind":"local_node_execution_fact","identity":after,"executionId":execution_id,
        "executionRecord":record,"result":receipt.results[0],"postExecutionIdentityValidated":true,
        "parentAttemptRequired":true,"createdAt":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos,true)});
    let id = cockpit_protocol::digest_json(&fact)
        .map_err(|_| local_node_error(root, "local fact digest"))?;
    fact["factId"] = serde_json::json!(id);
    let pinned = super::legacy_closeout_source::PinnedRoot::open(root)?;
    let directory = local_fact_directory(root, wi, true)?;
    let identity = super::legacy_closeout_source::directory_identity(root, &directory)?;
    let name = format!("{}.json", id.to_string().trim_start_matches("sha256:"));
    let bytes = serde_json::to_vec_pretty(&fact)
        .map_err(|_| local_node_error(root, "encode local fact"))?;
    if bytes.len() as u64 > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES {
        return Err(local_node_error(root, "local node fact byte limit"));
    }
    super::evidence_store::write_cap_immutable(
        &directory,
        &name,
        &root.join(".ai/evidence").join(format!(
            "{wi}.verification-admissions/local-node-facts/{name}"
        )),
        &bytes,
    )?;
    pinned.require_current()?;
    if super::legacy_closeout_source::directory_identity(
        root,
        &local_fact_directory(root, wi, false)?,
    )? != identity
    {
        return Err(local_node_error(
            root,
            "published local fact directory replaced",
        ));
    }
    Ok(())
}

pub(crate) fn local_node_fact_links(
    root: &Path,
    wi: &str,
    records: &serde_json::Value,
) -> Result<serde_json::Value, ObserverError> {
    let facts = local_facts(root, wi)?;
    let mut links = Vec::new();
    for record in records.as_array().into_iter().flatten() {
        let matching = facts
            .iter()
            .filter(|fact| {
                fact["executionRecord"] == *record && fact["postExecutionIdentityValidated"] == true
            })
            .collect::<Vec<_>>();
        if matching.len() == 1 {
            links.push(serde_json::json!({"nodeId":record["nodeId"],"factId":matching[0]["factId"],"executionId":matching[0]["executionId"]}));
        }
    }
    Ok(serde_json::json!(links))
}

fn try_plan_local_node_reuse(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Result<Vec<LocalNodeDecision>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let Some(wi) = requests.first().and_then(|r| r.work_item_id.as_deref()) else {
        return Ok(Vec::new());
    };
    validate_work_item_id(wi)?;
    let pinned = super::legacy_closeout_source::PinnedRoot::open(&root)?;
    let ai = super::evidence_store::open_cap_directory_nofollow_strict(
        &pinned.directory()?,
        ".ai",
        &root.join(".ai"),
    )?;
    let evidence = super::evidence_store::open_cap_directory_nofollow_strict(
        &ai,
        "evidence",
        &root.join(".ai/evidence"),
    )?;
    let parents =
        read_local_json_directory(&root, &evidence, &format!("{wi}.verification-attempt."))?;
    let facts = local_facts(&root, wi)?;
    let blocked = parents
        .iter()
        .filter_map(|p| {
            p.get("supersedesAttemptId")
                .and_then(serde_json::Value::as_str)
        })
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for request in requests {
        if request.work_item_id.as_deref() != Some(wi) || !seen.insert(&request.node_id) {
            return Err(local_node_error(
                &root,
                "mixed or duplicate local node inventory",
            ));
        }
        let expected = current_local_node_input(&root, request, snapshot, runtime)?;
        let mut decision = LocalNodeDecision {
            node_id: request.node_id.clone(),
            reason: "local_node_fact_missing_or_legacy",
            fresh_required: false,
            candidate: None,
        };
        if request.policy == super::RepositoryVerificationPolicy::NeverReuse {
            decision.reason = "never_reuse_requested";
            result.push(decision);
            continue;
        }
        if matches!(
            &request.policy,
            super::RepositoryVerificationPolicy::Protected(_)
        ) {
            decision.reason = "protected_node";
            result.push(decision);
            continue;
        }
        if expected["requestPolicy"] != "profile_authorized"
            || expected["effectivePolicy"] != "reusable"
            || expected["profileAuthorization"].is_null()
        {
            decision.reason = "current_profile_not_authorized";
            result.push(decision);
            continue;
        }
        if expected["executionInput"]["environmentComplete"] != true {
            decision.reason = "platform_or_environment_unproven";
            result.push(decision);
            continue;
        }
        if !local_dependency_reuse_supported(&expected["executionInput"]) {
            decision.reason = "dependencies_unsupported";
            decision.fresh_required = true;
            result.push(decision);
            continue;
        }
        if let Some(reason) = local_causal_gap(&root, &parents, &facts, &expected, own_run) {
            decision.reason = reason;
            decision.fresh_required = true;
            result.push(decision);
            continue;
        }
        let mut matching = parents
            .iter()
            .filter(|p| {
                p["kind"] == "verification_attempt"
                    && local_run_completed(&parents, p, &expected)
                    && p["workItemId"] == wi
                    && p["repositoryId"] == expected["repositoryId"]
                    && p["runtimeDigest"] == expected["runtimeDigest"]
                    && p["runtimeVersion"] == expected["runtimeVersion"]
                    && p["contractDigest"] == expected["contractDigest"]
                    && p["contractExecutionScopeDigest"] == expected["contractExecutionScopeDigest"]
                    && p["repositorySnapshotDigest"] == expected["repositorySnapshotDigest"]
                    && p["commands"]
                        .as_array()
                        .is_some_and(|c| c.iter().any(|c| c["nodeId"] == request.node_id))
            })
            .collect::<Vec<_>>();
        matching.sort_by_key(|parent| parent["attemptId"].as_str().unwrap_or_default().to_owned());
        for parent in matching.into_iter().rev() {
            if parent["schemaVersion"] != VERIFICATION_ATTEMPT_SCHEMA_VERSION
                || parent["protocolVersion"] != 1
                || parent["state"] != "execution_completed"
                || parent["passed"] != true
                || parent["receipt"]["passed"] != true
                || blocked.contains(parent["attemptId"].as_str().unwrap_or_default())
            {
                decision.reason = "parent_terminal_not_reusable";
                break;
            }
            if serde_json::from_value::<cockpit_verification::VerificationReceipt>(
                parent["receipt"].clone(),
            )
            .is_err()
            {
                decision.reason = "parent_typed_receipt_invalid";
                break;
            }
            for key in [
                "workItemId",
                "repositoryId",
                "runtimeVersion",
                "runtimeDigest",
            ] {
                if parent["receipt"][key] != parent[key] {
                    return Err(local_node_error(&root, "parent receipt binding mismatch"));
                }
            }
            let commands = parent["commands"]
                .as_array()
                .ok_or_else(|| local_node_error(&root, "parent commands missing"))?;
            let commands = commands
                .iter()
                .filter(|c| c["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            if commands.len() != 1
                || [
                    "nodeId",
                    "program",
                    "args",
                    "scope",
                    "stage",
                    "runner",
                    "baseCommit",
                ]
                .iter()
                .any(|k| commands[0][*k] != expected[*k])
                || commands[0]["runtimeDigest"] != expected["runtimeDigest"]
                || commands[0]["commandDigest"] != expected["executionInput"]["commandDigest"]
                || commands[0]["timeoutSeconds"] != expected["executionInput"]["timeoutSeconds"]
            {
                decision.reason = "parent_command_descriptor_mismatch";
                break;
            }
            let records = parent["executionRecords"]
                .as_array()
                .ok_or_else(|| local_node_error(&root, "parent records missing"))?;
            let records = records
                .iter()
                .filter(|r| r["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            let results = parent["receipt"]["results"]
                .as_array()
                .ok_or_else(|| local_node_error(&root, "parent results missing"))?;
            let results = results
                .iter()
                .filter(|r| r["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            if records.is_empty()
                && results.len() == 1
                && results[0]["reused"] == true
                && results[0]["passed"] == true
            {
                continue;
            }
            if records.len() != 1
                || results.len() != 1
                || results[0]["passed"] != true
                || results[0]["reused"] != false
            {
                decision.reason = "parent_node_inventory_invalid";
                break;
            }
            if !successful_local_record(
                records[0],
                &request.node_id,
                expected["executionInput"]["commandDigest"]
                    .as_str()
                    .unwrap_or_default(),
            ) {
                decision.reason = "execution_record_not_exact_success";
                break;
            }
            if !local_parent_inventory_valid(parent) {
                decision.reason = "parent_inventory_not_complete_success";
                break;
            }
            if parent["localNodeLinkState"] != "available" {
                decision.reason = "local_fact_links_unavailable";
                break;
            }
            let linked = parent["nodeExecutionFacts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|l| l["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            if linked.len() != 1 {
                decision.reason = "local_node_fact_missing_or_legacy";
                break;
            }
            let chosen = facts
                .iter()
                .filter(|f| f["factId"] == linked[0]["factId"])
                .collect::<Vec<_>>();
            if chosen.len() != 1
                || chosen[0]["identity"] != expected
                || chosen[0]["postExecutionIdentityValidated"] != true
                || chosen[0]["parentAttemptRequired"] != true
                || chosen[0]["schemaVersion"] != 1
                || chosen[0]["executionRecord"] != *records[0]
                || chosen[0]["result"] != *results[0]
                || !local_receipt_records_match(parent)
            {
                decision.reason = "local_node_fact_identity_mismatch";
                break;
            }
            if chosen[0]["executionId"] != linked[0]["executionId"]
                || !local_fact_has_execution_pair(&parents, chosen[0], &expected)
            {
                decision.reason = "local_execution_checkpoint_pair_unproven";
                break;
            }
            if !local_historical_parent_reuse_valid(
                &parents,
                &facts,
                parent,
                &mut BTreeSet::new(),
                0,
            ) {
                decision.reason = "local_parent_reused_history_unproven";
                break;
            }
            decision.reason = "fresh_local_node_exact_binding";
            decision.candidate = Some(LocalNodeCandidate {
                execution_id: chosen[0]["executionId"]
                    .as_str()
                    .filter(|id| valid_sha256_digest(id))
                    .ok_or_else(|| {
                        local_node_error(&root, "physical execution association missing")
                    })?
                    .into(),
                node_id: request.node_id.clone(),
                parent_attempt_id: parent["attemptId"]
                    .as_str()
                    .ok_or_else(|| local_node_error(&root, "parent attempt identity"))?
                    .into(),
                fact_id: chosen[0]["factId"]
                    .as_str()
                    .ok_or_else(|| local_node_error(&root, "node fact identity"))?
                    .into(),
                parent_receipt: parent["receipt"].clone(),
            });
            break;
        }
        if decision.candidate.is_none() && decision.reason != "local_node_fact_missing_or_legacy" {
            decision.fresh_required = true;
        }
        result.push(decision);
    }
    pinned.require_current()?;
    Ok(result)
}

pub fn require_local_node_candidates_current(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    used: &[LocalNodeCandidate],
) -> Result<(), ObserverError> {
    require_local_node_candidates_current_in_run(root, requests, snapshot, runtime, used, None)
}
pub fn require_local_node_candidates_current_in_run(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    used: &[LocalNodeCandidate],
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Result<(), ObserverError> {
    let current = match try_plan_local_node_reuse(root, requests, snapshot, runtime, own_run) {
        Ok(plan) => plan,
        Err(_) => return Err(local_node_error(root, "current local evidence unavailable")),
    };
    for old in used {
        let now = current
            .iter()
            .find(|d| d.node_id == old.node_id)
            .and_then(|d| d.candidate.as_ref());
        if !now.is_some_and(|n| {
            n.parent_attempt_id == old.parent_attempt_id && n.fact_id == old.fact_id
        }) {
            return Err(local_node_error(
                root,
                "local node candidate changed after planning",
            ));
        }
    }
    Ok(())
}

pub fn reuse_local_node_with_task_authorization(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    candidate: &LocalNodeCandidate,
) -> Result<Option<RepositoryVerificationRun>, ObserverError> {
    reuse_local_node_in_run_with_task_authorization(root, request, runtime, caller, candidate, None)
}
pub fn reuse_local_node_in_run_with_task_authorization(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    candidate: &LocalNodeCandidate,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Result<Option<RepositoryVerificationRun>, ObserverError> {
    let reuse_started = std::time::Instant::now();
    super::task_authorization::require_declared_task_command(root, request, runtime, caller)?;
    let snapshot = cockpit_git::GitRepository::discover(root)
        .and_then(|g| g.snapshot())
        .map_err(|error| local_node_error(root, &error.to_string()))?;
    super::require_verification_preconditions_with_caller(
        root,
        request
            .work_item_id
            .as_deref()
            .ok_or_else(|| local_node_error(root, "local reuse WI missing"))?,
        runtime,
        &snapshot,
        caller,
    )?;
    if require_local_node_candidates_current_in_run(
        root,
        std::slice::from_ref(request),
        &snapshot,
        runtime,
        std::slice::from_ref(candidate),
        own_run,
    )
    .is_err()
    {
        return Ok(None);
    }
    let mut receipt: cockpit_verification::VerificationReceipt =
        serde_json::from_value(candidate.parent_receipt.clone())
            .map_err(|_| local_node_error(root, "typed local parent receipt"))?;
    receipt.results.retain(|r| r.node_id == request.node_id);
    if receipt.results.len() != 1 || !receipt.results[0].passed {
        return Err(local_node_error(root, "local parent result changed"));
    }
    let result = &mut receipt.results[0];
    result.reused = true;
    result.action = cockpit_verification::PlannedAction::Reuse;
    result.state = cockpit_verification::PlannedState::Fresh;
    result.reason = "fresh_local_node_exact_binding".into();
    result.satisfied_by = cockpit_verification::PlannedSatisfaction::ReusedReceipt;
    result.receipt_id = Some(candidate.fact_id.clone());
    receipt.execution_records.clear();
    receipt.receipt_candidates.clear();
    receipt.nodes_planned = 1;
    receipt.nodes_executed = 0;
    receipt.nodes_reused = 1;
    receipt.processes_spawned = 0;
    receipt.max_concurrent_processes = 0;
    receipt.process_spawn_failures = 0;
    receipt.rerun_stale = 0;
    receipt.rerun_unknown = 0;
    receipt.protected_nodes_executed = 0;
    receipt.protected_nodes_skipped = 0;
    receipt.git_calls = snapshot.git_calls;
    receipt.files_read = snapshot.files_read;
    receipt.files_hashed = snapshot.files_hashed;
    receipt.planning_elapsed_ms = reuse_started.elapsed().as_millis();
    receipt.execution_elapsed_ms = 0;
    receipt.elapsed_ms = receipt.planning_elapsed_ms;
    receipt.plan_receipt = None;
    receipt.cost_observation = None;
    Ok(Some(RepositoryVerificationRun {
        receipt,
        final_snapshot: snapshot,
    }))
}

pub fn plan_local_node_reuse(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<Vec<LocalNodeDecision>, ObserverError> {
    match try_plan_local_node_reuse(root, requests, snapshot, runtime, None) {
        Ok(plan) => Ok(plan),
        Err(_) => Ok(requests
            .iter()
            .map(|r| LocalNodeDecision {
                node_id: r.node_id.clone(),
                reason: "local_store_or_identity_unknown",
                fresh_required: true,
                candidate: None,
            })
            .collect()),
    }
}

#[derive(Clone, Debug)]
pub struct LocalVerificationRunIdentity {
    root: PathBuf,
    run_id: String,
}
#[derive(Clone, Copy)]
pub struct LocalNodeExecutionContext<'a> {
    pub own_run: Option<&'a LocalVerificationRunIdentity>,
    pub force_fresh: bool,
}
pub struct LocalRunAttemptWrite<'a> {
    pub state: &'a str,
    pub diagnostic: Option<(&'a str, &'a str)>,
    pub receipt: Option<&'a serde_json::Value>,
    pub supersedes: Option<&'a str>,
}

fn local_observation_matches(value: &serde_json::Value, expected: &serde_json::Value) -> bool {
    [
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
        "contractDigest",
        "contractExecutionScopeDigest",
        "repositorySnapshotDigest",
    ]
    .iter()
    .all(|k| value[*k] == expected[*k])
        && value["commands"]
            .as_array()
            .is_some_and(|commands| commands.iter().any(|c| c["nodeId"] == expected["nodeId"]))
}

fn local_parent_inventory_valid(parent: &serde_json::Value) -> bool {
    if parent["kind"] != "verification_attempt"
        || parent["schemaVersion"] != VERIFICATION_ATTEMPT_SCHEMA_VERSION
        || parent["protocolVersion"] != 1
        || parent["state"] != "execution_completed"
        || parent["passed"] != true
        || parent["receipt"]["passed"] != true
        || !local_receipt_records_match(parent)
        || serde_json::from_value::<cockpit_verification::VerificationReceipt>(
            parent["receipt"].clone(),
        )
        .is_err()
        || [
            "workItemId",
            "repositoryId",
            "runtimeVersion",
            "runtimeDigest",
        ]
        .iter()
        .any(|k| parent[*k] != parent["receipt"][*k])
    {
        return false;
    }
    let (Some(commands), Some(records), Some(results)) = (
        parent["commands"].as_array(),
        parent["executionRecords"].as_array(),
        parent["receipt"]["results"].as_array(),
    ) else {
        return false;
    };
    let command_ids = commands
        .iter()
        .filter_map(|c| c["nodeId"].as_str())
        .collect::<BTreeSet<_>>();
    let record_ids = records
        .iter()
        .filter_map(|r| r["nodeId"].as_str())
        .collect::<BTreeSet<_>>();
    let result_ids = results
        .iter()
        .filter_map(|r| r["nodeId"].as_str())
        .collect::<BTreeSet<_>>();
    !commands.is_empty()
        && command_ids.len() == commands.len()
        && result_ids == command_ids
        && results.len() == commands.len()
        && record_ids.len() == records.len()
        && record_ids.is_subset(&command_ids)
        && parent["receipt"]["nodesPlanned"] == serde_json::json!(commands.len())
        && parent["receipt"]["nodesExecuted"] == serde_json::json!(records.len())
        && parent["receipt"]["nodesReused"]
            == serde_json::json!(results.iter().filter(|r| r["reused"] == true).count())
        && parent["processesSpawned"] == serde_json::json!(records.len())
        && parent["receipt"]["processesSpawned"] == parent["processesSpawned"]
        && records.iter().all(|r| {
            successful_local_record(
                r,
                r["nodeId"].as_str().unwrap_or_default(),
                r["commandDigest"].as_str().unwrap_or_default(),
            ) && commands
                .iter()
                .filter(|c| c["nodeId"] == r["nodeId"] && c["commandDigest"] == r["commandDigest"])
                .count()
                == 1
        })
        && results.iter().all(|r| {
            r["passed"] == true
                && r["protected"] == false
                && r["timedOut"] == false
                && r["outputTruncated"] == false
                && match r["reused"].as_bool() {
                    Some(false) => {
                        records
                            .iter()
                            .filter(|record| record["nodeId"] == r["nodeId"])
                            .count()
                            == 1
                    }
                    Some(true) => {
                        !records.iter().any(|record| record["nodeId"] == r["nodeId"])
                            && r["receiptId"].as_str().is_some_and(valid_sha256_digest)
                    }
                    None => false,
                }
        })
}

fn local_run_parent_binding_matches(
    observation: &serde_json::Value,
    parent: &serde_json::Value,
) -> bool {
    if [
        "runId",
        "workItemId",
        "repositoryId",
        "runtimeDigest",
        "runtimeVersion",
        "contractDigest",
        "contractExecutionScopeDigest",
        "repositorySnapshotDigest",
    ]
    .iter()
    .any(|key| observation[*key] != parent[*key])
    {
        return false;
    }
    let Some(commands) = observation["commands"].as_array() else {
        return false;
    };
    let mut stripped = Vec::new();
    for command in commands {
        let Some(mut command) = command.as_object().cloned() else {
            return false;
        };
        command.remove("plannedNode");
        stripped.push(serde_json::Value::Object(command));
    }
    serde_json::json!(stripped) == parent["commands"]
}

fn local_run_completed(
    catalog: &[serde_json::Value],
    parent: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    let Some(run_id) = parent["runId"].as_str() else {
        return true;
    };
    if !valid_sha256_digest(run_id) {
        return false;
    }
    let observations = catalog
        .iter()
        .filter(|o| {
            o["kind"] == "verification_run_checkpoint"
                && o["runId"] == run_id
                && local_observation_matches(o, expected)
        })
        .collect::<Vec<_>>();
    observations
        .iter()
        .any(|o| o["state"] == "run_prepared" && local_run_parent_binding_matches(o, parent))
        && observations.iter().any(|o| {
            o["state"] == "run_completed"
                && o["parentAttemptId"] == parent["attemptId"]
                && local_run_parent_binding_matches(o, parent)
        })
        && !observations
            .iter()
            .any(|o| o["state"] != "run_prepared" && o["state"] != "run_completed")
        && !catalog.iter().any(|o| {
            o["kind"] == "verification_attempt"
                && o["runId"] == run_id
                && local_observation_matches(o, expected)
                && o["state"] != "execution_completed"
        })
}

fn local_causal_gap(
    root: &Path,
    catalog: &[serde_json::Value],
    facts: &[serde_json::Value],
    expected: &serde_json::Value,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Option<&'static str> {
    let related = catalog
        .iter()
        .filter(|o| local_observation_matches(o, expected))
        .collect::<Vec<_>>();
    let blocked = related
        .iter()
        .filter_map(|o| o["supersedesAttemptId"].as_str())
        .collect::<BTreeSet<_>>();
    let completed = related
        .iter()
        .copied()
        .filter(|o| {
            local_parent_inventory_valid(o)
                && !blocked.contains(o["attemptId"].as_str().unwrap_or_default())
                && local_run_completed(catalog, o, expected)
        })
        .collect::<Vec<_>>();
    for observation in &related {
        match observation["kind"].as_str() {
            Some("verification_attempt") => {
                if observation["state"] != "execution_completed"
                    || observation["passed"] != true
                    || blocked.contains(observation["attemptId"].as_str().unwrap_or_default())
                {
                    return Some("local_terminal_failure");
                }
                if !local_parent_inventory_valid(observation) {
                    return Some("local_parent_inventory_invalid");
                }
            }
            Some("verification_run_checkpoint") => {
                let Some(run_id) = observation["runId"]
                    .as_str()
                    .filter(|id| valid_sha256_digest(id))
                else {
                    return Some("local_run_identity_unavailable");
                };
                if observation["state"] != "run_prepared" && observation["state"] != "run_completed"
                {
                    return Some("local_run_interrupted");
                }
                let is_own = own_run.is_some_and(|own| own.root == root && own.run_id == run_id);
                if !is_own && !completed.iter().any(|parent| parent["runId"] == run_id) {
                    return Some("local_run_unresolved");
                }
            }
            Some("verification_execution_checkpoint") => {
                let Some(execution_id) = observation["executionId"]
                    .as_str()
                    .filter(|id| valid_sha256_digest(id))
                else {
                    return Some("local_execution_identity_unavailable");
                };
                if observation["state"] != "execution_prepared"
                    && observation["state"] != "node_execution_completed"
                {
                    return Some("local_execution_unavailable");
                }
                if observation["state"] == "node_execution_completed"
                    && observation["receipt"]["passed"] != true
                {
                    return Some("local_execution_failed");
                }
                let resolved = completed.iter().any(|parent| {
                    parent["localNodeLinkState"] == "available"
                        && parent["nodeExecutionFacts"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|link| {
                                link["nodeId"] == expected["nodeId"]
                                    && link["executionId"] == execution_id
                                    && facts.iter().any(|fact| {
                                        fact["factId"] == link["factId"]
                                            && fact["executionId"] == execution_id
                                            && fact["identity"] == *expected
                                            && parent["executionRecords"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .any(|record| *record == fact["executionRecord"])
                                            && local_fact_has_execution_pair(
                                                catalog, fact, expected,
                                            )
                                    })
                            })
                });
                if !resolved {
                    return Some("local_execution_unresolved");
                }
            }
            _ => return Some("local_observation_kind_unknown"),
        }
    }
    None
}

fn local_dependency_reuse_supported(input: &serde_json::Value) -> bool {
    input["dependencies"].as_array().is_some_and(Vec::is_empty)
}
#[cfg(all(test, unix))]
mod local_reuse_dependency_guard_tests {
    use super::*;
    #[test]
    fn actual_dependency_graph_success_is_not_upstream_reuse_proof() {
        use cockpit_verification::{VerificationCommand, VerificationReusePolicy, execute_bounded};
        let upstream = VerificationCommand::new(
            "upstream",
            "/bin/sh",
            vec!["-c".into(), "printf upstream".into()],
            VerificationReusePolicy::NeverReuse,
        )
        .with_cleared_environment()
        .with_timeout_seconds(3);
        let target = VerificationCommand::new(
            "target",
            "/bin/sh",
            vec!["-c".into(), "printf target".into()],
            VerificationReusePolicy::NeverReuse,
        )
        .with_cleared_environment()
        .with_dependencies(vec!["upstream".into()])
        .with_timeout_seconds(3);
        let same = target.input_identity();
        let candidate = target.input_identity();
        assert_eq!(same, candidate);
        let receipt =
            execute_bounded(vec![upstream, target], 1).expect("real bounded dependency execution");
        assert!(receipt.passed);
        assert_eq!(receipt.processes_spawned, 2);
        assert_eq!(receipt.execution_records.len(), 2);
        assert!(
            receipt
                .execution_records
                .iter()
                .all(|r| r.spawned && r.exit_code == Some(0) && !r.timed_out)
        );
        assert!(!local_dependency_reuse_supported(
            &serde_json::to_value(same).unwrap()
        ));
        for unsupported in [
            serde_json::json!({}),
            serde_json::json!({"dependencies":null}),
            serde_json::json!({"dependencies":"unknown"}),
        ] {
            assert!(!local_dependency_reuse_supported(&unsupported));
        }
        assert!(
            !local_dependency_reuse_supported(&serde_json::to_value(candidate).unwrap()),
            "equal upstream IDs are not a complete physical dependency proof"
        );
    }
}

fn local_fact_has_execution_pair(
    catalog: &[serde_json::Value],
    fact: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    let Some(id) = fact["executionId"]
        .as_str()
        .filter(|id| valid_sha256_digest(id))
    else {
        return false;
    };
    if fact["identity"] != *expected
        || fact["postExecutionIdentityValidated"] != true
        || fact["parentAttemptRequired"] != true
    {
        return false;
    }
    let observations = catalog
        .iter()
        .filter(|o| o["kind"] == "verification_execution_checkpoint" && o["executionId"] == id)
        .collect::<Vec<_>>();
    let mut prepared = false;
    let mut completed = false;
    for observation in observations {
        if observation["commands"]
            .as_array()
            .is_none_or(|commands| commands.len() != 1)
            || !local_observation_matches(observation, expected)
            || !local_command_matches_identity(observation, expected)
        {
            return false;
        }
        match observation["state"].as_str() {
            Some("execution_prepared") => prepared = true,
            Some("node_execution_completed") => {
                if local_checkpoint_is_pure_reuse(observation, expected) {
                    continue;
                }
                let Some(records) = observation["executionRecords"].as_array() else {
                    return false;
                };
                let Some(results) = observation["receipt"]["results"].as_array() else {
                    return false;
                };
                if observation["receipt"]["passed"] != true
                    || records.len() != 1
                    || records[0] != fact["executionRecord"]
                    || observation["receipt"]["executionRecords"] != observation["executionRecords"]
                    || results.len() != 1
                    || results[0]["reused"] != false
                    || ![
                        "nodeId",
                        "passed",
                        "protected",
                        "outputDigest",
                        "outputTruncated",
                        "timedOut",
                    ]
                    .iter()
                    .all(|key| results[0][*key] == fact["result"][*key])
                {
                    return false;
                }
                completed = true;
            }
            _ => return false,
        }
    }
    prepared && completed
}

fn local_command_matches_identity(
    observation: &serde_json::Value,
    identity: &serde_json::Value,
) -> bool {
    let Some(commands) = observation["commands"].as_array() else {
        return false;
    };
    let matches = commands
        .iter()
        .filter(|c| c["nodeId"] == identity["nodeId"])
        .collect::<Vec<_>>();
    matches.len() == 1
        && [
            "nodeId",
            "program",
            "args",
            "scope",
            "stage",
            "runner",
            "baseCommit",
        ]
        .iter()
        .all(|key| matches[0][*key] == identity[*key])
        && matches[0]["runtimeDigest"] == identity["runtimeDigest"]
        && matches[0]["commandDigest"] == identity["executionInput"]["commandDigest"]
        && matches[0]["timeoutSeconds"] == identity["executionInput"]["timeoutSeconds"]
}

fn local_receipt_records_match(parent: &serde_json::Value) -> bool {
    match parent["receipt"].get("executionRecords") {
        None => parent["executionRecords"]
            .as_array()
            .is_some_and(Vec::is_empty),
        Some(records) => records.is_array() && parent["executionRecords"] == *records,
    }
}

fn local_historical_parent_reuse_valid(
    catalog: &[serde_json::Value],
    facts: &[serde_json::Value],
    parent: &serde_json::Value,
    stack: &mut BTreeSet<String>,
    depth: usize,
) -> bool {
    local_historical_parent_reuse_valid_bounded(catalog, facts, parent, stack, depth, &mut 256)
}

fn local_historical_parent_reuse_valid_bounded(
    catalog: &[serde_json::Value],
    facts: &[serde_json::Value],
    parent: &serde_json::Value,
    stack: &mut BTreeSet<String>,
    depth: usize,
    remaining: &mut usize,
) -> bool {
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    let Some(parent_id) = parent["attemptId"]
        .as_str()
        .filter(|id| valid_sha256_digest(id))
    else {
        return false;
    };
    if depth >= 16 || !stack.insert(parent_id.to_owned()) {
        return false;
    }
    let valid = local_parent_inventory_valid(parent)
        && parent["receipt"]["results"]
            .as_array()
            .is_some_and(|results| {
                results
                    .iter()
                    .filter(|r| r["reused"] == true)
                    .all(|result| {
                        let referenced = facts
                            .iter()
                            .filter(|f| f["factId"] == result["receiptId"])
                            .collect::<Vec<_>>();
                        if referenced.len() != 1 {
                            return false;
                        }
                        let fact = referenced[0];
                        let identity = &fact["identity"];
                        if !local_observation_matches(parent, identity)
                            || !local_command_matches_identity(parent, identity)
                            || identity["producer"] != "native_local"
                            || identity["assurance"] != "self_declared"
                            || identity["requestPolicy"] != "profile_authorized"
                            || identity["effectivePolicy"] != "reusable"
                            || !local_historical_profile_binding_valid(identity)
                            || identity["executionInput"]["environmentComplete"] != true
                            || !local_dependency_reuse_supported(&identity["executionInput"])
                            || !successful_local_record(
                                &fact["executionRecord"],
                                identity["nodeId"].as_str().unwrap_or_default(),
                                identity["executionInput"]["commandDigest"]
                                    .as_str()
                                    .unwrap_or_default(),
                            )
                            || fact["result"]["reused"] != false
                            || !local_fact_has_execution_pair(catalog, fact, identity)
                            || ![
                                "nodeId",
                                "passed",
                                "protected",
                                "outputDigest",
                                "outputTruncated",
                                "timedOut",
                            ]
                            .iter()
                            .all(|key| result[*key] == fact["result"][*key])
                        {
                            return false;
                        }
                        let original = catalog
                            .iter()
                            .filter(|p| {
                                p["kind"] == "verification_attempt"
                                    && p["nodeExecutionFacts"].as_array().is_some_and(|links| {
                                        links.iter().any(|link| {
                                            link["factId"] == fact["factId"]
                                                && link["executionId"] == fact["executionId"]
                                        })
                                    })
                            })
                            .collect::<Vec<_>>();
                        if original.iter().any(|p| {
                            catalog
                                .iter()
                                .any(|other| other["supersedesAttemptId"] == p["attemptId"])
                        }) {
                            return false;
                        }
                        original.iter().any(|source| {
                            local_observation_matches(source, identity)
                                && local_command_matches_identity(source, identity)
                                && local_run_completed(catalog, source, identity)
                                && source["executionRecords"]
                                    .as_array()
                                    .is_some_and(|records| {
                                        records
                                            .iter()
                                            .filter(|record| **record == fact["executionRecord"])
                                            .count()
                                            == 1
                                    })
                                && source["receipt"]["results"]
                                    .as_array()
                                    .is_some_and(|results| {
                                        results
                                            .iter()
                                            .filter(|r| {
                                                r["nodeId"] == identity["nodeId"]
                                                    && **r == fact["result"]
                                            })
                                            .count()
                                            == 1
                                    })
                                && local_historical_parent_reuse_valid_bounded(
                                    catalog,
                                    facts,
                                    source,
                                    stack,
                                    depth + 1,
                                    remaining,
                                )
                        })
                    })
            });
    stack.remove(parent_id);
    valid
}

pub(crate) fn local_profile_cache_requires_fresh(
    root: &Path,
    expected: &serde_json::Value,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> bool {
    let check = || -> Result<bool, ObserverError> {
        let wi = expected["workItemId"]
            .as_str()
            .ok_or_else(|| local_node_error(root, "local profile guard WI missing"))?;
        let pinned = super::legacy_closeout_source::PinnedRoot::open(root)?;
        let ai = super::evidence_store::open_cap_directory_nofollow_strict(
            &pinned.directory()?,
            ".ai",
            &root.join(".ai"),
        )?;
        let evidence = super::evidence_store::open_cap_directory_nofollow_strict(
            &ai,
            "evidence",
            &root.join(".ai/evidence"),
        )?;
        let catalog =
            read_local_json_directory(root, &evidence, &format!("{wi}.verification-attempt."))?;
        let facts = local_facts(root, wi)?;
        let fresh = local_causal_gap(root, &catalog, &facts, expected, own_run).is_some()
            || facts.iter().any(|fact| {
                fact["identity"] == *expected
                    && !local_fact_has_execution_pair(&catalog, fact, expected)
            });
        pinned.require_current()?;
        Ok(fresh)
    };
    check().unwrap_or(true)
}

fn local_historical_profile_binding_valid(identity: &serde_json::Value) -> bool {
    let authorization = &identity["profileAuthorization"];
    let Ok(context) = serde_json::from_value::<cockpit_evidence::EvidenceContext>(
        authorization["context"].clone(),
    ) else {
        return false;
    };
    authorization["repositoryId"] == identity["repositoryId"]
        && authorization["nodeId"] == identity["nodeId"]
        && ["profileDigest", "configFileDigest", "profileFileDigest"]
            .iter()
            .all(|key| {
                authorization[*key]
                    .as_str()
                    .is_some_and(valid_sha256_digest)
            })
        && authorization["profileDigest"] == context.profile_digest
        && identity["repositorySnapshotDigest"] == context.content_digest
}

fn local_checkpoint_is_pure_reuse(
    observation: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    let receipt = &observation["receipt"];
    observation["kind"] == "verification_execution_checkpoint"
        && observation["state"] == "node_execution_completed"
        && observation["commands"]
            .as_array()
            .is_some_and(|commands| commands.len() == 1)
        && local_observation_matches(observation, expected)
        && local_command_matches_identity(observation, expected)
        && serde_json::from_value::<cockpit_verification::VerificationReceipt>(receipt.clone())
            .is_ok()
        && local_receipt_records_match(observation)
        && observation["executionRecords"]
            .as_array()
            .is_some_and(Vec::is_empty)
        && receipt["passed"] == true
        && receipt["nodesPlanned"] == 1
        && receipt["nodesExecuted"] == 0
        && receipt["nodesReused"] == 1
        && receipt["processesSpawned"] == 0
        && receipt["results"].as_array().is_some_and(|results| {
            results.len() == 1
                && results[0]["nodeId"] == expected["nodeId"]
                && results[0]["passed"] == true
                && results[0]["reused"] == true
                && results[0]["protected"] == false
                && results[0]["timedOut"] == false
                && results[0]["outputTruncated"] == false
                && results[0]["receiptId"]
                    .as_str()
                    .is_some_and(valid_sha256_digest)
        })
}

pub(crate) fn local_unbound_profile_cache_requires_fresh(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
) -> bool {
    let check = || -> Result<bool, ObserverError> {
        let Some(wi) = request.work_item_id.as_deref() else {
            return Ok(false);
        };
        let pinned = super::legacy_closeout_source::PinnedRoot::open(root)?;
        let ai = super::evidence_store::open_cap_directory_nofollow_strict(
            &pinned.directory()?,
            ".ai",
            &root.join(".ai"),
        )?;
        let evidence = super::evidence_store::open_cap_directory_nofollow_strict(
            &ai,
            "evidence",
            &root.join(".ai/evidence"),
        )?;
        let contract = work_item_artifact_path(root, wi, "contract.json")?;
        let source = snapshot_digest(snapshot)?.to_string();
        let contract_id = contract_digest(&contract)?.to_string();
        let scope_id = contract_execution_scope_digest(&contract)?.to_string();
        let repository = repository_id(root).to_string();
        let matches = |value: &serde_json::Value| {
            value["workItemId"] == wi
                && value["repositoryId"] == repository
                && value["runtimeDigest"] == request.runtime_digest
                && value["repositorySnapshotDigest"] == source
                && value["contractDigest"] == contract_id
                && value["contractExecutionScopeDigest"] == scope_id
        };
        let catalog =
            read_local_json_directory(root, &evidence, &format!("{wi}.verification-attempt."))?;
        let facts = local_facts(root, wi)?;
        let fresh = catalog.iter().any(|v| {
            matches(v)
                && v["commands"].as_array().is_some_and(|commands| {
                    commands
                        .iter()
                        .any(|command| command["nodeId"] == request.node_id)
                })
        }) || facts
            .iter()
            .any(|v| matches(&v["identity"]) && v["identity"]["nodeId"] == request.node_id);
        pinned.require_current()?;
        Ok(fresh)
    };
    check().unwrap_or(true)
}

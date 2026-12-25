#[path = "activation_source_rule.rs"]
mod activation_source_rule;
#[path = "scaffold_start_rule.rs"]
mod scaffold_start_rule;

use super::*;
use crate::WorkItemScaffoldDisposition;
use activation_source_rule::{ActivationSourceRoute, activation_source_route};
use scaffold_start_rule::{may_resume_scaffold, native_scaffold_is_complete};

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
    start_work_item_with_options_internal(
        root,
        &super::super::WorkItemStartDeclaration {
            work_item_id,
            intent,
            goal,
            scope,
            options,
            sources: &[],
            prepare: false,
        },
        None,
        None,
    )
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
        &super::super::WorkItemStartDeclaration {
            work_item_id,
            intent,
            goal,
            scope,
            options,
            sources: &[],
            prepare: false,
        },
        Some(runtime),
        None,
    )
}

pub fn start_work_item_with_synced_scope(
    root: &Path,
    declaration: &crate::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
    policy: &crate::governance::managed_project_effect::ConfiguredObjectPolicySession,
) -> Result<LifecycleReceipt, ObserverError> {
    start_work_item_with_options_internal(root, declaration, Some(runtime), Some(policy))
}

fn start_work_item_with_options_internal(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    runtime: Option<&RuntimeContext>,
    scope_policy: Option<&crate::governance::managed_project_effect::ConfiguredObjectPolicySession>,
) -> Result<LifecycleReceipt, ObserverError> {
    let super::super::WorkItemStartDeclaration {
        work_item_id,
        intent,
        goal,
        scope,
        options,
        sources,
        ..
    } = *declaration;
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
    let _scope =
        crate::governance::managed_project_effect::contract_scope_policy::check_declared_scope(
            root,
            crate::repository_id(root).as_str(),
            options
                .deliverable
                .as_ref()
                .and_then(|item| item.requested_operation()),
            options.task_authorization.as_ref(),
            scope_policy,
            false,
        )?;
    let recovery_continuation = recovery_scaffold_exists(root, work_item_id);
    let mut start_advisory =
        work_item_start_advisory_with_mode(root, work_item_id, recovery_continuation)?;
    if resumable_scaffold_intent(root, work_item_id) {
        let interrupted_item = format!("active_work_item_exists:{work_item_id}");
        start_advisory
            .conflicts
            .retain(|conflict| conflict != &interrupted_item);
    }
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
        sources,
        state: ActiveWorkItemSummaryState::ImplementationActive,
        development_base: development_base.as_ref(),
        runtime,
        scope_policy,
    };
    let activation = activate_not_ready_scaffold(root, &scaffold)?;
    if activation.is_none() {
        create_work_item_scaffold(root, &scaffold)?;
    }
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    start_advisory.execution_checklist = Some(
        super::super::execution_checklist::read_execution_checklist(root, &contract_path),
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
        cleanup_discovery: None,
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
        super::super::status_projection::repository_readiness_for_start(&root)?;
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
        super::super::recovery_predecessor_lineage_for_candidate(&root, work_item_id)?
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
        continuation: None,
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
        let value = match read_json(&path) {
            Ok(value) => value,
            Err(error) if active => return Err(error),
            Err(_) => {
                let Some(work_item_id) = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_suffix(".contract.json"))
                else {
                    continue;
                };
                if let Some(committed) =
                    super::super::committed_archive_scope_record(root, work_item_id)
                {
                    committed
                } else {
                    continue;
                }
            }
        };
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
        &super::super::WorkItemStartDeclaration {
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
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    start_work_item_with_preparation_and_caller(root, declaration, runtime, None)
}

pub fn start_work_item_with_preparation_and_caller(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    start_work_item_with_preparation_and_cleanup_discovery(
        root,
        declaration,
        runtime,
        caller,
        &|_| {},
    )
}

fn prepared_start_continuation(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
) -> serde_json::Value {
    let options = declaration.options;
    let mut arguments = serde_json::json!({
        "workItemId": declaration.work_item_id,
        "intent": declaration.intent,
        "goal": declaration.goal,
        "scope": declaration.scope,
        "outOfScope": options.out_of_scope,
        "risk": options.risk,
        "authority": options.authority,
        "acceptanceCriteria": options.acceptance_criteria,
        "requiredEvidenceClasses": options.required_evidence_classes,
        "verification": options.verification_commands,
        "sources": declaration.sources,
        "scenarioCoverage": options.scenario_coverage,
        "prepare": true
    });
    if let Some(deliverable) = &options.deliverable {
        arguments["deliverable"] = serde_json::json!(deliverable.to_string());
    }
    if let Some(policy) = &options.task_authorization {
        arguments["taskAuthorization"] = serde_json::json!(policy);
    }
    if let Some(policy) = &options.development_review {
        arguments["developmentReview"] = serde_json::json!(policy);
    }
    serde_json::json!({
        "action": "resume_prepared_start",
        "condition": "Complete current preflight and any required review; do not recreate the Work Item.",
        "requiresCurrentTaskCaller": options.task_authorization.is_some(),
        "cli": {
            "argv": ["checkpoint", "--repo", root, "--id", declaration.work_item_id],
            "taskCallerFlag": "--task-caller",
            "preflight": {
                "argv": [
                    "preflight", "--repo", root, "--contract",
                    format!(".ai/work-items/active/{}.contract.json", declaration.work_item_id)
                ],
                "taskCallerFlag": "--task-caller"
            }
        },
        "mcp": {
            "tool": "work_item_start",
            "arguments": arguments,
            "preflight": {
                "tool": "preflight",
                "arguments": {"contract": format!(".ai/work-items/active/{}.contract.json", declaration.work_item_id)}
            }
        }
    })
}

fn resume_uncheckpointed_start(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
) -> Result<Option<LifecycleReceipt>, ObserverError> {
    let super::super::WorkItemStartDeclaration {
        work_item_id,
        intent,
        goal,
        scope,
        options,
        sources,
        prepare,
    } = declaration;
    if !*prepare {
        return Ok(None);
    }
    validate_work_item_id(work_item_id)?;
    if resumable_scaffold_intent(root, work_item_id) {
        return Ok(None);
    }
    let active = root.join(".ai/work-items/active");
    let path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    if !path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
        || !summary_path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file())
    {
        return Ok(None);
    }
    let summary = read_json(&summary_path)?;
    if summary["state"].as_str() != Some(ActiveWorkItemSummaryState::ImplementationActive.as_str())
        || summary["checkpointCount"] != 0
    {
        return Ok(None);
    }
    let contract = read_json(&path)?;
    let repository = repository_id(root).to_string();
    let policy = &contract["governanceProfile"];
    let expected = serde_json::json!({
        "workItemId": work_item_id,
        "intent": intent,
        "goal": goal,
        "scope": scope,
        "outOfScope": options.out_of_scope,
        "risk": options.risk,
        "authority": options.authority,
        "acceptanceCriteria": options.acceptance_criteria,
        "requiredEvidenceClasses": options.required_evidence_classes,
        "verification": verification_commands(root, options),
        "sources": sources
    });
    let declaration_matches = expected.as_object().is_some_and(|fields| {
        fields
            .iter()
            .all(|(key, value)| contract.get(key) == Some(value))
    }) && contract["requestedOperation"]
        == serde_json::json!(
            options
                .deliverable
                .as_ref()
                .and_then(|item| item.requested_operation())
        )
        && policy["taskAuthorization"] == serde_json::json!(options.task_authorization)
        && policy["developmentReview"] == serde_json::json!(options.development_review)
        && (contract["scenarioCoverage"] == serde_json::json!(options.scenario_coverage)
            || (contract["scenarioCoverage"].is_null() && options.scenario_coverage.is_empty()));
    if contract["repositoryId"] != repository
        || summary["repositoryId"] != repository
        || summary["workItemId"] != *work_item_id
        || contract["mode"] != "implementation"
        || contract["state"] != "implementation_active"
        || !declaration_matches
    {
        return Err(ObserverError::State {
            path,
            message: "prepared start cannot change an existing Work Item declaration".into(),
        });
    }
    let timestamp = summary["lifecycleFacts"]["start"]["recordedAt"]
        .as_str()
        .or_else(|| summary["createdAt"].as_str())
        .ok_or_else(|| ObserverError::State {
            path: summary_path,
            message: "start continuation requires a recorded original start".into(),
        })?;
    Ok(Some(LifecycleReceipt {
        work_item_id: (*work_item_id).into(),
        state: "implementation_active".into(),
        timestamp: timestamp.into(),
        start_advisory: None,
        cleanup_discovery: None,
    }))
}

pub fn start_work_item_with_preparation_and_cleanup_discovery(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    schedule_discovery: &dyn Fn(&Path),
) -> Result<serde_json::Value, ObserverError> {
    if let Some(deliverable) = declaration.options.deliverable.as_ref() {
        super::super::require_managed_work_item_deliverable(root, Some(deliverable))?;
    }
    start_work_item_with_preparation_internal(
        root,
        declaration,
        runtime,
        caller,
        schedule_discovery,
        None,
    )
}

#[cfg(test)]
std::thread_local! {
    pub(super) static PREPARED_START_STATUS_FAULT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn observe_prepared_checkpoint_status(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<WorkItemStatusSnapshot, ObserverError> {
    #[cfg(test)]
    if PREPARED_START_STATUS_FAULT.replace(false) {
        return Err(ObserverError::State {
            path: root.into(),
            message: "fixture post-checkpoint status read failure".into(),
        });
    }
    super::super::work_item_status_snapshot_with_runtime(root, work_item_id, runtime)
}

fn normalized_start_sources(root: &Path, sources: &[String]) -> Result<Vec<String>, ObserverError> {
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::with_capacity(sources.len());
    for source in sources {
        if source.trim().is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items/active"),
                message: "start source references must not be empty".into(),
            });
        }
        if seen.insert(source) {
            normalized.push(source.clone());
        }
    }
    Ok(normalized)
}

pub fn start_work_item_with_preparation_and_hosted_handoff(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    schedule_discovery: &dyn Fn(&Path),
    hosted_observer: Option<&super::super::HostedHandoffObserver<'_>>,
) -> Result<serde_json::Value, ObserverError> {
    let deliverable = declaration.options.deliverable.as_ref();
    super::super::require_managed_work_item_deliverable(root, deliverable)?;
    let resumed_migration = super::super::resume_pending_migration(root, runtime)?.is_some();
    if let Some(message) = super::super::compatibility_report_for_managed_entry(root, runtime)?
        .and_then(|report| report.managed_entry_rejection())
    {
        return Err(ObserverError::State {
            path: root.into(),
            message,
        });
    }
    if resumed_migration
        || matches!(
            deliverable,
            Some(cockpit_protocol::WorkItemDeliverable::ProjectOperation(_))
        )
    {
        super::super::require_managed_work_item_deliverable(root, deliverable)?;
    }
    start_work_item_with_preparation_internal(
        root,
        declaration,
        runtime,
        caller,
        schedule_discovery,
        hosted_observer,
    )
}

fn start_work_item_with_preparation_internal(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    schedule_discovery: &dyn Fn(&Path),
    hosted_observer: Option<&super::super::HostedHandoffObserver<'_>>,
) -> Result<serde_json::Value, ObserverError> {
    let sources = normalized_start_sources(root, declaration.sources)?;
    let declaration = &super::super::WorkItemStartDeclaration {
        sources: &sources,
        ..*declaration
    };
    let work_item_id = declaration.work_item_id;
    crate::governance::managed_project_effect::contract_scope_policy::check_declared_scope(
        root,
        crate::repository_id(root).as_str(),
        declaration
            .options
            .deliverable
            .as_ref()
            .and_then(|item| item.requested_operation()),
        declaration.options.task_authorization.as_ref(),
        None,
        false,
    )?;
    let mut start = if let Some(resumed) = resume_journal_activation(root, declaration, runtime)? {
        resumed
    } else if let Some(resumed) = resume_uncheckpointed_start(root, declaration)? {
        resumed
    } else {
        start_work_item_with_options_internal(root, declaration, Some(runtime), None)?
    };
    let usage_tracking = serde_json::json!({
        "workItemId": work_item_id,
        "recordingRequired": false,
        "recordVia": ["work-item usage record", "work_item_usage_record"],
        "preferredSourceKind": "host-reported",
        "fallbackSourceKind": "agent-estimate",
        "instruction": "Track usage only for this Work Item. Discover whether the current host exposes usage through its documented tools or capability listing. Check how to call it, whether counters are per-event or cumulative, and whether they can be assigned to this Work Item. Prefer attributable host or provider counters; do not use an unassigned session total. If unavailable, give an optional Agent estimate near finish and describe which turns or inputs it covers in the evidence. Leave unavailable counts null."
    });
    if !declaration.prepare {
        let continuation = prepared_start_continuation(root, declaration);
        if let Some(advisory) = &mut start.start_advisory {
            advisory.continuation = Some(continuation.clone());
        }
        let report = serde_json::json!({
            "state":"implementation_active", "start":start,
            "usageTracking":usage_tracking,
            "sourceAmendment":null, "preflight":null, "checkpoint":null,
            "continuation":continuation,
        });
        return Ok(finish_start_and_schedule_cleanup(
            report,
            root,
            declaration.prepare,
            None,
            schedule_discovery,
        ));
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let (mut preflight, preflight_idle) =
        super::preflight::preflight_prepared_start(root, &contract_path, runtime, caller)?;
    use cockpit_core::governance_reachability::PreparedStartRoute;
    let route = preflight.decision.prepared_start_transition().action;
    preflight
        .execution_checklist
        .record_prepared_start_route(route);
    let mut checkpoint_idle = None;
    let (state, checkpoint_receipt, checkpoint_error) = match route {
        PreparedStartRoute::Checkpoint => {
            let (checkpoint, idle) =
                super::checkpoint::checkpoint_prepared_start(root, work_item_id, runtime, caller);
            checkpoint_idle = idle;
            match checkpoint {
                Ok(receipt) => (
                    ActiveWorkItemSummaryState::Checkpointed.as_str(),
                    Some(receipt),
                    None,
                ),
                Err(error) => {
                    if checkpoint_idle.is_none() {
                        checkpoint_idle = Some(
                            super::checkpoint::prepared_idle::PreparedRetryStep::Checkpoint
                                .unavailable(work_item_id),
                        );
                    }
                    ("checkpoint_blocked", None, Some(error.to_string()))
                }
            }
        }
        PreparedStartRoute::HumanReview => ("review_required", None, None),
        PreparedStartRoute::Blocked => ("blocked", None, None),
    };
    let checkpointed = checkpoint_receipt.is_some();
    let checkpoint = checkpoint_receipt
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| ObserverError::State {
            path: root.to_path_buf(),
            message: format!("serialize prepared-start checkpoint: {error}"),
        })?;
    let status_refresh = if checkpointed {
        match observe_prepared_checkpoint_status(root, work_item_id, runtime) {
            Ok(admission) => {
                preflight.action_admission = Some(admission);
                None
            }
            Err(error) => {
                preflight.action_admission = None;
                Some(serde_json::json!({
                    "state": "unavailable",
                    "action": "refresh_status",
                    "reason": "The checkpoint committed, but current action admission could not be read. Refresh status before selecting another action; do not repeat start or checkpoint.",
                    "diagnostic": error.to_string(),
                    "cli": {"argv": ["work-item", "status", "--repo", root, "--id", work_item_id, "--json"]},
                    "mcp": {"tool": "work_item_status", "arguments": {"workItemId": work_item_id}},
                }))
            }
        }
    } else {
        None
    };
    let idle_pause_reason = preflight_idle
        .as_ref()
        .or(checkpoint_idle.as_ref())
        .and_then(super::checkpoint::prepared_idle::pause_reason);
    let (continuation, next_actions) = prepared_start_exit_projection(
        route.exit(checkpointed, status_refresh.is_none()),
        root,
        declaration,
        &preflight.decision.safe_actions,
    );
    let (continuation, next_actions) = if idle_pause_reason.is_some() {
        (None, vec!["refresh_status".to_owned()])
    } else {
        (continuation, next_actions)
    };
    let preflight_value =
        serde_json::to_value(&preflight).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: format!("serialize prepared-start preflight: {error}"),
        })?;
    let mut report = serde_json::json!({
        "schemaVersion": 1,
        "workItemId": work_item_id,
        "state": state,
        "start": start,
        "sourceAmendment": null,
        "preflight": preflight_value,
        "checkpoint": checkpoint,
        "checkpointError": checkpoint_error,
        "usageTracking": if state == ActiveWorkItemSummaryState::Checkpointed.as_str() { Some(usage_tracking) } else { None },
        "continuation": continuation,
        "nextActions": next_actions,
    });
    if let Some(status_refresh) = status_refresh {
        report["statusRefresh"] = status_refresh;
    }
    if let Some(idle) = checkpoint_idle {
        report["checkpointIdle"] = idle;
    }
    if let Some(idle) = preflight_idle {
        report["preflightIdle"] = idle;
    }
    if let Some(reason) = idle_pause_reason {
        report["statusRefresh"] = serde_json::json!({
            "state": "required",
            "action": "refresh_status",
            "reason": reason,
            "cli": {"argv": ["work-item", "status", "--repo", root, "--id", work_item_id, "--json"]},
            "mcp": {"tool": "work_item_status", "arguments": {"workItemId": work_item_id}},
        });
    }
    if checkpointed
        && let Some(observe) = hosted_observer
        && let Some(handoff) = super::super::cleanup_recheck::hosted_handoff::recheck_after_start(
            root,
            work_item_id,
            runtime,
            caller,
            observe,
        )
    {
        report["hostedHandoffRecheck"] = serde_json::json!(handoff);
    }
    Ok(finish_start_and_schedule_cleanup(
        report,
        root,
        declaration.prepare,
        checkpoint.as_ref(),
        schedule_discovery,
    ))
}

fn prepared_start_exit_projection(
    exit: cockpit_core::governance_reachability::PreparedStartExit,
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    safe_actions: &[String],
) -> (Option<serde_json::Value>, Vec<String>) {
    use cockpit_core::governance_reachability::PreparedStartExit;
    match exit {
        PreparedStartExit::RefreshStatus => (None, vec!["refresh_status".to_owned()]),
        PreparedStartExit::ImplementationReady => (
            None,
            vec![
                "implement_within_contract_scope".to_owned(),
                "verify".to_owned(),
            ],
        ),
        PreparedStartExit::AwaitOwnerReview => (
            Some(prepared_start_continuation(root, declaration)),
            vec!["present_preflight_review_and_wait_for_human_decision".to_owned()],
        ),
        PreparedStartExit::RecoverCheckpoint | PreparedStartExit::RecheckPreflight => (
            Some(prepared_start_continuation(root, declaration)),
            safe_actions.to_vec(),
        ),
    }
}

#[test]
fn prepared_start_blocked_projection_keeps_preflight_actions() {
    let options = WorkItemStartOptions::default();
    let declaration = super::super::WorkItemStartDeclaration {
        work_item_id: "WI-PREPARED-BLOCKED",
        intent: "resume the same blocked preflight",
        goal: "keep the admitted actions",
        scope: &["README.md".into()],
        options: &options,
        sources: &[],
        prepare: true,
    };
    let next = vec![
        "collect_required_evidence".to_owned(),
        "rerun_preflight".to_owned(),
    ];
    let (continuation, actions) = prepared_start_exit_projection(
        cockpit_core::governance_reachability::PreparedStartRoute::Blocked.exit(false, false),
        Path::new("."),
        &declaration,
        &next,
    );
    assert_eq!(actions, next);
    let continuation = continuation.expect("same Work Item continuation");
    assert_eq!(continuation["action"], "resume_prepared_start");
    assert_eq!(
        continuation["mcp"]["arguments"]["workItemId"],
        declaration.work_item_id
    );
    assert_eq!(continuation["cli"]["preflight"]["argv"][0], "preflight");
}

fn finish_start_and_schedule_cleanup<T>(
    report: T,
    root: &Path,
    prepare: bool,
    checkpoint_receipt: Option<&serde_json::Value>,
    schedule: &dyn Fn(&Path),
) -> T {
    use super::start_cleanup_rule::{
        finish_start_and_schedule_cleanup, may_schedule_start_cleanup,
    };
    let (report, scheduled) =
        finish_start_and_schedule_cleanup!(report, prepare, checkpoint_receipt, receipt);
    if scheduled {
        schedule(root);
    }
    report
}

#[test]
fn cleanup_schedule_uses_exact_optional_checkpoint_receipt_and_preserves_reply() {
    let invocations = std::cell::Cell::new(0u8);
    let receipt = serde_json::json!({"workItemId":"WI-SYNTHETIC", "state":"checkpointed"});
    let root = Path::new("synthetic-repository");
    let report = serde_json::json!({"state":"checkpointed", "checkpoint":receipt});
    for (prepare, checkpoint, expected) in [
        (false, Some(&receipt), 0),
        (true, None, 0),
        (true, Some(&receipt), 1),
    ] {
        invocations.set(0);
        let reply = finish_start_and_schedule_cleanup(
            report.clone(),
            root,
            prepare,
            checkpoint,
            &|observed| {
                assert_eq!(observed, root);
                invocations.set(invocations.get() + 1);
            },
        );
        assert_eq!(reply, report);
        assert_eq!(invocations.get(), expected);
    }
}

fn resume_journal_activation(
    root: &Path,
    declaration: &super::super::WorkItemStartDeclaration<'_>,
    runtime: &RuntimeContext,
) -> Result<Option<LifecycleReceipt>, ObserverError> {
    let work_item_id = declaration.work_item_id;
    let resumed = super::super::contract_amendment::resume_custodied_activation(
        root,
        work_item_id,
        runtime,
        |root, record, authenticated_prepared_path| {
            if record.new_contract["requestedOperation"]
                != serde_json::json!(
                    declaration
                        .options
                        .deliverable
                        .as_ref()
                        .and_then(|item| item.requested_operation())
                )
            {
                return Err(scaffold_recovery_error(
                    root,
                    "pending activation deliverable differs from the original declaration",
                ));
            }
            if record.new_contract["sources"] != serde_json::json!(declaration.sources) {
                return Err(scaffold_recovery_error(
                    root,
                    "pending activation sources differ from the original declaration",
                ));
            }
            let recovery = record.previous_contract["predecessorWorkItemId"].is_string();
            let mut advisory = work_item_start_advisory_with_mode(root, work_item_id, recovery)?;
            let existing = format!("active_work_item_exists:{work_item_id}");
            advisory.conflicts.retain(|conflict| conflict != &existing);
            let development_base = validate_start_entry(
                root,
                work_item_id,
                declaration.scope,
                recovery,
                &advisory.conflicts,
            )?;
            let input = ContractScaffoldInput {
                work_item_id,
                mode: "implementation",
                intent: declaration.intent,
                goal: declaration.goal,
                scope: declaration.scope,
                options: declaration.options,
                sources: declaration.sources,
                state: ActiveWorkItemSummaryState::ImplementationActive,
                development_base: development_base.as_ref(),
                runtime: Some(runtime),
                scope_policy: None,
            };
            project_activation_members(
                root,
                &input,
                record.previous_contract.clone(),
                record.previous_summary.clone(),
                &record.recorded_at,
                authenticated_prepared_path,
            )
        },
    )?;
    Ok(resumed.map(|timestamp| LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "implementation_active".into(),
        timestamp,
        start_advisory: None,
        cleanup_discovery: None,
    }))
}

fn activate_not_ready_scaffold(
    root: &Path,
    input: &ContractScaffoldInput<'_>,
) -> Result<Option<LifecycleReceipt>, ObserverError> {
    let work_item_id = input.work_item_id;
    let runtime = input.runtime;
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
    let contract = read_json(&contract_path)?;
    let summary = read_json(&summary_path)?;
    if contract["state"] != serde_json::json!("not_ready")
        || summary["state"].as_str() != Some(ActiveWorkItemSummaryState::NotReady.as_str())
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
    let timestamp = super::super::usage::lifecycle_now();
    let (contract, summary) =
        project_activation_members(&root, input, contract, summary, &timestamp, None)?;
    let transition = super::super::contract_amendment::prepare_activation_transition(
        &root,
        work_item_id,
        &previous_contract,
        &contract,
        &previous_summary,
        &summary,
        runtime,
    )?;
    if let Some((transition, true)) = &transition {
        super::super::contract_amendment::durable_replace_json(&contract_path, &contract)?;
        super::super::contract_amendment::durable_replace_json(&summary_path, &summary)?;
        super::super::contract_amendment::commit_custodied_activation(
            &root,
            work_item_id,
            transition,
        )?;
    } else {
        atomic_json(&contract_path, &contract)?;
        atomic_json(&summary_path, &summary)?;
        if let Some((transition, false)) = transition {
            super::super::contract_amendment::commit_activation_transition(
                &root,
                work_item_id,
                &transition,
            )?;
        }
    }
    Ok(Some(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "implementation_active".into(),
        timestamp,
        start_advisory: None,
        cleanup_discovery: None,
    }))
}

fn project_activation_members(
    root: &Path,
    input: &ContractScaffoldInput<'_>,
    mut contract: serde_json::Value,
    mut summary: serde_json::Value,
    timestamp: &str,
    authenticated_prepared_path: Option<&str>,
) -> Result<(serde_json::Value, serde_json::Value), ObserverError> {
    let ContractScaffoldInput {
        work_item_id,
        intent,
        goal,
        scope,
        options,
        sources,
        development_base,
        runtime,
        ..
    } = *input;
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    let git = cockpit_git::GitRepository::discover(root).map_err(|error| ObserverError::State {
        path: root.to_path_buf(),
        message: error.to_string(),
    })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.to_path_buf(),
        message: error.to_string(),
    })?;
    if let Some(base) = development_base {
        base.require_current_at_start(root, &snapshot)?;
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
        super::super::status_projection::status(root)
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
    contract["verification"] =
        serde_json::to_value(verification_commands(root, options)).map_err(|error| {
            ObserverError::State {
                path: contract_path.clone(),
                message: error.to_string(),
            }
        })?;
    let incoming_source_values: Vec<_> = sources
        .iter()
        .cloned()
        .map(serde_json::Value::String)
        .collect();
    match activation_source_route!(&incoming_source_values, contract["sources"].as_array()) {
        ActivationSourceRoute::Keep => {}
        ActivationSourceRoute::SetInitial => {
            contract["sources"] = serde_json::Value::Array(incoming_source_values)
        }
        ActivationSourceRoute::Refuse => {
            return Err(scaffold_recovery_error(
                &contract_path,
                "activation source references differ from the recorded declaration; amend the original Work Item before activation",
            ));
        }
    }
    if let Some(deliverable) = &options.deliverable {
        let operation = serde_json::json!(deliverable.requested_operation());
        if !contract["requestedOperation"].is_null() && contract["requestedOperation"] != operation
        {
            return Err(scaffold_recovery_error(
                &contract_path,
                "the draft contains a different recorded deliverable",
            ));
        }
        if !operation.is_null() {
            contract["requestedOperation"] = operation;
        }
    }
    apply_initial_scenarios(&mut contract, &mut summary, options);
    let synchronized_scope =
        crate::governance::managed_project_effect::contract_scope_policy::check_projected_scope(
            root,
            &contract,
            input.scope_policy,
        )?;
    if !cockpit_core::governance::object_execution::may_publish_draft_activation(
        synchronized_scope.is_some(),
    ) {
        return Err(scaffold_recovery_error(
            &contract_path,
            "protected_draft_activation_unsupported_without_exact_recovery: preserve this draft; the protected operation requires a fresh declaration through the synchronized host",
        ));
    }
    summary["state"] = ActiveWorkItemSummaryState::ImplementationActive
        .as_str()
        .into();
    summary["repositoryId"] = serde_json::json!(profile.repository_id);
    let changed_paths = snapshot
        .changed_paths
        .into_iter()
        .filter(|path| authenticated_prepared_path != Some(path.as_str()))
        .collect::<Vec<_>>();
    summary["changedPaths"] = serde_json::json!(changed_paths);
    summary["checkpointCount"] = serde_json::json!(0);
    summary["preflightState"] = serde_json::json!("not_run");
    summary["updatedAt"] = serde_json::json!(timestamp);
    summary["lifecycleFacts"]["start"] = start_lifecycle_fact(timestamp, runtime, development_base);
    if !super::super::contract_amendment::read_work_item_contract_amendments(root, work_item_id)?
        .is_empty()
    {
        summary["activationContinuity"] = serde_json::json!({
            "capability":cockpit_protocol::ACTIVATION_CONTINUITY_CAPABILITY,
            "journalRelevant":true,
        });
    }
    Ok((contract, summary))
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
            sources: &[],
            state: ActiveWorkItemSummaryState::NotReady,
            development_base,
            runtime: None,
            scope_policy: None,
        },
    )?;
    Ok(WorkItemScaffoldReceipt {
        work_item_id: work_item_id.into(),
        mode: mode.into(),
        contract_path: scaffold.contract_path,
        disposition: scaffold.disposition,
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
    disposition: WorkItemScaffoldDisposition,
    contract_path: String,
    facts: WorkItemScaffoldFacts,
}

pub(super) struct ContractScaffoldInput<'a> {
    pub(super) work_item_id: &'a str,
    pub(super) mode: &'a str,
    pub(super) intent: &'a str,
    pub(super) goal: &'a str,
    pub(super) scope: &'a [String],
    pub(super) options: &'a WorkItemStartOptions,
    pub(super) sources: &'a [String],
    pub(super) state: ActiveWorkItemSummaryState,
    pub(super) development_base: Option<&'a TrackedDevelopmentBase>,
    pub(super) runtime: Option<&'a RuntimeContext>,
    pub(super) scope_policy:
        Option<&'a crate::governance::managed_project_effect::ConfiguredObjectPolicySession>,
}

pub(super) const SCAFFOLD_INTENT_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct WorkItemScaffoldIntent {
    schema_version: u32,
    checkout: PathBuf,
    declaration_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    common_directory_identity: Option<[u64; 2]>,
    contract: serde_json::Value,
    summary: serde_json::Value,
}

pub(super) fn scaffold_intent_path(
    root: &Path,
    work_item_id: &str,
) -> Result<PathBuf, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let git = cockpit_git::GitRepository::discover(root)
        .map_err(|_| scaffold_recovery_error(root, "scaffold checkout identity is unavailable"))?;
    let topology = git
        .topology()
        .map_err(|_| scaffold_recovery_error(root, "scaffold Git administration is unavailable"))?;
    if topology.worktree_path != root {
        return Err(scaffold_recovery_error(
            root,
            "scaffold checkout identity mismatch",
        ));
    }
    Ok(topology
        .git_dir
        .join(format!("cockpit-scaffold-{work_item_id}.json")))
}

fn scaffold_recovery_error(path: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn read_scaffold_intent(
    path: &Path,
) -> Result<Option<(Vec<u8>, WorkItemScaffoldIntent)>, ObserverError> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ObserverError::Read {
                path: path.into(),
                source,
            });
        }
    };
    if !metadata.is_file() || metadata.len() > SCAFFOLD_INTENT_LIMIT {
        return Err(scaffold_recovery_error(
            path,
            "scaffold_intent_identity_unknown",
        ));
    }
    let bytes =
        super::super::read_governance_bytes(path).map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?;
    let value = super::super::parse_governance_json(path, &bytes).map_err(|_| {
        scaffold_recovery_error(
            path,
            "scaffold_intent_identity_unknown: preserve this Work Item; independently scoped work can continue",
        )
    })?;
    let intent = serde_json::from_value(value)
        .map_err(|_| scaffold_recovery_error(path, "scaffold_intent_identity_unknown"))?;
    Ok(Some((bytes, intent)))
}

fn scaffold_uses_finish_bound_usage(contract: &serde_json::Value) -> bool {
    contract["requiredRuntimeCapabilities"]
        .as_array()
        .is_some_and(|items| {
            items
                .iter()
                .any(|item| item == cockpit_protocol::FINISH_BOUND_USAGE_CAPABILITY)
        })
}

fn set_scaffold_finish_bound_usage(contract: &mut serde_json::Value) {
    let capabilities = contract
        .as_object_mut()
        .expect("native scaffold Contract")
        .entry("requiredRuntimeCapabilities")
        .or_insert_with(|| serde_json::json!([]));
    let capabilities = capabilities
        .as_array_mut()
        .expect("native scaffold capabilities");
    capabilities.push(serde_json::json!(
        cockpit_protocol::FINISH_BOUND_USAGE_CAPABILITY
    ));
    capabilities.sort_by_key(|value| value.as_str().expect("native capability").to_owned());
    capabilities.dedup();
}

fn is_finish_bound_usage_origin(
    path: &Path,
    checkout: &Path,
    contract: &Contract,
    intent: &WorkItemScaffoldIntent,
) -> bool {
    intent.schema_version == 1
        && intent.checkout == checkout
        && intent.contract["repositoryId"] == contract.repository_id
        && intent.contract["workItemId"] == contract.work_item_id
        && scaffold_uses_finish_bound_usage(&intent.contract)
        && scaffold_declaration_digest(path, &intent.contract)
            .is_ok_and(|digest| digest == intent.declaration_digest)
}

pub(super) struct CommonScaffoldIntent {
    topology: cockpit_git::GitTopology,
    directory: super::super::legacy_closeout_source::PinnedRoot,
    name: String,
    path: PathBuf,
}

impl CommonScaffoldIntent {
    pub(super) fn open(root: &Path, work_item_id: &str) -> Result<Self, ObserverError> {
        validate_work_item_id(work_item_id)?;
        let topology = Self::topology(root)?;
        let directory =
            super::super::legacy_closeout_source::PinnedRoot::open(&topology.common_dir)?;
        let name = format!("cockpit-scaffold-finish-{work_item_id}.json");
        let path = topology.common_dir.join(&name);
        Ok(Self {
            topology,
            directory,
            name,
            path,
        })
    }

    fn topology(root: &Path) -> Result<cockpit_git::GitTopology, ObserverError> {
        let git = cockpit_git::GitRepository::discover(root)
            .and_then(|git| git.topology())
            .map_err(|_| scaffold_recovery_error(root, "scaffold Git ownership is unavailable"))?;
        if git.worktree_path != root {
            return Err(scaffold_recovery_error(
                root,
                "scaffold checkout identity mismatch",
            ));
        }
        Ok(git)
    }

    fn directory_identity(&self) -> Result<[u64; 2], ObserverError> {
        super::super::legacy_closeout_source::directory_identity(
            &self.topology.common_dir,
            &self.directory.directory()?,
        )
    }

    pub(super) fn read(&self) -> Result<Option<(Vec<u8>, WorkItemScaffoldIntent)>, ObserverError> {
        let bytes = match super::super::legacy_closeout_source::read_regular_cap_bounded(
            &self.directory.directory()?,
            &self.name,
            &self.path,
            SCAFFOLD_INTENT_LIMIT,
        ) {
            Ok(bytes) => bytes,
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                self.directory.require_current()?;
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let value = super::super::parse_governance_json(&self.path, &bytes)?;
        let intent: WorkItemScaffoldIntent = serde_json::from_value(value)
            .map_err(|_| scaffold_recovery_error(&self.path, "scaffold_intent_identity_unknown"))?;
        if !intent.checkout.is_absolute() || !scaffold_uses_finish_bound_usage(&intent.contract) {
            return Err(scaffold_recovery_error(
                &self.path,
                "scaffold_intent_conflict",
            ));
        }
        if intent.common_directory_identity != Some(self.directory_identity()?) {
            return Err(scaffold_recovery_error(
                &self.path,
                "registered native scaffold belongs to a different physical Git common directory",
            ));
        }
        self.directory.require_current()?;
        Ok(Some((bytes, intent)))
    }

    fn publish(&self, bytes: &[u8]) -> Result<(), ObserverError> {
        if bytes.len() as u64 > SCAFFOLD_INTENT_LIMIT {
            return Err(scaffold_recovery_error(
                &self.path,
                "scaffold_intent_too_large",
            ));
        }
        self.directory.require_current()?;
        super::super::evidence_store::write_cap_immutable(
            &self.directory.directory()?,
            &self.name,
            &self.path,
            bytes,
        )?;
        self.directory.require_current()
    }

    fn retire_exact(&self, expected: &[u8]) -> Result<(), ObserverError> {
        use cap_fs_ext::{FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
        use std::io::{ErrorKind, Read};
        let directory = self.directory.directory()?;
        let read_error = |source| ObserverError::Read {
            path: self.path.clone(),
            source,
        };
        let mut options = cap_std::fs::OpenOptions::new();
        options.read(true).write(true).follow(FollowSymlinks::No);
        #[cfg(unix)]
        {
            use cap_fs_ext::OpenOptionsExt;
            options.custom_flags(libc::O_NONBLOCK);
        }
        let file = match directory.open_with(&self.name, &options) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(read_error(error)),
        };
        let metadata = file.metadata().map_err(read_error)?;
        if !metadata.is_file() || metadata.len() != expected.len() as u64 {
            return Err(scaffold_recovery_error(
                &self.path,
                "scaffold_intent_conflict",
            ));
        }
        let mut locked = file.into_std();
        locked
            .try_lock()
            .map_err(|error| read_error(error.into()))?;
        let mut bytes = Vec::new();
        (&mut locked)
            .take(SCAFFOLD_INTENT_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(read_error)?;
        let current = match directory.open_with(&self.name, &options) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(read_error(error)),
        };
        let current_metadata = current.metadata().map_err(read_error)?;
        if bytes != expected
            || !current_metadata.is_file()
            || (metadata.dev(), metadata.ino()) != (current_metadata.dev(), current_metadata.ino())
            || self
                .read()?
                .as_ref()
                .is_none_or(|(observed, _)| observed != expected)
        {
            return Err(scaffold_recovery_error(
                &self.path,
                "scaffold_intent_conflict",
            ));
        }
        let current_topology = Self::topology(&self.topology.worktree_path)?;
        if current_topology.git_dir != self.topology.git_dir
            || current_topology.common_dir != self.topology.common_dir
        {
            return Err(scaffold_recovery_error(
                &self.path,
                "scaffold Git ownership changed",
            ));
        }
        let registered = git_worktree_records(&self.topology.worktree_path)?
            .into_iter()
            .filter_map(|entry| fs::canonicalize(entry.path?).ok())
            .filter(|checkout| checkout == &self.topology.worktree_path)
            .count();
        if registered != 1 {
            return Err(scaffold_recovery_error(
                &self.path,
                "finish-bound usage retirement requires the registered Git checkout",
            ));
        }
        self.directory.require_current()?;
        match directory.remove_file(&self.name) {
            Ok(()) => super::super::evidence_store::sync_cap_directory(&directory, &self.path),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(read_error(error)),
        }
    }

    fn require_owner(
        &self,
        owner: &Path,
        contract: &Contract,
        expected_contract: &Digest,
    ) -> Result<(), ObserverError> {
        use super::super::legacy_closeout_source::{PinnedRoot, directory_identity};
        let consumer = &self.topology.worktree_path;
        if owner == consumer {
            return self.directory.require_current();
        }
        let rejected = || {
            scaffold_recovery_error(
                &self.path,
                "finish-bound usage requires the registered native scaffold owner",
            )
        };
        let registered = || -> Result<bool, ObserverError> {
            let paths = git_worktree_records(consumer)?
                .into_iter()
                .filter_map(|entry| fs::canonicalize(entry.path?).ok())
                .collect::<Vec<_>>();
            let matches =
                |root: &Path| paths.iter().filter(|path| path.as_path() == root).count() == 1;
            Ok(matches(consumer) && matches(owner))
        };
        if !registered()? {
            return Err(rejected());
        }
        let origin = Self::topology(owner)?;
        if origin.compatibility_with(&self.topology)
            != cockpit_git::GitTopologyCompatibility::SharedCommonDirectory
        {
            return Err(rejected());
        }
        let common = PinnedRoot::open(&origin.common_dir)?;
        if directory_identity(&origin.common_dir, &common.directory()?)?
            != directory_identity(&self.topology.common_dir, &self.directory.directory()?)?
        {
            return Err(rejected());
        }
        let reference = format!(
            ".ai/work-items/active/{}.contract.json",
            contract.work_item_id
        );
        let contract_path = owner.join(&reference);
        let observed_digest = match contract_path.symlink_metadata() {
            Ok(_) => {
                let bytes =
                    super::super::registered_worktree_evidence::read_registered_worktree_file_bounded(
                        owner,
                        &reference,
                        SCAFFOLD_INTENT_LIMIT as usize,
                    )
                    .map_err(|message| scaffold_recovery_error(owner, &message))?;
                super::super::parse_contract_document(&bytes, &contract_path)?.digest
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let manifest_reference = format!(
                    ".ai/work-items/archive/{}.archive.json",
                    contract.work_item_id
                );
                let manifest_bytes =
                    super::super::registered_worktree_evidence::read_registered_worktree_file_bounded(
                        owner,
                        &manifest_reference,
                        SCAFFOLD_INTENT_LIMIT as usize,
                    )
                    .map_err(|message| scaffold_recovery_error(owner, &message))?;
                let manifest = super::super::parse_governance_json(
                    &owner.join(&manifest_reference),
                    &manifest_bytes,
                )?;
                if manifest["state"] != "archived"
                    || manifest.get("retirementDisposition").is_some()
                    || manifest.get("supersededBy").is_some()
                {
                    return Err(rejected());
                }
                for suffix in ["close.json", "retirement.json", "finalize.json"] {
                    let path = owner
                        .join(".ai/decisions")
                        .join(format!("{}.{suffix}", contract.work_item_id));
                    if optional_regular_artifact(&path, "terminal owner lifecycle decision")? {
                        return Err(rejected());
                    }
                }
                if load_recovery_decision(owner, &contract.work_item_id, None)?.is_some_and(
                    |decision| matches!(decision.decision.as_str(), "successor" | "supersede"),
                ) {
                    return Err(rejected());
                }
                let verified = super::super::verify_archive_manifest_with_report_options(
                    owner,
                    &contract.work_item_id,
                    &manifest,
                    None,
                )?;
                if verified.finish_bound_usage.is_none() {
                    return Err(rejected());
                }
                verified.archived_contract_digest
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: contract_path,
                    source,
                });
            }
        };
        if observed_digest != *expected_contract || !registered()? {
            return Err(rejected());
        }
        common.require_current()?;
        self.directory.require_current()
    }
}

pub(super) fn require_finish_bound_usage_origin(
    root: &Path,
    contract: &Contract,
    expected_contract: &Digest,
) -> Result<(), ObserverError> {
    let requested = super::super::finish_bound_usage_requested(contract);
    let shared = CommonScaffoldIntent::open(root, &contract.work_item_id)?;
    match shared.read()? {
        Some((_, intent))
            if is_finish_bound_usage_origin(&shared.path, &intent.checkout, contract, &intent) =>
        {
            if !requested {
                return Err(scaffold_recovery_error(
                    &shared.path,
                    "original native scaffold requires finish-bound usage; preserve the protected capability",
                ));
            }
            shared.require_owner(&intent.checkout, contract, expected_contract)
        }
        _ if requested => Err(scaffold_recovery_error(
            &shared.path,
            "finish-bound usage capability requires its original native scaffold",
        )),
        Some(_) => Err(scaffold_recovery_error(
            &shared.path,
            "registered native scaffold identity does not match this Work Item",
        )),
        None => Ok(()),
    }
}

pub(crate) fn discard_terminal_finish_bound_usage_origin(root: &Path, contract: &Contract) {
    if super::super::finish_bound_usage_requested(contract)
        && let Ok(shared) = CommonScaffoldIntent::open(root, &contract.work_item_id)
        && let Ok(Some((bytes, intent))) = shared.read()
        && is_finish_bound_usage_origin(&shared.path, root, contract, &intent)
    {
        let _ = shared.retire_exact(&bytes);
    }
}

pub(crate) fn retire_exact_closed_usage_origin(
    root: &Path,
    contract: &Contract,
    archive: &super::super::VerifiedArchiveArtifacts,
    decision: Option<&serde_json::Value>,
) -> Result<(), ObserverError> {
    let shared = CommonScaffoldIntent::open(root, &contract.work_item_id)?;
    let Some((bytes, intent)) = shared.read()? else {
        return Ok(());
    };
    if !is_finish_bound_usage_origin(&shared.path, &intent.checkout, contract, &intent) {
        return Err(scaffold_recovery_error(
            &shared.path,
            "scaffold_intent_conflict",
        ));
    }
    super::super::require_durable_finish_bound_close(root, contract, archive, decision)?;
    shared.retire_exact(&bytes)
}

pub(crate) fn exact_native_activation_scaffold_origin(
    root: &Path,
    contract: &Contract,
) -> Result<bool, ObserverError> {
    let shared = CommonScaffoldIntent::open(root, &contract.work_item_id)?;
    let Some((_, intent)) = shared.read()? else {
        return Ok(false);
    };
    if intent.checkout != root
        || intent.contract["state"] != "not_ready"
        || !is_finish_bound_usage_origin(&shared.path, root, contract, &intent)
    {
        return Err(scaffold_recovery_error(
            &shared.path,
            "activation requires its original native scaffold owner",
        ));
    }
    Ok(true)
}

fn resumable_scaffold_intent(root: &Path, work_item_id: &str) -> bool {
    if validate_work_item_id(work_item_id).is_err() {
        return false;
    }
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let search = || {
        let legacy = scaffold_intent_path(&root, work_item_id)?;
        let shared = CommonScaffoldIntent::open(&root, work_item_id)?;
        match (read_scaffold_intent(&legacy)?, shared.read()?) {
            (Some(_), Some(_)) => Err(scaffold_recovery_error(&legacy, "scaffold_intent_conflict")),
            (legacy, shared) => Ok(legacy.or(shared)),
        }
    };
    search().is_ok_and(|result| {
        result.is_some_and(|(_, intent)| {
            intent.schema_version == 1
                && intent.checkout == root
                && intent.contract["workItemId"] == work_item_id
                && (!scaffold_uses_finish_bound_usage(&intent.contract)
                    || [("contract", &intent.contract), ("summary", &intent.summary)]
                        .into_iter()
                        .all(|(kind, value)| {
                            let member = root
                                .join(format!(".ai/work-items/active/{work_item_id}.{kind}.json"));
                            scaffold_record_bytes(&member, value)
                                .and_then(|bytes| {
                                    require_scaffold_record_absent_or_exact(&member, &bytes)
                                })
                                .is_ok()
                        }))
        })
    })
}

fn scaffold_declaration_digest(
    path: &Path,
    contract: &serde_json::Value,
) -> Result<Digest, ObserverError> {
    let mut declaration = contract.clone();
    declaration
        .as_object_mut()
        .ok_or_else(|| scaffold_recovery_error(path, "scaffold Contract must be an object"))?
        .remove("createdAt");
    cockpit_protocol::digest_json(&declaration)
        .map_err(|_| scaffold_recovery_error(path, "cannot bind scaffold declaration"))
}

fn scaffold_summary_shape(summary: &serde_json::Value) -> serde_json::Value {
    let mut shape = summary.clone();
    if let Some(fields) = shape.as_object_mut() {
        for key in ["createdAt", "updatedAt", "changedPaths"] {
            fields.remove(key);
        }
    }
    if let Some(start) = shape
        .pointer_mut("/lifecycleFacts/start")
        .and_then(serde_json::Value::as_object_mut)
    {
        start.remove("occurredAt");
        start.remove("recordedAt");
    }
    shape
}

pub(super) fn scaffold_record_bytes<T: serde::Serialize>(
    path: &Path,
    value: &T,
) -> Result<Vec<u8>, ObserverError> {
    serde_json::to_vec_pretty(value)
        .map_err(|_| scaffold_recovery_error(path, "cannot serialize scaffold record"))
}

fn require_scaffold_record_absent_or_exact(
    path: &Path,
    expected: &[u8],
) -> Result<bool, ObserverError> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() && metadata.len() == expected.len() as u64 => {
            let actual = super::super::read_governance_bytes(path).map_err(|source| {
                ObserverError::Read {
                    path: path.into(),
                    source,
                }
            })?;
            if actual != expected {
                return Err(scaffold_recovery_error(path, "scaffold_record_conflict"));
            }
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(scaffold_recovery_error(path, "scaffold_record_conflict")),
    }
}

pub(super) struct PreparedWorkItemScaffold {
    facts: WorkItemScaffoldFacts,
    pub(super) contract: serde_json::Value,
    pub(super) summary: serde_json::Value,
}

pub(super) fn prepare_work_item_scaffold(
    root: &Path,
    input: &ContractScaffoldInput<'_>,
) -> Result<PreparedWorkItemScaffold, ObserverError> {
    let ai = root.join(".ai");
    let git = cockpit_git::GitRepository::discover(root).map_err(|error| ObserverError::State {
        path: root.to_owned(),
        message: error.to_string(),
    })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.to_owned(),
        message: error.to_string(),
    })?;
    if let Some(base) = input.development_base {
        base.require_current_at_start(root, &snapshot)?;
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
        "state": input.state.as_str(),
        "intent": input.intent,
        "goal": input.goal,
        "scope": input.scope,
        "outOfScope": input.options.out_of_scope.clone(),
        "risk": input.options.risk.clone(),
        "authority": input.options.authority.clone(),
        "acceptanceCriteria": input.options.acceptance_criteria.clone(),
        "requiredEvidenceClasses": input.options.required_evidence_classes.clone(),
        "sources": input.sources,
        "verification": verification_commands(root, input.options),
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
        "state": input.state.as_str(),
        "changedPaths": snapshot.changed_paths,
        "checkpointCount": 0,
        "preflightState": "not_run",
        "createdAt": now,
        "updatedAt": now,
    });
    if let Some(operation) = input
        .options
        .deliverable
        .as_ref()
        .and_then(|item| item.requested_operation())
    {
        contract["requestedOperation"] = serde_json::json!(operation);
    }
    apply_initial_scenarios(&mut contract, &mut summary, input.options);
    crate::governance::managed_project_effect::contract_scope_policy::check_projected_scope(
        root,
        &contract,
        input.scope_policy,
    )?;
    if input.state == ActiveWorkItemSummaryState::ImplementationActive {
        summary["lifecycleFacts"]["start"] = start_lifecycle_fact(
            &super::super::usage::lifecycle_now(),
            input.runtime,
            input.development_base,
        );
    }
    Ok(PreparedWorkItemScaffold {
        facts,
        contract,
        summary,
    })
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
    let PreparedWorkItemScaffold {
        facts,
        mut contract,
        summary,
    } = prepare_work_item_scaffold(&root, input)?;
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
    let legacy_intent_path = scaffold_intent_path(&root, input.work_item_id)?;
    let lock = acquire_lifecycle_lock(&root, input.work_item_id)?;
    let legacy = active.join(format!(".{}.scaffold.reserve", input.work_item_id));
    match legacy.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => {
            return Err(scaffold_recovery_error(
                &legacy,
                "legacy_scaffold_identity_unknown: preserve the original record; independent work can continue",
            ));
        }
    }
    if active.canonicalize().ok().as_ref() != Some(&active)
        || archive.canonicalize().ok().as_ref() != Some(&archive)
    {
        return Err(scaffold_recovery_error(
            &active,
            "scaffold_directory_identity_unknown",
        ));
    }
    if archive_path.symlink_metadata().is_ok() {
        return Err(scaffold_recovery_error(
            &archive_path,
            "work item already exists",
        ));
    }

    let shared_intent = CommonScaffoldIntent::open(&root, input.work_item_id)?;
    let old = read_scaffold_intent(&legacy_intent_path)?;
    let shared = shared_intent.read()?;
    if old.is_some() && shared.is_some() {
        return Err(scaffold_recovery_error(
            &shared_intent.path,
            "scaffold_intent_conflict",
        ));
    }
    let finish_bound_usage = old.is_none();
    let reservation_path = if finish_bound_usage {
        &shared_intent.path
    } else {
        &legacy_intent_path
    };
    let resumed = old.or(shared);
    let recovering = resumed.is_some();
    if finish_bound_usage {
        set_scaffold_finish_bound_usage(&mut contract);
    }
    let declaration_digest = scaffold_declaration_digest(reservation_path, &contract)?;
    let expected_summary = scaffold_summary_shape(&summary);
    let (reservation_bytes, intent) = match resumed {
        Some((bytes, intent)) => {
            if !may_resume_scaffold!(
                intent.schema_version == 1,
                intent.checkout == root,
                intent.declaration_digest == declaration_digest,
                scaffold_declaration_digest(reservation_path, &intent.contract)?
                    == declaration_digest,
                scaffold_summary_shape(&intent.summary) == expected_summary
            ) {
                return Err(scaffold_recovery_error(
                    reservation_path,
                    "scaffold_intent_conflict: resume only the original exact declaration",
                ));
            }
            (bytes, intent)
        }
        None => {
            if [contract_path.as_path(), summary_path.as_path()]
                .iter()
                .any(|path| path.symlink_metadata().is_ok())
            {
                return Err(scaffold_recovery_error(
                    &contract_path,
                    "work item already exists",
                ));
            }
            let intent = WorkItemScaffoldIntent {
                schema_version: 1,
                checkout: root.clone(),
                declaration_digest,
                common_directory_identity: Some(shared_intent.directory_identity()?),
                contract,
                summary,
            };
            let bytes = scaffold_record_bytes(reservation_path, &intent)?;
            lock.require_subject(&root, input.work_item_id)?;
            shared_intent.publish(&bytes)?;
            (bytes, intent)
        }
    };
    let contract_bytes = scaffold_record_bytes(&contract_path, &intent.contract)?;
    let summary_bytes = scaffold_record_bytes(&summary_path, &intent.summary)?;
    let contract_exists = require_scaffold_record_absent_or_exact(&contract_path, &contract_bytes)?;
    let summary_exists = require_scaffold_record_absent_or_exact(&summary_path, &summary_bytes)?;
    let disposition = if !recovering {
        WorkItemScaffoldDisposition::Created
    } else if native_scaffold_is_complete!(finish_bound_usage, contract_exists, summary_exists) {
        WorkItemScaffoldDisposition::AlreadyComplete
    } else {
        WorkItemScaffoldDisposition::Recovered
    };
    for (path, bytes) in [
        (&contract_path, contract_bytes.as_slice()),
        (&summary_path, summary_bytes.as_slice()),
    ]
    .into_iter()
    .filter(|_| disposition != WorkItemScaffoldDisposition::AlreadyComplete)
    {
        lock.require_subject(&root, input.work_item_id)?;
        if super::super::publish_immutable_bytes_no_replace(path, bytes, SCAFFOLD_INTENT_LIMIT)?
            != bytes
        {
            return Err(scaffold_recovery_error(path, "scaffold_record_conflict"));
        }
    }
    lock.require_subject(&root, input.work_item_id)?;
    let read_back = if finish_bound_usage {
        shared_intent.read()?
    } else {
        read_scaffold_intent(reservation_path)?
    };
    if read_back.map(|(bytes, _)| bytes) != Some(reservation_bytes) {
        return Err(scaffold_recovery_error(
            reservation_path,
            "scaffold_intent_conflict",
        ));
    }
    if !finish_bound_usage {
        fs::remove_file(reservation_path).map_err(|source| ObserverError::Read {
            path: reservation_path.to_path_buf(),
            source,
        })?;
    }
    Ok(CreatedWorkItemScaffold {
        disposition,
        contract_path: contract_path.to_string_lossy().into_owned(),
        facts,
    })
}

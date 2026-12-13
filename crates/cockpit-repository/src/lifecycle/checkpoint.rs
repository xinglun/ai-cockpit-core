use super::*;

pub(super) mod prepared_idle;
pub(crate) use prepared_idle::prepared_retry_hold;
mod prepared_idle_rule;
#[cfg(test)]
mod prepared_retry_tests;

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
    Ok(())
}

pub fn checkpoint_work_item(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    checkpoint_work_item_with_context(root, work_item_id, None, None, None)
}

pub fn checkpoint_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    checkpoint_work_item_with_context(root, work_item_id, Some(runtime), caller, None)
}

pub(super) fn checkpoint_prepared_start(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> (
    Result<LifecycleReceipt, ObserverError>,
    Option<serde_json::Value>,
) {
    let mut idle = None;
    let checkpoint = checkpoint_work_item_with_context(
        root,
        work_item_id,
        Some(runtime),
        caller,
        Some(&mut idle),
    );
    (checkpoint, idle)
}

fn checkpoint_work_item_with_context(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    idle: Option<&mut Option<serde_json::Value>>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle = acquire_lifecycle_lock(&root, work_item_id)?;
    if let Some(runtime) = runtime {
        super::super::task_authorization::require_task_caller(
            &root,
            work_item_id,
            "checkpoint",
            runtime,
            caller,
        )?;
    } else {
        super::super::task_authorization::reject_legacy_task_write(&root, work_item_id)?;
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
    if ActiveWorkItemSummaryState::from_wire(state)
        != Some(ActiveWorkItemSummaryState::ImplementationActive)
    {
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
    if summary
        .get("verification")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|entries| !entries.is_empty())
    {
        if let Some(idle) = idle {
            let step = prepared_idle::PreparedRetryStep::Checkpoint;
            *idle = Some(
                prepared_idle::observe_blocker(&_lifecycle, &root, work_item_id, step, &summary)
                    .unwrap_or_else(|_| step.unavailable(work_item_id)),
            );
        }
        return Err(ObserverError::State {
            path,
            message: "before_edit checkpoint must be recorded before required verification".into(),
        });
    }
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
    if let Some(runtime) = runtime
        && let Some(local_candidate_checkpoint) =
            super::super::material_candidate_freeze::observe_before_edit_checkpoint(
                &root,
                super::super::material_candidate_freeze::LocalCandidateCheckpointInput {
                    contract: &observation.contract,
                    contract_digest: &observation.current_contract_digest,
                    snapshot: &observation.snapshot,
                    snapshot_digest: &observation.current_snapshot_digest,
                    checkpoint_at: &timestamp,
                    runtime,
                },
            )?
    {
        summary["localCandidateCheckpoint"] = local_candidate_checkpoint;
    }
    summary["checkpointCount"] = 1.into();
    summary["state"] = ActiveWorkItemSummaryState::Checkpointed.as_str().into();
    summary["checkpointAt"] = timestamp.clone().into();
    summary["checkpointContractDigest"] = observation.current_contract_digest.into();
    summary["checkpointRepositorySnapshotDigest"] = observation.current_snapshot_digest.into();
    summary["updatedAt"] = timestamp.clone().into();
    atomic_json(&path, &summary)?;
    prepared_idle::clear_committed_markers(&_lifecycle, &root, work_item_id);
    Ok(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: ActiveWorkItemSummaryState::Checkpointed.as_str().into(),
        timestamp,
        start_advisory: None,
        cleanup_discovery: None,
    })
}

pub(super) fn checkpoint_required_check_names(contract: &Contract) -> Vec<String> {
    let mut checks = required_verification_checks(contract);
    if let Some(policy) = contract.checkpoint_policy.as_ref() {
        checks.extend(policy.required_checks.iter().cloned());
    }
    checks.sort();
    checks.dedup();
    checks
}

pub(super) fn checkpoint_passed_check_count(
    contract: &Contract,
    summary: &serde_json::Value,
) -> u64 {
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
pub(super) fn append_checkpoint_evidence(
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

pub(super) fn synchronize_scenario_coverage_projection(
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

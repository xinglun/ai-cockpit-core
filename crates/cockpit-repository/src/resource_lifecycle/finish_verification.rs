use super::{
    BTreeMap, BTreeSet, Digest, ObserverError, Path, SummaryState, git_blob_bytes, git_json,
    git_text, post_merge_sync_error, require_exact_parent_chain, require_same_git_blob,
    single_parent, valid_git_object_id,
};

pub(super) struct FinishAttemptBindings {
    pub(super) repository_id: String,
    pub(super) contract_digest: Digest,
    pub(super) scope_digest: Digest,
    pub(super) snapshot_digest: Digest,
    pub(super) runtime_version: String,
    pub(super) runtime_digest: Digest,
}

pub(super) fn finish_attempt_bindings(
    root: &Path,
    work_item_id: &str,
    source_head: &str,
    finish_revision: &str,
) -> Result<FinishAttemptBindings, ObserverError> {
    let contract_path = format!(".ai/work-items/active/{work_item_id}.contract.json");
    let contract = git_json(root, source_head, &contract_path)?;
    if contract["workItemId"] != serde_json::json!(work_item_id) {
        return Err(post_merge_sync_error(
            root,
            "source PR Contract does not identify the finish-stage Work Item",
        ));
    }
    let contract_digest = crate::canonical_contract_digest(&contract).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("source PR Contract digest is invalid: {error}"),
        )
    })?;
    let scope_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "scope": contract.get("scope").cloned().unwrap_or_else(|| serde_json::json!([])),
    }))
    .map_err(|error| {
        post_merge_sync_error(
            root,
            format!("source PR Contract scope digest is invalid: {error}"),
        )
    })?;
    let verification = git_json(
        root,
        finish_revision,
        &format!(".ai/evidence/{work_item_id}.verification.json"),
    )?;
    let runtime_digest: Digest = serde_json::from_value(verification["runtimeDigest"].clone())
        .map_err(|error| {
            post_merge_sync_error(
                root,
                format!("finish-stage Runtime digest is invalid: {error}"),
            )
        })?;
    let snapshot_digest: Digest = serde_json::from_value(
        verification["repositorySnapshotDigest"].clone(),
    )
    .map_err(|error| {
        post_merge_sync_error(
            root,
            format!("finish-stage repository snapshot digest is invalid: {error}"),
        )
    })?;
    let runtime_version = verification["runtimeVersion"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| post_merge_sync_error(root, "finish-stage Runtime version is missing"))?
        .to_owned();
    if verification["passed"] != serde_json::json!(true)
        || verification["repositoryId"] != serde_json::json!(crate::repository_id(root).to_string())
        || verification["contractDigest"] != serde_json::json!(contract_digest.to_string())
        || verification["receipt"]["passed"] != serde_json::json!(true)
        || verification["receipt"]["runtimeVersion"] != serde_json::json!(runtime_version)
        || verification["receipt"]["runtimeDigest"] != serde_json::json!(runtime_digest.to_string())
    {
        return Err(post_merge_sync_error(
            root,
            "finish-stage verification does not bind the source Contract and Runtime identity",
        ));
    }
    Ok(FinishAttemptBindings {
        repository_id: crate::repository_id(root).to_string(),
        contract_digest,
        scope_digest,
        snapshot_digest,
        runtime_version,
        runtime_digest,
    })
}

pub(super) fn finish_checkpoint_matches(
    checkpoint: &serde_json::Value,
    filename_digest: &str,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    finish_checkpoint_matches_kind(checkpoint, filename_digest, work_item_id, bindings, false)
}

pub(super) fn finish_checkpoint_matches_kind(
    checkpoint: &serde_json::Value,
    filename_digest: &str,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
    dispatch: bool,
) -> bool {
    const COMMON_FIELDS: &[&str] = &[
        "checkpointId",
        "protocolVersion",
        "schemaVersion",
        "kind",
        "state",
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
        "contractDigest",
        "contractExecutionScopeDigest",
        "repositorySnapshotDigest",
        "postExecutionIdentityValidated",
        "commands",
        "createdAt",
        "passed",
    ];
    let run = checkpoint["kind"] == "verification_run_checkpoint";
    let state = checkpoint["state"].as_str().unwrap_or_default();
    if (state == crate::VERIFICATION_DISPATCH_ADMITTED) != dispatch {
        return false;
    }
    let state_fields: &[&str] = match (run, state) {
        (true, "run_prepared") => &["runId"],
        (true, "run_completed") => &["runId", "parentAttemptId"],
        (true, "interrupted") => &[
            "runId",
            "completedNodes",
            "completedReceipts",
            "unavailableNodes",
            "unstartedNodes",
            "diagnostic",
        ],
        (
            false,
            "execution_prepared"
            | "node_execution_completed"
            | crate::VERIFICATION_DISPATCH_ADMITTED,
        ) => &[
            "executionId",
            "executionRecords",
            "processesSpawned",
            "receipt",
        ],
        (false, "execution_outcome_unavailable") => &[
            "executionId",
            "executionRecords",
            "processesSpawned",
            "receipt",
            "diagnostic",
        ],
        _ => return false,
    };
    let Some(object) = checkpoint.as_object() else {
        return false;
    };
    let Some(checkpoint_id) = checkpoint["checkpointId"]
        .as_str()
        .and_then(|value| value.parse::<Digest>().ok())
    else {
        return false;
    };
    let mut unsigned = object.clone();
    unsigned.remove("checkpointId");
    if object.len() != COMMON_FIELDS.len() + state_fields.len()
        || object.keys().any(|key| {
            !COMMON_FIELDS.contains(&key.as_str()) && !state_fields.contains(&key.as_str())
        })
        || filename_digest
            != checkpoint_id
                .to_string()
                .strip_prefix("sha256:")
                .unwrap_or_default()
        || cockpit_protocol::digest_json(&serde_json::Value::Object(unsigned)).ok()
            != Some(checkpoint_id)
        || checkpoint["protocolVersion"] != 1
        || checkpoint["schemaVersion"] != 1
        || (!run && checkpoint["kind"] != "verification_execution_checkpoint")
        || checkpoint["workItemId"] != work_item_id
        || checkpoint["repositoryId"] != bindings.repository_id
        || checkpoint["runtimeVersion"] != bindings.runtime_version
        || checkpoint["runtimeDigest"] != bindings.runtime_digest.to_string()
        || checkpoint["contractDigest"] != bindings.contract_digest.to_string()
        || checkpoint["contractExecutionScopeDigest"] != bindings.scope_digest.to_string()
        || checkpoint["repositorySnapshotDigest"] != bindings.snapshot_digest.to_string()
        || checkpoint["passed"] != false
        || checkpoint["postExecutionIdentityValidated"] != false
        || !checkpoint["createdAt"]
            .as_str()
            .is_some_and(|value| chrono::DateTime::parse_from_rfc3339(value).is_ok())
        || !finish_checkpoint_digest(&checkpoint[if run { "runId" } else { "executionId" }])
    {
        return false;
    }
    let Some(commands) = finish_attempt_command_index(checkpoint, bindings)
        .filter(|commands| !commands.is_empty() && (run || commands.len() == 1))
    else {
        return false;
    };
    for command in checkpoint["commands"].as_array().into_iter().flatten() {
        let fields = [
            "nodeId",
            "program",
            "args",
            "scope",
            "stage",
            "runner",
            "runtimeDigest",
            "baseCommit",
            "timeoutSeconds",
            "commandDigest",
        ];
        let Some(object) = command.as_object() else {
            return false;
        };
        if object.len() != fields.len() + usize::from(run)
            || object
                .keys()
                .any(|key| !fields.contains(&key.as_str()) && !(run && key == "plannedNode"))
        {
            return false;
        }
        if run {
            let node = &command["plannedNode"];
            if ["nodeId", "program", "args", "timeoutSeconds"]
                .iter()
                .any(|key| node[*key] != command[*key])
                || node["identityBinding"]["commandDigest"] != command["commandDigest"]
                || node["identityBinding"]["repositoryId"] != checkpoint["repositoryId"]
                || node["identityBinding"]["repositorySnapshotDigest"]
                    != checkpoint["repositorySnapshotDigest"]
                || node["identityBinding"]["runtimeDigest"] != checkpoint["runtimeDigest"]
            {
                return false;
            }
        }
    }
    match state {
        "run_prepared" => true,
        "run_completed" => finish_checkpoint_digest(&checkpoint["parentAttemptId"]),
        "interrupted" => {
            finish_interrupted_checkpoint_matches(checkpoint, &commands, work_item_id, bindings)
        }
        "execution_prepared" => {
            checkpoint["receipt"].is_null()
                && checkpoint["executionRecords"]
                    .as_array()
                    .is_some_and(Vec::is_empty)
                && checkpoint["processesSpawned"].as_u64() == Some(0)
        }
        "node_execution_completed" => {
            finish_checkpoint_receipt_matches(
                &checkpoint["receipt"],
                &commands,
                work_item_id,
                bindings,
            ) && checkpoint["executionRecords"] == checkpoint["receipt"]["executionRecords"]
                && checkpoint["processesSpawned"] == checkpoint["receipt"]["processesSpawned"]
        }
        crate::VERIFICATION_DISPATCH_ADMITTED => {
            checkpoint["receipt"].is_null()
                && checkpoint["executionRecords"]
                    .as_array()
                    .is_some_and(Vec::is_empty)
                && checkpoint["processesSpawned"].is_null()
        }
        "execution_outcome_unavailable" => {
            checkpoint["receipt"].is_null()
                && checkpoint["executionRecords"]
                    .as_array()
                    .is_some_and(Vec::is_empty)
                && checkpoint["processesSpawned"].is_null()
                && finish_checkpoint_diagnostic(&checkpoint["diagnostic"], "code")
                && checkpoint["diagnostic"]["code"] == "executor_outcome_unavailable"
        }
        _ => false,
    }
}

fn finish_checkpoint_digest(value: &serde_json::Value) -> bool {
    value
        .as_str()
        .is_some_and(|value| value.parse::<Digest>().is_ok())
}

fn finish_checkpoint_diagnostic(value: &serde_json::Value, discriminator: &str) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == 2
            && value[discriminator]
                .as_str()
                .is_some_and(|value| !value.trim().is_empty())
            && value["message"]
                .as_str()
                .is_some_and(|value| !value.trim().is_empty())
    })
}

fn finish_checkpoint_receipt_matches(
    value: &serde_json::Value,
    commands: &BTreeMap<String, (String, u64)>,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    use cockpit_verification::{PlannedAction, PlannedSatisfaction, PlannedState};
    let Ok(receipt) =
        serde_json::from_value::<cockpit_verification::VerificationReceipt>(value.clone())
    else {
        return false;
    };
    if receipt
        .work_item_id
        .as_deref()
        .is_some_and(|id| id != work_item_id)
        || receipt
            .repository_id
            .as_deref()
            .is_some_and(|id| id != bindings.repository_id)
        || receipt
            .runtime_version
            .as_deref()
            .is_some_and(|version| version != bindings.runtime_version)
        || receipt
            .runtime_digest
            .as_deref()
            .is_some_and(|digest| digest != bindings.runtime_digest.to_string())
        || !finish_attempt_receipt_matches_commands(
            &receipt,
            commands,
            receipt.processes_spawned as u64,
        )
    {
        return false;
    }
    let common_timeout = commands
        .values()
        .next()
        .map(|(_, timeout)| *timeout)
        .filter(|timeout| commands.values().all(|(_, value)| value == timeout));
    let protected_executed = receipt
        .execution_records
        .iter()
        .filter(|record| {
            record.spawned
                && receipt
                    .results
                    .iter()
                    .any(|result| result.node_id == record.node_id && result.protected)
        })
        .count();
    if receipt.timeout_seconds != common_timeout
        || receipt
            .nodes_executed
            .checked_add(receipt.nodes_reused)
            .is_none_or(|count| count > receipt.nodes_planned)
        || receipt.max_concurrent_processes > receipt.nodes_executed
        || (receipt.max_concurrent_processes == 0) != (receipt.nodes_executed == 0)
        || receipt.rerun_stale
            != receipt
                .results
                .iter()
                .filter(|result| {
                    result.action == PlannedAction::Execute && result.state == PlannedState::Stale
                })
                .count()
        || receipt.rerun_unknown
            != receipt
                .results
                .iter()
                .filter(|result| {
                    result.action == PlannedAction::Execute && result.state == PlannedState::Unknown
                })
                .count()
        || receipt.protected_nodes_executed != protected_executed
        || receipt.protected_nodes_skipped
            != receipt
                .results
                .iter()
                .filter(|result| result.protected && result.reused)
                .count()
        || receipt.results.iter().any(|result| {
            result.reused != (result.action == PlannedAction::Reuse)
                || result.reused != (result.satisfied_by == PlannedSatisfaction::ReusedReceipt)
                || (result.reused && (!result.passed || result.timed_out))
                || result
                    .output_digest
                    .as_ref()
                    .is_some_and(|digest| digest.parse::<Digest>().is_err())
        })
    {
        return false;
    }
    receipt.execution_records.iter().all(|record| {
        let result = receipt
            .results
            .iter()
            .find(|result| result.node_id == record.node_id);
        record.deadline_ms > 0
            && (!record.passed || record.termination_signal.is_none())
            && (record.spawned
                || (record.exit_code.is_none()
                    && !record.timed_out
                    && record.termination_signal.is_none()))
            && [&record.stdout_hex, &record.stderr_hex]
                .iter()
                .all(|output| {
                    output.len() % 2 == 0
                        && output
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
            && result.is_some_and(|result| {
                result.output_truncated == (record.stdout_truncated || record.stderr_truncated)
            })
    })
}

fn finish_interrupted_checkpoint_matches(
    checkpoint: &serde_json::Value,
    commands: &BTreeMap<String, (String, u64)>,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    let (Some(completed), Some(receipts), Some(unavailable), Some(unstarted)) = (
        checkpoint["completedNodes"].as_array(),
        checkpoint["completedReceipts"].as_array(),
        checkpoint["unavailableNodes"].as_array(),
        checkpoint["unstartedNodes"].as_array(),
    ) else {
        return false;
    };
    if !finish_checkpoint_diagnostic(&checkpoint["diagnostic"], "phase") {
        return false;
    }
    let mut observed = BTreeSet::new();
    let mut completed_nodes = Vec::new();
    for receipt in receipts {
        let Some(results) = receipt["results"]
            .as_array()
            .filter(|results| !results.is_empty())
        else {
            return false;
        };
        let mut subset = BTreeMap::new();
        for result in results {
            let Some(node) = result["nodeId"].as_str() else {
                return false;
            };
            let Some(command) = commands.get(node) else {
                return false;
            };
            if !observed.insert(node.to_owned()) {
                return false;
            }
            subset.insert(node.to_owned(), command.clone());
            completed_nodes.push(serde_json::json!(node));
        }
        if !finish_checkpoint_receipt_matches(receipt, &subset, work_item_id, bindings) {
            return false;
        }
    }
    if *completed != completed_nodes {
        return false;
    }
    for unavailable in unavailable {
        let Some(node) = unavailable["nodeId"].as_str() else {
            return false;
        };
        if unavailable
            .as_object()
            .is_none_or(|object| object.len() != 3)
            || unavailable["executionState"] != "unknown"
            || !unavailable["diagnostic"].is_string()
            || !commands.contains_key(node)
            || !observed.insert(node.to_owned())
        {
            return false;
        }
    }
    for node in unstarted {
        let Some(node) = node.as_str() else {
            return false;
        };
        if !commands.contains_key(node) || !observed.insert(node.to_owned()) {
            return false;
        }
    }
    observed.len() == commands.len()
}

pub(super) fn validate_finish_checkpoint_parent(
    root: &Path,
    revision: &str,
    preserved_revision: &str,
    checkpoint: &serde_json::Value,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> Result<(), ObserverError> {
    if checkpoint["kind"] != "verification_run_checkpoint" || checkpoint["state"] != "run_completed"
    {
        return Ok(());
    }
    let suffix = checkpoint["parentAttemptId"]
        .as_str()
        .and_then(|id| id.strip_prefix("sha256:"))
        .unwrap_or_default();
    let path = format!(".ai/evidence/{work_item_id}.verification-attempt.{suffix}.json");
    let parent = git_json(root, revision, &path)?;
    let mut commands = checkpoint["commands"].clone();
    for command in commands.as_array_mut().into_iter().flatten() {
        if let Some(command) = command.as_object_mut() {
            command.remove("plannedNode");
        }
    }
    if parent["kind"] != "verification_attempt"
        || parent["state"] != "execution_completed"
        || parent["passed"] != true
        || parent["runId"] != checkpoint["runId"]
        || parent["commands"] != commands
        || !finish_attempt_matches(&parent, suffix, work_item_id, bindings)
    {
        return Err(post_merge_sync_error(
            root,
            "run checkpoint does not link an actual successful attempt",
        ));
    }
    require_same_git_blob(root, revision, preserved_revision, &path)?;
    Ok(())
}

pub(super) fn finish_attempt_matches(
    attempt: &serde_json::Value,
    filename_digest: &str,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    if matches!(
        attempt["kind"].as_str(),
        Some("verification_run_checkpoint" | "verification_execution_checkpoint")
    ) {
        return finish_checkpoint_matches(attempt, filename_digest, work_item_id, bindings);
    }
    let Some(attempt_id) = attempt
        .get("attemptId")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
    else {
        return false;
    };
    let mut unsigned = attempt.clone();
    let Some(unsigned_object) = unsigned.as_object_mut() else {
        return false;
    };
    unsigned_object.remove("attemptId");
    let Ok(content_digest) = cockpit_protocol::digest_json(&unsigned) else {
        return false;
    };
    let state = attempt["state"].as_str().unwrap_or_default();
    let passed = attempt["passed"].as_bool();
    let process_count = attempt["processesSpawned"].as_u64();
    let records = attempt
        .get("executionRecords")
        .and_then(serde_json::Value::as_array);
    if filename_digest
        != attempt_id
            .to_string()
            .strip_prefix("sha256:")
            .unwrap_or_default()
        || content_digest != attempt_id
        || attempt["protocolVersion"] != serde_json::json!(1)
        || attempt["schemaVersion"] != serde_json::json!(1)
        || attempt["kind"] != serde_json::json!("verification_attempt")
        || attempt["workItemId"] != serde_json::json!(work_item_id)
        || attempt["repositoryId"] != serde_json::json!(bindings.repository_id)
        || attempt["contractDigest"] != serde_json::json!(bindings.contract_digest.to_string())
        || attempt["contractExecutionScopeDigest"]
            != serde_json::json!(bindings.scope_digest.to_string())
        || attempt["repositorySnapshotDigest"]
            != serde_json::json!(bindings.snapshot_digest.to_string())
        || attempt["runtimeVersion"] != serde_json::json!(bindings.runtime_version)
        || attempt["runtimeDigest"] != serde_json::json!(bindings.runtime_digest.to_string())
        || !attempt["createdAt"]
            .as_str()
            .is_some_and(|value| chrono::DateTime::parse_from_rfc3339(value).is_ok())
        || passed.is_none()
        || process_count.is_none()
        || records.is_none()
    {
        return false;
    }

    let Some(commands) = finish_attempt_command_index(attempt, bindings) else {
        return false;
    };

    match state {
        "precondition_rejected" => {
            passed == Some(false)
                && process_count == Some(0)
                && records.is_some_and(Vec::is_empty)
                && attempt["receipt"].is_null()
        }
        "execution_failed" | "execution_completed" | "formal_receipt_rejected" => {
            let Some(receipt_value) = attempt.get("receipt").filter(|value| !value.is_null())
            else {
                return false;
            };
            let Ok(receipt) = serde_json::from_value::<cockpit_verification::VerificationReceipt>(
                receipt_value.clone(),
            ) else {
                return false;
            };
            let expected_passed = state != "execution_failed";
            let receipt_records =
                serde_json::to_value(&receipt.execution_records).unwrap_or_default();
            let state_consistent = match state {
                "execution_failed" => passed == Some(false),
                "execution_completed" => passed == Some(true),
                "formal_receipt_rejected" => {
                    passed == Some(true)
                        && attempt["diagnostic"]["code"]
                            .as_str()
                            .is_some_and(|value| !value.is_empty())
                        && attempt["diagnostic"]["message"]
                            .as_str()
                            .is_some_and(|value| !value.is_empty())
                }
                _ => false,
            };
            receipt.work_item_id.as_deref() == Some(work_item_id)
                && receipt.repository_id.as_deref() == Some(bindings.repository_id.as_str())
                && receipt.runtime_version.as_deref() == Some(bindings.runtime_version.as_str())
                && receipt.runtime_digest.as_deref()
                    == Some(bindings.runtime_digest.to_string().as_str())
                && receipt.passed == expected_passed
                && attempt["executionRecords"] == receipt_records
                && attempt["processesSpawned"].as_u64() == Some(receipt.processes_spawned as u64)
                && state_consistent
                && finish_attempt_receipt_matches_commands(
                    &receipt,
                    &commands,
                    process_count.unwrap_or_default(),
                )
        }
        _ => false,
    }
}

fn finish_attempt_command_index(
    attempt: &serde_json::Value,
    bindings: &FinishAttemptBindings,
) -> Option<BTreeMap<String, (String, u64)>> {
    let commands = attempt.get("commands")?.as_array()?;
    let mut index = BTreeMap::new();
    for command in commands {
        let node_id = command
            .get("nodeId")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())?;
        let command_digest = command
            .get("commandDigest")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<Digest>().ok())?
            .to_string();
        let runtime_digest = command
            .get("runtimeDigest")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<Digest>().ok())?;
        let timeout_seconds = command
            .get("timeoutSeconds")
            .and_then(serde_json::Value::as_u64)
            .filter(|value| *value > 0)?;
        if command
            .get("program")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|value| value.trim().is_empty())
            || !command
                .get("args")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|values| values.iter().all(serde_json::Value::is_string))
            || !command
                .get("scope")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|values| values.iter().all(serde_json::Value::is_string))
            || command
                .get("stage")
                .and_then(serde_json::Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
            || command
                .get("runner")
                .and_then(serde_json::Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
            || command.get("baseCommit").is_none_or(|value| {
                !value.is_null() && !value.as_str().is_some_and(valid_git_object_id)
            })
            || runtime_digest != bindings.runtime_digest
            || index
                .insert(node_id.to_owned(), (command_digest, timeout_seconds))
                .is_some()
        {
            return None;
        }
    }
    Some(index)
}

fn finish_attempt_receipt_matches_commands(
    receipt: &cockpit_verification::VerificationReceipt,
    commands: &BTreeMap<String, (String, u64)>,
    attempt_processes_spawned: u64,
) -> bool {
    if commands.is_empty()
        || receipt.nodes_planned != commands.len()
        || receipt.results.len() != commands.len()
        || receipt.nodes_executed != receipt.execution_records.len()
    {
        return false;
    }

    let mut results_by_node = BTreeMap::new();
    for result in &receipt.results {
        if !commands.contains_key(&result.node_id)
            || results_by_node
                .insert(result.node_id.as_str(), result)
                .is_some()
        {
            return false;
        }
    }
    if results_by_node.len() != commands.len()
        || receipt.nodes_reused
            != receipt
                .results
                .iter()
                .filter(|result| result.reused)
                .count()
        || receipt.passed != receipt.results.iter().all(|result| result.passed)
    {
        return false;
    }

    let mut record_ids = BTreeSet::new();
    let mut processes_spawned = 0_u64;
    let mut process_spawn_failures = 0_u64;
    for record in &receipt.execution_records {
        let Some((command_digest, timeout_seconds)) = commands.get(&record.node_id) else {
            return false;
        };
        if !record_ids.insert(record.node_id.as_str())
            || record.command_digest != *command_digest
            || record.timeout_seconds != *timeout_seconds
        {
            return false;
        }
        let Some(result) = results_by_node.get(record.node_id.as_str()) else {
            return false;
        };
        if result.reused || result.passed != record.passed || result.timed_out != record.timed_out {
            return false;
        }
        if record.passed && (!record.spawned || record.exit_code != Some(0) || record.timed_out) {
            return false;
        }
        if record.spawned {
            processes_spawned = processes_spawned.saturating_add(1);
        } else {
            process_spawn_failures = process_spawn_failures.saturating_add(1);
        }
    }

    let passed_non_reused_results_have_records = receipt
        .results
        .iter()
        .filter(|result| result.passed && !result.reused)
        .all(|result| record_ids.contains(result.node_id.as_str()));

    passed_non_reused_results_have_records
        && attempt_processes_spawned == processes_spawned
        && receipt.processes_spawned as u64 == processes_spawned
        && receipt.process_spawn_failures as u64 == process_spawn_failures
}

pub(super) fn validate_finish_attempt_history(
    root: &Path,
    work_item_id: &str,
    source_head: &str,
    finish_revision: &str,
    sync_merge: &str,
) -> Result<(), ObserverError> {
    let range = format!("{source_head}..{finish_revision}");
    let commits =
        git_text(root, &["rev-list", "--first-parent", "--reverse", &range]).ok_or_else(|| {
            post_merge_sync_error(root, "cannot enumerate finish-stage first-parent history")
        })?;
    let commits = commits
        .lines()
        .filter(|commit| !commit.is_empty())
        .collect::<Vec<_>>();
    if commits.last().copied() != Some(finish_revision) {
        return Err(post_merge_sync_error(
            root,
            "finish revision is not on the exact first-parent chain from the source PR head",
        ));
    }
    let bindings = finish_attempt_bindings(root, work_item_id, source_head, finish_revision)?;
    let mut predecessor = source_head;
    for commit in commits.iter().take(commits.len().saturating_sub(1)) {
        require_exact_parent_chain(root, commit, &[predecessor])?;
        let changes = git_text(
            root,
            &[
                "diff-tree",
                "--raw",
                "--no-commit-id",
                "-r",
                "--no-renames",
                predecessor,
                commit,
            ],
        )
        .ok_or_else(|| post_merge_sync_error(root, "cannot inspect pre-finish commit"))?;
        let prefix = format!(".ai/evidence/{work_item_id}.verification-attempt.");
        let (metadata, path) = changes.trim_end().split_once('\t').ok_or_else(|| {
            post_merge_sync_error(root, "pre-finish commit must append one attempt artifact")
        })?;
        let fields = metadata.split_whitespace().collect::<Vec<_>>();
        if changes.lines().count() != 1
            || fields.len() != 5
            || fields[0] != ":000000"
            || fields[1] != "100644"
            || fields[4] != "A"
            || !path.starts_with(&prefix)
            || !path.ends_with(".json")
        {
            return Err(post_merge_sync_error(
                root,
                format!(
                    "pre-finish commit contains a change other than one immutable verification attempt: {commit}"
                ),
            ));
        }
        let suffix = path
            .strip_prefix(&prefix)
            .and_then(|value| value.strip_suffix(".json"))
            .ok_or_else(|| {
                post_merge_sync_error(root, "verification attempt artifact path is malformed")
            })?;
        if suffix.len() != 64 || !suffix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(post_merge_sync_error(
                root,
                "verification attempt filename digest is malformed",
            ));
        }
        let attempt = git_json(root, commit, path)?;
        if !finish_attempt_matches(&attempt, suffix, work_item_id, &bindings) {
            return Err(post_merge_sync_error(
                root,
                "verification attempt content, Runtime receipt, or Contract/snapshot identity binding is invalid",
            ));
        }
        validate_finish_checkpoint_parent(
            root,
            finish_revision,
            sync_merge,
            &attempt,
            work_item_id,
            &bindings,
        )?;
        require_same_git_blob(root, commit, sync_merge, path)?;
        predecessor = commit;
    }
    require_exact_parent_chain(root, finish_revision, &[predecessor])?;
    Ok(())
}

pub(super) fn local_archive_regular_json(
    root: &Path,
    revision: &str,
    path: &str,
) -> Result<serde_json::Value, ObserverError> {
    if !git_text(root, &["ls-tree", revision, "--", path])
        .is_some_and(|entry| entry.starts_with("100644 blob "))
    {
        return Err(post_merge_sync_error(
            root,
            format!("archive transition requires a regular committed record: {path}"),
        ));
    }
    git_json(root, revision, path)
}

fn local_finish_retry_is_bound(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    predecessor: &serde_json::Value,
    finish: &serde_json::Value,
) -> Result<bool, ObserverError> {
    let Some(path) = predecessor["recoveryRetryDecisionPath"].as_str() else {
        return Ok(false);
    };
    let Some(digest) = predecessor["recoveryRetryDecisionDigest"].as_str() else {
        return Ok(false);
    };
    let prefix = format!(".ai/decisions/{work_item_id}.recovery");
    let versioned = path
        .strip_prefix(&format!("{prefix}."))
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|name| {
            name.len() == 64
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        });
    if predecessor["recoveryRetryPending"] != true
        || predecessor["state"].as_str() != Some(SummaryState::Checkpointed.as_str())
        || (path != format!("{prefix}.json") && !versioned)
        || finish["recoveryRetryConsumed"]["decisionPath"] != path
        || finish["recoveryRetryConsumed"]["decisionDigest"] != digest
        || !finish["taskOutcomeProjectionPolicy"].is_object()
        || !finish["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_object()
    {
        return Ok(false);
    }
    let decision = local_archive_regular_json(root, finish_revision, path)?;
    let actual = cockpit_protocol::digest_json(&decision)
        .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
    Ok(actual.to_string() == digest
        && decision["decision"] == "retry"
        && decision["workItemId"] == work_item_id
        && decision["predecessorWorkItemId"] == work_item_id)
}

pub(super) fn finish_has_policy_bound_task_outcome_projection(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    allow_local_retry: bool,
) -> Result<bool, ObserverError> {
    use cockpit_protocol::{
        TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION, TASK_OUTCOME_JSON_FORMAT,
        TASK_OUTCOME_JSON_SCHEMA_VERSION, TASK_OUTCOME_MARKDOWN_RENDERER,
        TASK_OUTCOME_MARKDOWN_RENDERER_VERSION, TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION,
        TaskOutcomeProjectionFinishBinding, TaskOutcomeProjectionPolicy,
    };

    let active = format!(".ai/work-items/active/{work_item_id}");
    let parent = single_parent(root, finish_revision)?;
    let predecessor = git_json(root, &parent, &format!("{active}.summary.json"))?;
    let finish = git_json(root, finish_revision, &format!("{active}.summary.json"))?;
    let retry = allow_local_retry
        && local_finish_retry_is_bound(root, work_item_id, finish_revision, &predecessor, &finish)?;
    let predecessor_policy = if retry || predecessor["taskOutcomeProjectionPolicy"].is_null() {
        None
    } else {
        Some(
            serde_json::from_value::<TaskOutcomeProjectionPolicy>(
                predecessor["taskOutcomeProjectionPolicy"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("pre-finish projection policy is invalid: {error}"),
                )
            })?,
        )
    };
    if !retry && !predecessor["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null() {
        return Err(post_merge_sync_error(
            root,
            "pre-finish Summary already contains a Task Outcome finish binding",
        ));
    }
    let finish_policy = if finish["taskOutcomeProjectionPolicy"].is_null() {
        None
    } else {
        Some(
            serde_json::from_value::<TaskOutcomeProjectionPolicy>(
                finish["taskOutcomeProjectionPolicy"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("finish projection policy is invalid: {error}"),
                )
            })?,
        )
    };
    let finish_binding = if finish["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null()
    {
        None
    } else {
        Some(
            serde_json::from_value::<TaskOutcomeProjectionFinishBinding>(
                finish["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("finish projection binding is invalid: {error}"),
                )
            })?,
        )
    };
    match (finish_policy, finish_binding) {
        (None, None) if predecessor_policy.is_none() => Ok(false),
        (Some(policy), Some(binding)) => {
            let policy_digest = cockpit_protocol::digest_json(&policy)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
            if predecessor_policy
                .as_ref()
                .is_some_and(|predecessor| predecessor != &policy)
                || !matches!(
                    policy.schema_version,
                    TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION
                        | TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION
                )
                || policy.json_format != TASK_OUTCOME_JSON_FORMAT
                || policy.json_schema_version != TASK_OUTCOME_JSON_SCHEMA_VERSION
                || policy.markdown_renderer != TASK_OUTCOME_MARKDOWN_RENDERER
                || policy.markdown_renderer_version != TASK_OUTCOME_MARKDOWN_RENDERER_VERSION
                || policy.work_item_id != work_item_id
                || policy.repository_id.trim().is_empty()
                || policy.producer_runtime_version.trim().is_empty()
                || binding.schema_version != 1
                || binding.projection_policy_digest != policy_digest
            {
                return Err(post_merge_sync_error(
                    root,
                    "fixed finish Task Outcome policy or binding is unsupported or inconsistent",
                ));
            }
            if policy.schema_version == TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION {
                let relative = format!("{active}.contract.json");
                let bytes = git_blob_bytes(root, finish_revision, &relative)?;
                let contract = crate::parse_contract_document(&bytes, &root.join(&relative))?;
                crate::require_outcome_usage_policy(
                    &policy,
                    &contract.contract,
                    &root.join(relative),
                )?;
                if contract.digest != policy.contract_digest {
                    return Err(post_merge_sync_error(
                        root,
                        "finish-bound usage does not name the exact committed Contract",
                    ));
                }
            }
            let report =
                git_blob_bytes(root, finish_revision, &format!("{active}.task-report.json"))?;
            let markdown =
                git_blob_bytes(root, finish_revision, &format!("{active}.task-report.md"))?;
            if binding.task_report_json_digest != Digest::sha256_bytes(&report)
                || binding.task_report_markdown_digest != Digest::sha256_bytes(&markdown)
            {
                return Err(post_merge_sync_error(
                    root,
                    "fixed finish Task Outcome binding does not match report bytes",
                ));
            }
            Ok(true)
        }
        _ => Err(post_merge_sync_error(
            root,
            "Task Outcome projection policy was removed, introduced, or left unbound at finish",
        )),
    }
}

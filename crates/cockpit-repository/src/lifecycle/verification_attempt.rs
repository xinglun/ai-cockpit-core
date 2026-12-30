use super::*;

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
pub(super) fn persist_verification_attempt_internal(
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

pub(super) fn contract_execution_scope_digest(path: &Path) -> Result<Digest, ObserverError> {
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

pub(super) fn verification_attempt_content_digest_matches(attempt: &serde_json::Value) -> bool {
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

pub(super) fn observed_attempt_command_result(record: &serde_json::Value) -> Option<&'static str> {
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

pub(super) fn summarize_cleanup_unknown_command_results(
    records: &[serde_json::Value],
) -> Option<&'static str> {
    if !records
        .iter()
        .any(|record| record["cleanupUncertainty"].is_object())
    {
        return None;
    }
    let mut summary = "succeeded";
    for record in records {
        match observed_attempt_command_result(record)? {
            "failed" => summary = "failed",
            "unknown" if summary != "failed" => summary = "unknown",
            _ => {}
        }
    }
    Some(summary)
}

#[cfg(test)]
mod cleanup_observation_tests {
    use super::{observed_attempt_command_result, summarize_cleanup_unknown_command_results};
    use serde_json::{Value, json};

    fn reference(records: &[Value]) -> Option<&'static str> {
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

    #[test]
    fn pending_cleanup_preserves_precedence_and_rejects_late_contradictions() {
        let cases = [
            json!({"timedOut":false,"exitCode":0}),
            json!({"timedOut":false,"exitCode":2}),
            json!({"timedOut":false,"terminationSignal":15}),
            json!({"timedOut":true}),
            json!({"timedOut":false,"exitCode":0,"cleanupUncertainty":{},"commandResult":"succeeded"}),
            json!({"timedOut":false,"exitCode":1,"cleanupUncertainty":{},"commandResult":"failed"}),
            json!({"timedOut":true,"cleanupUncertainty":{},"commandResult":"unknown"}),
            json!({"timedOut":false,"exitCode":0,"cleanupUncertainty":{},"commandResult":"failed"}),
            json!({"timedOut":false,"exitCode":0,"cleanupUncertainty":{}}),
        ];
        assert_eq!(summarize_cleanup_unknown_command_results(&[]), None);
        for a in &cases {
            for b in &cases {
                for c in &cases {
                    let records = [a.clone(), b.clone(), c.clone()];
                    assert_eq!(
                        summarize_cleanup_unknown_command_results(&records),
                        reference(&records),
                        "{records:?}"
                    );
                }
            }
        }
    }
}

pub(super) type VerificationAttemptCandidate =
    (String, Option<String>, CurrentVerificationAttemptProjection);

pub(super) type CurrentVerificationAttemptObservations = (
    Option<CurrentVerificationAttemptProjection>,
    Option<CurrentVerificationAttemptProjection>,
);

fn compare_verification_attempts(
    left: &VerificationAttemptCandidate,
    right: &VerificationAttemptCandidate,
) -> std::cmp::Ordering {
    left.0
        .cmp(&right.0)
        .then_with(|| left.2.attempt_id.cmp(&right.2.attempt_id))
}

pub(super) fn select_current_verification_attempt_projection(
    mut candidates: Vec<VerificationAttemptCandidate>,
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
        .max_by(compare_verification_attempts)
        .map(|(_, _, projection)| projection)
}

fn unambiguous_latest_verification_failure(
    candidates: &[VerificationAttemptCandidate],
) -> Option<&str> {
    let mut latest: Option<(
        chrono::DateTime<chrono::Utc>,
        &CurrentVerificationAttemptProjection,
    )> = None;
    let mut tied = false;
    let observed_now = chrono::Utc::now();
    for (created_at, _, candidate) in candidates {
        let created_at = chrono::DateTime::parse_from_rfc3339(created_at)
            .ok()?
            .to_utc();
        if created_at > observed_now {
            return None;
        }
        match latest
            .as_ref()
            .map(|(observed_at, _)| created_at.cmp(observed_at))
        {
            None | Some(std::cmp::Ordering::Greater) => {
                latest = Some((created_at, candidate));
                tied = false;
            }
            Some(std::cmp::Ordering::Equal) => tied = true,
            Some(std::cmp::Ordering::Less) => {}
        }
    }
    let (_, candidate) = latest?;
    (!tied && candidate.state == "execution_failed").then_some(candidate.attempt_id.as_str())
}

pub(super) fn select_current_verification_attempt_observations(
    mut candidates: Vec<VerificationAttemptCandidate>,
) -> CurrentVerificationAttemptObservations {
    let latest_id = unambiguous_latest_verification_failure(&candidates).map(str::to_owned);
    let latest_failure = candidates
        .extract_if(.., |(_, _, candidate)| {
            candidate.state == "execution_failed"
        })
        .find(|(_, _, candidate)| latest_id.as_deref() == Some(candidate.attempt_id.as_str()))
        .map(|(_, _, candidate)| candidate);
    candidates.retain(|(_, _, candidate)| candidate.state != "execution_failed");
    (
        select_current_verification_attempt_projection(candidates),
        latest_failure,
    )
}

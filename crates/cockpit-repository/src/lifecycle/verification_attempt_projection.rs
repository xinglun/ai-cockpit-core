use super::*;

pub(crate) const VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE: &str =
    "verification_attempt_advisory_unavailable";

pub(crate) enum VerificationAttemptAdvisory {
    Observed(Option<Box<CurrentVerificationAttemptObservations>>),
    Unavailable,
}

struct AttemptAdvisoryBinding {
    evidence_dir: PathBuf,
    evidence_dir_present: bool,
    expected_contract_digest: String,
    expected_scope_digest: String,
    expected_snapshot_digest: String,
    expected_repository_id: String,
}

#[cfg(test)]
thread_local! {
    pub(super) static FAIL_ATTEMPT_ADVISORY_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn current_verification_attempt_projection(
    root: &Path,
    work_item_id: &str,
    contract_path: &Path,
    snapshot: &RepositorySnapshot,
    runtime: Option<&RuntimeContext>,
    projected_snapshot_digest: Option<&Digest>,
    observe_retryable_failure: bool,
) -> Result<VerificationAttemptAdvisory, ObserverError> {
    let bind = || -> Result<AttemptAdvisoryBinding, ObserverError> {
        let evidence_dir = root.join(".ai/evidence");
        let evidence_dir_present = match fs::symlink_metadata(&evidence_dir) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: evidence_dir,
                    message: "verification attempt evidence directory must be a real directory"
                        .into(),
                });
            }
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(source) => {
                return Err(ObserverError::Read {
                    path: evidence_dir,
                    source,
                });
            }
        };
        Ok(AttemptAdvisoryBinding {
            evidence_dir,
            evidence_dir_present,
            expected_contract_digest: contract_digest(contract_path)?.to_string(),
            expected_scope_digest: contract_execution_scope_digest(contract_path)?.to_string(),
            expected_snapshot_digest: match projected_snapshot_digest {
                Some(digest) => digest.to_string(),
                None => snapshot_digest(snapshot)?.to_string(),
            },
            expected_repository_id: repository_id(root).to_string(),
        })
    };
    project_attempt_advisory!(bind(), |binding| {
        scan_attempt_advisory(
            root,
            work_item_id,
            runtime,
            observe_retryable_failure,
            binding,
        )
        .map(|attempts| (attempts.0.is_some() || attempts.1.is_some()).then(|| Box::new(attempts)))
    })
}

fn scan_attempt_advisory(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    observe_retryable_failure: bool,
    binding: AttemptAdvisoryBinding,
) -> std::io::Result<CurrentVerificationAttemptObservations> {
    let AttemptAdvisoryBinding {
        evidence_dir,
        evidence_dir_present,
        expected_contract_digest,
        expected_scope_digest,
        expected_snapshot_digest,
        expected_repository_id,
    } = binding;
    if !evidence_dir_present {
        return Ok((None, None));
    }
    #[cfg(test)]
    if FAIL_ATTEMPT_ADVISORY_READ.with(std::cell::Cell::get) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let entries = fs::read_dir(&evidence_dir)?;
    let filename_prefix = format!("{work_item_id}.verification-attempt.");
    let mut candidates = Vec::new();
    let mut advisory_clock_incomplete = false;

    for entry in entries {
        let entry = entry?;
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
        let file_type = entry.file_type()?;
        if !file_type.is_file() || file_type.is_symlink() {
            continue;
        }
        let metadata = entry.metadata()?;
        if metadata.len() > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES {
            continue;
        }
        let bytes = super::super::read_governance_bytes(entry.path())?;
        let Ok(attempt) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let attempt_state = attempt["state"].as_str().unwrap_or_default();
        let cleanup_unknown =
            attempt_state == "cleanup_unknown" && attempt["passed"] == serde_json::json!(false);
        let execution_failed = observe_retryable_failure
            && runtime.is_some()
            && attempt_state == "execution_failed"
            && attempt["passed"] == serde_json::json!(false);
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
            || !(completed || cleanup_unknown || execution_failed)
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
            || (execution_failed
                && (records.iter().any(|record| {
                    !record["cleanupUncertainty"].is_null()
                        || observed_attempt_command_result(record).is_none()
                        || !commands.iter().any(|command| {
                            command["nodeId"] == record["nodeId"]
                                && command["commandDigest"] == record["commandDigest"]
                        })
                }) || !records.iter().any(|record| {
                    record["passed"] == serde_json::json!(false)
                        && observed_attempt_command_result(record) == Some("failed")
                })))
        {
            continue;
        }
        if (cleanup_unknown || execution_failed)
            && serde_json::from_value::<cockpit_verification::VerificationReceipt>(receipt.clone())
                .is_err()
        {
            continue;
        }
        let state = attempt_state;
        let command_result = if execution_failed {
            Some("failed".to_owned())
        } else if cleanup_unknown {
            summarize_cleanup_unknown_command_results(records).map(str::to_owned)
        } else {
            None
        };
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
            advisory_clock_incomplete = true;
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

    let (existing, failure) = select_current_verification_attempt_observations(candidates);
    Ok((
        existing,
        (!advisory_clock_incomplete).then_some(failure).flatten(),
    ))
}

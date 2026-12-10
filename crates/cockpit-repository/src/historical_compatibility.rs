use super::{
    MAX_EXTERNAL_EVIDENCE_BYTES, is_regular_non_symlink, ordinary_cleanup_binding_from_decision,
    read_json, recovery_decision_error, reject_duplicate_json_keys,
    status_projection::discover_worktree_layout, validate_recovery_predecessor_bindings,
    validate_recovery_successor_binding, verify_archive_manifest, work_item_artifact_path,
};
use chrono::{DateTime, Utc};
use cockpit_core::Digest;
use cockpit_protocol::{
    Contract, HumanDecision, RecoveryDecisionReceipt, ResourceFinalizationDisposition,
    ResourceFinalizationReceipt, RuntimeContext,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(crate) fn close_decision_is_valid_for_status(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> bool {
    if !super::legacy_closeout_source::integrity_allows_close(root, work_item_id, repository_id) {
        return false;
    }
    close_decision_is_valid_without_source_registration(root, work_item_id, repository_id)
}

pub(super) fn close_decision_is_valid_without_source_registration(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> bool {
    let path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return false;
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return false;
    }
    let Ok(value) = read_json(&path) else {
        return false;
    };
    if value.get("workItemId").and_then(serde_json::Value::as_str) != Some(work_item_id)
        || value
            .get("repositoryId")
            .and_then(serde_json::Value::as_str)
            != Some(repository_id)
        || value.get("state").and_then(serde_json::Value::as_str) != Some("closed")
        || value
            .get("decisionState")
            .and_then(serde_json::Value::as_str)
            != Some("confirmed")
    {
        return false;
    }
    let Some(structured) = value.get("structuredDecision").cloned() else {
        return false;
    };
    let Ok(decision) = serde_json::from_value::<HumanDecision>(structured) else {
        return false;
    };
    if [
        decision.decision.as_str(),
        decision.actor.as_str(),
        decision.authority_source.as_str(),
        decision.reason.as_str(),
        decision.decided_at.as_str(),
    ]
    .iter()
    .any(|value| value.trim().is_empty())
    {
        return false;
    }
    if value
        .get("humanDecision")
        .and_then(serde_json::Value::as_str)
        != Some(decision.decision.as_str())
    {
        return false;
    }
    if !recovered_closeout_files_valid(root, work_item_id, repository_id) {
        return false;
    }
    if is_canonical_close_decision(&decision.decision) {
        return true;
    }

    historical_legacy_close_decision_is_valid(root, &value, work_item_id, repository_id)
}

fn recovered_closeout_files_valid(root: &Path, work_item_id: &str, repository_id: &str) -> bool {
    let receipt_relative =
        format!(".ai/decisions/{work_item_id}.cross-checkout-closeout-recovery.json");
    let origin_relative =
        format!(".ai/decisions/{work_item_id}.cross-checkout-closeout-origin.json");
    let origin_present = match fs::symlink_metadata(root.join(&origin_relative)) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return false,
    };
    let receipt_path = root.join(&receipt_relative);
    let metadata = match fs::symlink_metadata(&receipt_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return !origin_present,
        Err(_) => return false,
    };
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64
    {
        return false;
    }
    let Ok(receipt) = read_json(&receipt_path) else {
        return false;
    };
    if receipt["kind"] != "cross_checkout_closeout_recovery"
        || receipt["workItemId"] != work_item_id
        || receipt["destinationRepositoryId"] != repository_id
    {
        return false;
    }
    if origin_present || receipt["schemaVersion"] != 1 || receipt.get("originBinding").is_some() {
        if receipt["schemaVersion"] != 2 || !origin_present {
            return false;
        }
        let origin_path = root.join(&origin_relative);
        let Ok(metadata) = fs::symlink_metadata(&origin_path) else {
            return false;
        };
        if metadata.file_type().is_symlink()
            || !metadata.is_file()
            || metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64
        {
            return false;
        }
        for parent in [root.join(".ai"), root.join(".ai/decisions")] {
            if !fs::symlink_metadata(parent)
                .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            {
                return false;
            }
        }
        let Ok(bytes) = super::read_governance_bytes(&origin_path) else {
            return false;
        };
        if reject_duplicate_json_keys(&bytes).is_err() {
            return false;
        }
        let Ok(origin) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            return false;
        };
        if origin["schemaVersion"] != 1
            || origin["kind"] != "cross_checkout_closeout_origin"
            || origin["requiredRecoveryReceipt"]
                != serde_json::json!({"path": receipt_relative, "schemaVersion": 2})
            || receipt["originBinding"]
                != serde_json::json!({"path": origin_relative, "digest": Digest::sha256_bytes(&bytes)})
            || origin["sourceRepositoryId"] != repository_id
            || ![
                "workItemId",
                "sourceRepositoryId",
                "destinationRepositoryId",
                "sourceSnapshotDigest",
                "contractDigest",
                "providerFacts",
                "runtimeVersion",
                "runtimeDigest",
                "fileDigests",
            ]
            .iter()
            .all(|key| origin.get(*key).is_some() && origin.get(*key) == receipt.get(*key))
            || ![
                "sourceSnapshotDigest",
                "contractDigest",
                "runtimeDigest",
                "destinationSnapshotDigest",
            ]
            .iter()
            .all(|key| {
                receipt[*key]
                    .as_str()
                    .is_some_and(super::valid_sha256_digest)
            })
            || !receipt["runtimeVersion"]
                .as_str()
                .is_some_and(|v| !v.trim().is_empty())
            || !receipt["createdAt"]
                .as_str()
                .is_some_and(|v| DateTime::parse_from_rfc3339(v).is_ok())
            || origin["closeDecision"]["path"] != format!(".ai/decisions/{work_item_id}.close.json")
            || !origin["fileDigests"].as_array().is_some_and(|files| {
                files
                    .iter()
                    .filter(|file| **file == origin["closeDecision"])
                    .count()
                    == 1
            })
            || !super::lifecycle::closeout_recovery_payload_matches(
                root,
                work_item_id,
                repository_id,
                &origin,
            )
        {
            return false;
        }
    }
    let Some(files) = receipt["fileDigests"].as_array() else {
        return false;
    };
    if files.is_empty() || files.len() > 128 {
        return false;
    }
    let mut seen = BTreeSet::new();
    for file in files {
        let (Some(relative), Some(expected), Some(size)) = (
            file["path"].as_str(),
            file["digest"].as_str(),
            file["sizeBytes"].as_u64(),
        ) else {
            return false;
        };
        let relative_path = Path::new(relative);
        if relative_path.is_absolute()
            || relative_path
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
            || !relative_path.starts_with(".ai")
            || !seen.insert(relative)
            || size > MAX_EXTERNAL_EVIDENCE_BYTES as u64
        {
            return false;
        }
        let allowed = [
            format!(".ai/work-items/archive/{work_item_id}."),
            format!(".ai/evidence/{work_item_id}."),
            format!(".ai/decisions/{work_item_id}."),
        ]
        .iter()
        .any(|prefix| relative.starts_with(prefix));
        if !allowed {
            return false;
        }
        let path = root.join(relative_path);
        let mut parent = root.to_path_buf();
        for component in relative_path
            .components()
            .take(relative_path.components().count() - 1)
        {
            parent.push(component.as_os_str());
            let Ok(metadata) = fs::symlink_metadata(&parent) else {
                return false;
            };
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return false;
            }
        }
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            return false;
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() != size {
            return false;
        }
        let Ok(bytes) = super::read_governance_bytes(&path) else {
            return false;
        };
        if Digest::sha256_bytes(&bytes).as_str() != expected {
            return false;
        }
    }
    if ![
        format!(".ai/decisions/{work_item_id}.close.json"),
        format!(".ai/evidence/{work_item_id}.verification.json"),
        format!(".ai/work-items/archive/{work_item_id}.archive.json"),
        format!(".ai/work-items/archive/{work_item_id}.contract.json"),
        format!(".ai/work-items/archive/{work_item_id}.summary.json"),
        format!(".ai/work-items/archive/{work_item_id}.outcome.json"),
    ]
    .iter()
    .all(|path| seen.contains(path.as_str()))
    {
        return false;
    }
    let archive_path = root.join(format!(
        ".ai/work-items/archive/{work_item_id}.archive.json"
    ));
    let Ok(manifest) = read_json(&archive_path) else {
        return false;
    };
    verify_archive_manifest(root, work_item_id, &manifest).is_ok()
}

fn historical_legacy_close_decision_is_valid(
    root: &Path,
    value: &serde_json::Value,
    work_item_id: &str,
    repository_id: &str,
) -> bool {
    let Some(structured) = value.get("structuredDecision") else {
        return false;
    };
    if structured.get("actor").and_then(serde_json::Value::as_str) != Some("legacy-cli")
        || structured
            .get("authoritySource")
            .and_then(serde_json::Value::as_str)
            != Some("explicit-cli")
    {
        return false;
    }
    let Some(final_report) = value.get("finalReport") else {
        return false;
    };
    if final_report
        .get("status")
        .and_then(serde_json::Value::as_str)
        != Some("verified")
        || final_report
            .get("workItemId")
            .and_then(serde_json::Value::as_str)
            != Some(work_item_id)
        || final_report
            .get("humanStatusColor")
            .and_then(serde_json::Value::as_str)
            != Some("green")
        || final_report
            .get("bindings")
            .and_then(|bindings| bindings.get("workItemId"))
            .and_then(serde_json::Value::as_str)
            != Some(work_item_id)
        || final_report
            .get("bindings")
            .and_then(|bindings| bindings.get("repositoryId"))
            .and_then(serde_json::Value::as_str)
            != Some(repository_id)
    {
        return false;
    }
    let Some(expected_digest) = value
        .get("finalReportDigest")
        .and_then(serde_json::Value::as_str)
    else {
        return false;
    };
    let Ok(actual_digest) = cockpit_protocol::digest_json(final_report) else {
        return false;
    };
    if expected_digest != actual_digest.to_string() {
        return false;
    }
    if (value.get("ordinaryCleanupBinding").is_some()
        || value.get("ordinaryCleanupBindingDigest").is_some())
        && ordinary_cleanup_binding_from_decision(root, work_item_id, repository_id, value).is_err()
    {
        return false;
    }
    value
        .get("timestamp")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|timestamp| DateTime::parse_from_rfc3339(timestamp).is_ok())
}

pub(crate) fn canonical_close_decisions() -> &'static [&'static str] {
    &[
        "approved",
        "confirmed",
        "rejected",
        "superseded",
        "superseded_failed_delivery",
    ]
}

pub(crate) fn is_canonical_close_decision(decision: &str) -> bool {
    canonical_close_decisions().contains(&decision.trim())
}

pub(crate) fn legacy_verification_evidence(root: &Path, work_item_id: &str) -> bool {
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return false;
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return false;
    }
    let Ok(value) = read_json(&path) else {
        return false;
    };
    let Some(object) = value.as_object() else {
        return false;
    };
    object.get("evidenceSchemaVersion").is_none()
}

pub(crate) fn infer_legacy_shared_worktree_retained(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    contract: &Contract,
) -> bool {
    if receipt.historical.is_some()
        || !matches!(
            receipt.result.disposition,
            ResourceFinalizationDisposition::Retained
        )
        || receipt.provider != "local"
        || !matches!(
            receipt.before.pull_request,
            cockpit_protocol::ResourceFinalizationPullRequestState::Merged
        )
        || !matches!(
            receipt.after.pull_request,
            cockpit_protocol::ResourceFinalizationPullRequestState::Merged
        )
        || receipt.before.branch != receipt.after.branch
        || receipt.before.worktree != receipt.after.worktree
        || !matches!(
            receipt.after.branch,
            cockpit_protocol::ResourceFinalizationBranchState::Present
        )
        || !matches!(
            receipt.after.worktree,
            cockpit_protocol::ResourceFinalizationWorktreeState::Clean
        )
        || receipt.branch.name != receipt.worktree.branch
    {
        return false;
    }
    let Some(context) = receipt.resource_context.as_ref() else {
        return false;
    };
    if context.provider != "local"
        || contract.resource_context.as_ref() != Some(context)
        || context.branch != receipt.branch.name
        || context.worktree != receipt.worktree.path
    {
        return false;
    }
    let Ok(root) = fs::canonicalize(root) else {
        return false;
    };
    let Ok(layout) = discover_worktree_layout(&root) else {
        return false;
    };
    if layout.primary != root {
        return false;
    }
    fs::canonicalize(&context.worktree).ok().as_ref() == Some(&root)
        && fs::canonicalize(&receipt.worktree.path).ok().as_ref() == Some(&root)
}

pub(crate) fn recovery_decision_candidate_paths(
    root: &Path,
    work_item_id: &str,
    archived: bool,
) -> Result<(Vec<PathBuf>, bool), super::ObserverError> {
    if archived {
        let archive_manifest_path = root
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json"));
        let manifest = read_json(&archive_manifest_path)?;
        if manifest["state"] == serde_json::json!("superseded") {
            let relative = manifest["supersessionDecisionPath"]
                .as_str()
                .ok_or_else(|| {
                    recovery_decision_error(
                        &archive_manifest_path,
                        "historical_binding_missing",
                        "superseded archive manifest has no recovery decision path",
                    )
                })?;
            let relative_path = Path::new(relative);
            let file_name = relative_path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            let canonical = format!("{work_item_id}.recovery.json");
            let versioned_prefix = format!("{work_item_id}.recovery.");
            if relative_path.parent() != Some(Path::new(".ai/decisions"))
                || (file_name != canonical
                    && !(file_name.starts_with(&versioned_prefix) && file_name.ends_with(".json")))
            {
                return Err(recovery_decision_error(
                    archive_manifest_path,
                    "historical_binding_mismatch",
                    "superseded archive references a foreign recovery decision path",
                ));
            }
            return Ok((vec![root.join(relative)], true));
        }
    }

    let decisions_dir = root.join(".ai/decisions");
    let entries = match super::legacy_closeout_source::read_query_directory(&decisions_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Vec::new(), !archived));
        }
        Err(source) => {
            return Err(super::ObserverError::Read {
                path: decisions_dir,
                source,
            });
        }
    };
    let canonical = format!("{work_item_id}.recovery.json");
    let versioned_prefix = format!("{work_item_id}.recovery.");
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| super::ObserverError::Read {
            path: decisions_dir.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == canonical || (name.starts_with(&versioned_prefix) && name.ends_with(".json")) {
            paths.push(entry.path());
        }
    }
    paths.sort();
    Ok((paths, !archived))
}

pub(crate) fn read_and_validate_recovery_decision(
    root: &Path,
    work_item_id: &str,
    path: &Path,
    current_runtime: Option<&RuntimeContext>,
    contract_path: &Path,
    summary_path: &Path,
) -> Result<RecoveryDecisionReceipt, super::ObserverError> {
    if !is_regular_non_symlink(path)? {
        return Err(recovery_decision_error(
            path,
            "candidate_not_regular",
            "recovery decision must be a regular non-symlink file",
        ));
    }
    let bytes =
        super::read_governance_bytes(path).map_err(|source| super::ObserverError::Read {
            path: path.into(),
            source,
        })?;
    if bytes.len() > MAX_EXTERNAL_EVIDENCE_BYTES {
        return Err(recovery_decision_error(
            path,
            "candidate_too_large",
            "recovery decision exceeds the bounded size limit",
        ));
    }
    reject_duplicate_json_keys(&bytes)
        .map_err(|detail| recovery_decision_error(path, "candidate_json_invalid", detail))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| recovery_decision_error(path, "candidate_json_invalid", error))?;
    let receipt: RecoveryDecisionReceipt = serde_json::from_value(value.clone())
        .map_err(|error| recovery_decision_error(path, "candidate_schema_invalid", error))?;

    let canonical = format!("{work_item_id}.recovery.json");
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name != canonical {
        let digest = cockpit_protocol::digest_json(&value)
            .map_err(|error| recovery_decision_error(path, "candidate_digest_invalid", error))?;
        let digest = digest.to_string();
        let expected = format!(
            "{work_item_id}.recovery.{}.json",
            digest.strip_prefix("sha256:").unwrap_or(&digest)
        );
        if name != expected {
            return Err(recovery_decision_error(
                path,
                "candidate_digest_mismatch",
                "versioned recovery decision filename does not match its content digest",
            ));
        }
    }

    validate_recovery_predecessor_bindings(
        root,
        work_item_id,
        &receipt,
        current_runtime,
        contract_path,
        summary_path,
        Some(path),
    )?;
    let _ = validate_recovery_successor_binding(root, work_item_id, &receipt)?;
    Ok(receipt)
}

pub(crate) fn is_stale_recovery_binding_error(error: &super::ObserverError) -> bool {
    [
        "predecessor_contract_mismatch",
        "predecessor_summary_mismatch",
        "predecessor_outcome_mismatch",
        "predecessor_outcome_presence_mismatch",
        "predecessor_events_mismatch",
        "runtime_mismatch",
    ]
    .iter()
    .any(|code| error.to_string().contains(code))
}

pub(crate) fn is_historical_successor_binding_error(error: &super::ObserverError) -> bool {
    let message = error.to_string();
    ["successor_binding_missing", "successor_binding_mismatch"]
        .iter()
        .any(|code| message.contains(code))
        || message.contains(
            "successor_binding_mode_invalid: legacy successorBindingMode cannot be used by a strictly bound successor",
        )
}

pub(crate) fn load_recovery_decision(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<Option<RecoveryDecisionReceipt>, super::ObserverError> {
    Ok(
        load_recovery_decision_with_path(root, work_item_id, current_runtime)?
            .map(|(_, receipt)| receipt),
    )
}

pub(crate) fn archive_has_only_retry_history(
    root: &Path,
    id: &str,
    repository_id: &str,
    paths: &[PathBuf],
) -> bool {
    !paths.is_empty()
        && paths
            .iter()
            .all(|path| is_repository_retry_record(root, id, repository_id, path))
        && load_recovery_decision_with_path(root, id, None)
            .is_ok_and(|selected| selected.is_none_or(|(_, receipt)| receipt.decision == "retry"))
}

pub(crate) fn is_repository_retry_record(
    root: &Path,
    id: &str,
    repository_id: &str,
    path: &Path,
) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
        && path
            .canonicalize()
            .is_ok_and(|observed| observed.starts_with(root))
        && read_json(path).is_ok_and(|receipt| {
            receipt["decision"] == "retry"
                && receipt["workItemId"] == id
                && receipt["predecessorWorkItemId"] == id
                && receipt["repositoryId"] == repository_id
        })
}

pub(crate) fn load_recovery_decision_with_path(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<Option<(PathBuf, RecoveryDecisionReceipt)>, super::ObserverError> {
    let contract_path = work_item_artifact_path(root, work_item_id, "contract.json")?;
    let summary_path = work_item_artifact_path(root, work_item_id, "summary.json")?;
    let archived = contract_path
        .parent()
        .is_some_and(|parent| parent.ends_with("archive"));
    let (paths, strict) = recovery_decision_candidate_paths(root, work_item_id, archived)?;
    let mut candidates = Vec::new();
    let mut stale_candidates = Vec::new();
    for path in paths {
        let receipt = match read_and_validate_recovery_decision(
            root,
            work_item_id,
            &path,
            if archived { None } else { current_runtime },
            &contract_path,
            &summary_path,
        ) {
            Ok(receipt) => receipt,
            Err(error) if !strict => {
                if archived {
                    if !is_stale_recovery_binding_error(&error)
                        && !is_historical_successor_binding_error(&error)
                    {
                        return Err(error);
                    }
                    let retry = read_json(&path).ok().and_then(|value| {
                        serde_json::from_value::<RecoveryDecisionReceipt>(value).ok()
                    });
                    let Some(retry) = retry.filter(|receipt| {
                        matches!(
                            receipt.decision.as_str(),
                            "retry" | "successor" | "supersede"
                        )
                    }) else {
                        return Err(error);
                    };
                    let decided_at = DateTime::parse_from_rfc3339(&retry.decided_at)
                        .expect("recovery validator accepted RFC3339")
                        .timestamp_millis();
                    stale_candidates.push((Some(decided_at), Some(retry.decision), error));
                    continue;
                }
                continue;
            }
            Err(error) => {
                if !is_stale_recovery_binding_error(&error) {
                    return Err(error);
                }
                let parsed = read_json(&path).ok().map(|value| {
                    let decision = value["decision"].as_str().map(str::to_owned);
                    let timestamp = value["decidedAt"]
                        .as_str()
                        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                        .map(|value| value.timestamp_millis());
                    (timestamp, decision)
                });
                let (timestamp, decision) = parsed.unwrap_or((None, None));
                stale_candidates.push((timestamp, decision, error));
                continue;
            }
        };
        let decided_at = DateTime::parse_from_rfc3339(&receipt.decided_at)
            .expect("recovery validator accepted RFC3339")
            .timestamp_millis();
        candidates.push((decided_at, path, receipt));
    }
    if let Some(latest_valid) = candidates.iter().map(|item| item.0).max() {
        let now = Utc::now().timestamp_millis();
        if let Some((_, _, error)) = stale_candidates.into_iter().find(|(timestamp, _, _)| {
            timestamp.is_none_or(|value| value >= latest_valid && value <= now)
        }) {
            return Err(error);
        }
    } else if stale_candidates
        .iter()
        .all(|(_, decision, _)| decision.as_deref() == Some("retry"))
    {
        let summary = read_json(&summary_path)?;
        if summary["recoveryRetryPending"] == serde_json::json!(true) {
            return Err(recovery_decision_error(
                summary_path,
                "retry_binding_missing",
                "pending retry marker has no valid current recovery receipt",
            ));
        }
        return Ok(None);
    } else if let Some((_, _, error)) = stale_candidates.into_iter().next() {
        return Err(error);
    }
    candidates.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    Ok(candidates.pop().map(|(_, path, receipt)| (path, receipt)))
}

#[cfg(test)]
mod tests {
    use super::{canonical_close_decisions, legacy_verification_evidence};
    use std::fs;

    #[test]
    fn canonical_close_vocabulary_remains_explicit_and_finite() {
        assert_eq!(
            canonical_close_decisions(),
            &[
                "approved",
                "confirmed",
                "rejected",
                "superseded",
                "superseded_failed_delivery",
            ]
        );
    }

    #[test]
    fn legacy_evidence_projection_rejects_current_schema_and_malformed_records() {
        let directory = tempfile::tempdir().expect("temporary repository");
        let evidence = directory
            .path()
            .join(".ai/evidence/WI-legacy.verification.json");
        fs::create_dir_all(evidence.parent().expect("evidence parent")).expect("evidence dir");

        fs::write(&evidence, br#"{"status":"verified"}"#).expect("legacy evidence");
        assert!(legacy_verification_evidence(directory.path(), "WI-legacy"));

        fs::write(
            &evidence,
            br#"{"evidenceSchemaVersion":2,"status":"verified"}"#,
        )
        .expect("current evidence");
        assert!(!legacy_verification_evidence(directory.path(), "WI-legacy"));

        fs::write(&evidence, b"not-json").expect("malformed evidence");
        assert!(!legacy_verification_evidence(directory.path(), "WI-legacy"));
    }
}

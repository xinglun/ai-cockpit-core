#[path = "supersede_recovery_binding_rule.rs"]
mod supersede_recovery_binding_rule;

use supersede_recovery_binding_rule::{StrictSuccessorBinding, strict_successor_binding};

use super::*;

pub(crate) const RECOVERY_DECISION_INVALID: &str = "recovery_decision_invalid";

pub(crate) fn recovery_decision_error(
    path: impl Into<PathBuf>,
    code: &str,
    detail: impl std::fmt::Display,
) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: format!("{RECOVERY_DECISION_INVALID}:{code}: {detail}"),
    }
}

pub(crate) fn validate_archived_revalidation_evidence(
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
    let bytes =
        super::super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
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

pub(crate) fn supersede_contract_matches(
    receipt: &RecoveryDecisionReceipt,
    current: &Digest,
    summary: &serde_json::Value,
) -> bool {
    supersede_recovery_binding_rule::supersede_contract_binding!(
        receipt
            .current_contract_digest
            .as_ref()
            .unwrap_or(&receipt.predecessor_contract_digest)
            == current,
        receipt.current_contract_digest.is_some(),
        summary["checkpointContractDigest"].as_str()
            == Some(receipt.predecessor_contract_digest.to_string().as_str()),
        summary["verificationInvalidatedByContractAmendment"]["contractHash"].as_str()
            == Some(current.to_string().as_str())
    )
}

pub(crate) fn validate_recovery_predecessor_bindings(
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

pub(super) enum RecoveryPredecessor<'a> {
    Current {
        path: &'a Path,
        candidate_path: Option<&'a Path>,
    },
    Admitted {
        path: &'a Path,
        summary: serde_json::Value,
    },
}

pub(super) fn validate_recovery_bindings(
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
    let bound = if receipt.decision == "supersede" {
        supersede_contract_matches(receipt, &expected_contract_digest, &summary)
    } else {
        contract_binding == &expected_contract_digest
    };
    if !bound && !retry_binding {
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
            let actual = Digest::sha256_bytes(&super::super::read_governance_bytes(path).map_err(
                |source| ObserverError::Read {
                    path: path.clone(),
                    source,
                },
            )?);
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
    let outcome_digest =
        Digest::sha256_bytes(&super::super::read_governance_bytes(outcome_path).map_err(
            |source| ObserverError::Read {
                path: outcome_path.into(),
                source,
            },
        )?);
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
        || summary["state"].as_str() != Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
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
            || !matches!(consumed["schemaVersion"].as_u64(), Some(1 | 2))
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
        let exact_consumption = consumed["verificationEvidenceDigest"]
            == serde_json::json!(evidence_digest.to_string())
            && consumed["contractDigest"] == serde_json::json!(current_contract_digest.to_string())
            && consumed["repositorySnapshotDigest"] == evidence["repositorySnapshotDigest"]
            && consumed["runtimeVersion"] == evidence["runtimeVersion"]
            && consumed["runtimeDigest"] == evidence["runtimeDigest"]
            && evidence["workItemId"] == serde_json::json!(work_item_id)
            && evidence["repositoryId"] == serde_json::json!(repository_id(root).to_string())
            && evidence["contractDigest"] == serde_json::json!(current_contract_digest.to_string())
            && evidence["passed"] == serde_json::json!(true);
        if !super::finish::verification_retry_consumption_matches!(
            consumed["schemaVersion"] == serde_json::json!(1),
            summary["verificationRecoveryReconciled"]
                == serde_json::json!(evidence_digest.to_string()),
            exact_consumption
        ) {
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
        && super::super::contract_amendment::resource_transition_pending_retry_transition_matches(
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

pub(crate) fn validate_recovery_successor_binding(
    root: &Path,
    work_item_id: &str,
    receipt: &RecoveryDecisionReceipt,
) -> Result<bool, ObserverError> {
    if receipt.decision == "retry" {
        return Ok(false);
    }
    let _query_visit =
        super::super::legacy_closeout_source::enter_recovery_query(root, work_item_id)?;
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
        let bytes = super::super::legacy_closeout_source::optional_read(root, &relative)
            .map_err(|error| recovery_decision_error(&path, "successor_binding_invalid", error))?;
        if let Some(bytes) = bytes {
            if bound_contract.is_some() {
                return Err(recovery_decision_error(
                    &path,
                    "successor_binding_mismatch",
                    "successor Contract must have one repository location",
                ));
            }
            let contract = super::super::parse_contract_document(&bytes, &path)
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
        super::super::legacy_closeout_source::optional_read(root, &summary_relative)
            .ok()
            .flatten()
            .and_then(|bytes| {
                super::super::parse_governance_json(&root.join(&summary_relative), &bytes).ok()
            })
            .is_some_and(|summary| {
                summary["predecessorWorkItemId"].as_str() == Some(work_item_id)
                    && summary["predecessorContractDigest"].as_str()
                        == Some(expected_predecessor_contract_digest.to_string().as_str())
                    && summary["recoveryDecisionPath"].as_str()
                        == successor_contract.recovery_decision_path.as_deref()
            });
    let contract_binding_valid = successor_contract.predecessor_work_item_id.as_deref()
        == Some(work_item_id)
        && successor_contract.predecessor_contract_digest.as_ref()
            == Some(expected_predecessor_contract_digest)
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
    let strict_mode_allowed = receipt.successor_binding_mode.is_none()
        || matches!(
            receipt.successor_binding_mode.as_deref(),
            Some("contract_amendment_revalidation" | "existing_active_successor")
        );
    match strict_successor_binding!(
        contract_binding_valid,
        successor_summary_binds,
        strict_mode_allowed
    ) {
        StrictSuccessorBinding::Accepted => return Ok(false),
        StrictSuccessorBinding::SummaryMismatch => {
            return Err(recovery_decision_error(
                root.join(&summary_relative),
                "successor_binding_mismatch",
                "recovery decision requires reciprocal successor Contract and summary binding",
            ));
        }
        StrictSuccessorBinding::IncompatibleMode => {
            return Err(recovery_decision_error(
                successor_contract_path,
                "successor_binding_mode_invalid",
                "legacy successorBindingMode cannot be used by a strictly bound successor",
            ));
        }
        StrictSuccessorBinding::NotStrict => {}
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
        let bytes =
            super::super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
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

pub(super) fn recovery_path_successor_receipt(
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
    let Ok(bytes) = super::super::read_governance_bytes(&full_path) else {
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

pub(super) struct ExistingActiveSuccessorBinding {
    pub(super) contract_path: PathBuf,
    pub(super) contract: serde_json::Value,
    pub(super) summary_path: PathBuf,
    pub(super) summary: serde_json::Value,
}

pub(super) fn existing_active_successor_binding(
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
    if !matches!(
        ActiveWorkItemSummaryState::from_wire(state),
        Some(
            ActiveWorkItemSummaryState::ImplementationActive
                | ActiveWorkItemSummaryState::Checkpointed
        )
    ) {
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

pub(super) struct LegacyTerminalArchiveCapture {
    pub(super) contract: Contract,
    pub(super) contract_digest: Digest,
    pub(super) summary: serde_json::Value,
    pub(super) outcome: serde_json::Value,
}

pub(super) fn reject_current_task_outcome_markers_in_legacy_archive(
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
                    super::super::read_governance_bytes(&events_path).map_err(|source| {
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

use super::*;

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
    revalidate_archived_work_item_with_caller(root, work_item_id, request, runtime, None)
}

pub fn revalidate_archived_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    request: &ArchivedContractRevalidationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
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
    let manifest_bytes = super::super::read_governance_bytes(&manifest_path).map_err(|source| {
        ObserverError::Read {
            path: manifest_path.clone(),
            source,
        }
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
    let evidence_bytes = super::super::read_governance_bytes(&evidence_path).map_err(|source| {
        ObserverError::Read {
            path: evidence_path.clone(),
            source,
        }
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
    let verified_archive =
        super::super::verify_archive_manifest_for_contract_amendment_revalidation(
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
        let existing = serde_json::to_value(existing).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
        let mut result =
            record_recovery_decision_with_caller(&root, work_item_id, &existing, runtime, caller)?;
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
    let recorded =
        record_recovery_decision_with_caller(&root, work_item_id, &receipt, runtime, caller)?;
    let mut result = recorded;
    result["state"] = serde_json::json!("recorded");
    result["successorWorkItemId"] = serde_json::json!(request.successor_work_item_id);
    result["successorBindingMode"] = serde_json::json!("contract_amendment_revalidation");
    Ok(result)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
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
pub(super) struct ArchivedVerificationRecoveryContext {
    pub(super) archive_manifest_digest: Digest,
    pub(super) contract_digest: Digest,
    pub(super) summary_digest: Digest,
    pub(super) outcome_digest: Digest,
    pub(super) verification_evidence_digest: Digest,
    pub(super) evidence_classes_digest: Digest,
    pub(super) affected_evidence: Vec<ArchivedVerificationRecoveryEvidence>,
}

pub(super) fn archived_verification_recovery_error(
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
    let entries = match super::super::legacy_closeout_source::read_query_directory(&decisions) {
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
    let required = super::super::custom_required_evidence_classes(contract);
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
            let current_digest = Digest::sha256_bytes(
                &super::super::read_governance_bytes(&evidence_path).map_err(|source| {
                    ObserverError::Read {
                        path: evidence_path.clone(),
                        source,
                    }
                })?,
            );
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

pub(super) fn load_archived_verification_recovery_context(
    root: &Path,
    contract: &cockpit_protocol::Contract,
    summary: &serde_json::Value,
) -> Result<ArchivedVerificationRecoveryContext, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{}.archive.json", contract.work_item_id));
    let manifest_bytes = super::super::read_governance_bytes(&manifest_path).map_err(|source| {
        ObserverError::Read {
            path: manifest_path.clone(),
            source,
        }
    })?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).map_err(|error| {
        archived_verification_recovery_error(
            manifest_path.clone(),
            format!("invalid archive manifest: {error}"),
        )
    })?;
    super::super::verify_archive_manifest(root, &contract.work_item_id, &manifest)?;
    let summary_path = archive.join(format!("{}.summary.json", contract.work_item_id));
    let outcome_path = archive.join(format!("{}.outcome.json", contract.work_item_id));
    let summary_bytes = super::super::read_governance_bytes(&summary_path).map_err(|source| {
        ObserverError::Read {
            path: summary_path.clone(),
            source,
        }
    })?;
    let outcome_bytes = super::super::read_governance_bytes(&outcome_path).map_err(|source| {
        ObserverError::Read {
            path: outcome_path.clone(),
            source,
        }
    })?;
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{}.verification.json", contract.work_item_id));
    let evidence_bytes = super::super::read_governance_bytes(&evidence_path).map_err(|source| {
        ObserverError::Read {
            path: evidence_path.clone(),
            source,
        }
    })?;
    super::super::reject_duplicate_json_keys(&evidence_bytes)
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
    super::super::validate_archived_revalidation_evidence(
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
    let projection_state =
        super::super::evidence_class_projection_state(root, contract, summary, true)?;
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

pub(super) fn validate_archived_verification_recovery_candidate(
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
        || !super::super::validate_execution_boundary_receipt(&typed)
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
        let bytes =
            super::super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
        if super::super::reject_duplicate_json_keys(&bytes).is_err() {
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
    record_archived_verification_recovery_with_caller(
        root,
        work_item_id,
        request,
        runtime,
        snapshot,
        None,
    )
}

pub(crate) fn archived_verification_recovery_authorization_request()
-> cockpit_protocol::ArchivedRecoveryRequest {
    cockpit_protocol::ArchivedRecoveryRequest {
        operation: cockpit_protocol::ArchivedRecoveryOperation::RecoverVerification,
        input: serde_json::json!({"mode":"declared","stage":"task"}),
    }
}

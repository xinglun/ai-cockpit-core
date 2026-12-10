#[path = "cross_checkout_source_binding_rule.rs"]
mod source_binding_rule;

use source_binding_rule::{current_closeout_source_binding, historical_diagnostic_is_compared};

use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CloseoutRecoveryFile {
    pub(super) path: String,
    pub(super) bytes: Vec<u8>,
}

pub(super) struct CloseoutRecoveryPlanFacts {
    work_item_id: String,
    source_repository_id: String,
    destination_repository_id: String,
    source_status: WorkItemStatusSnapshot,
    source_snapshot_digest: Digest,
    destination_snapshot_digest: Digest,
    contract_digest: Digest,
    pub(super) files: Vec<CloseoutRecoveryFile>,
    existing_files: BTreeSet<String>,
    provider_facts: serde_json::Value,
}

fn closeout_status_facts(status: &WorkItemStatusSnapshot) -> serde_json::Value {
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
    })
}

fn closeout_status_projection(status: &WorkItemStatusSnapshot) -> serde_json::Value {
    let mut facts = closeout_status_facts(status);
    facts["diagnostics"] = serde_json::json!(status.diagnostics);
    facts
}

fn portable_closeout_diagnostics(diagnostics: &[String]) -> impl Iterator<Item = &str> {
    diagnostics.iter().map(String::as_str).filter(|diagnostic| {
        historical_diagnostic_is_compared!(
            *diagnostic == crate::status_projection::TERMINAL_ARCHIVE_RESULT_VERIFIED
        )
    })
}

pub(super) fn historical_closeout_projection(status: &WorkItemStatusSnapshot) -> serde_json::Value {
    let mut facts = closeout_status_facts(status);
    facts["diagnostics"] = serde_json::Value::Array(
        portable_closeout_diagnostics(&status.diagnostics)
            .map(|diagnostic| serde_json::Value::String(diagnostic.into()))
            .collect(),
    );
    facts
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
        super::super::historical_compatibility::close_decision_is_valid_without_source_registration(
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
    let evidence_bytes = super::super::read_governance_bytes(&evidence_path).map_err(|source| {
        ObserverError::Read {
            path: evidence_path.clone(),
            source,
        }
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
        let transition =
            super::super::resource_lifecycle::read_resource_finalization_transition(&path)?;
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
                super::super::resource_lifecycle::read_resource_finalization_transition(
                    &head_path,
                )?;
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
            super::super::resource_lifecycle::verify_resource_finalization_internal(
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

pub(crate) fn closeout_recovery_payload_matches(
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

pub(super) fn closeout_recovery_error(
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
    let bytes =
        super::super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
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
    let entries = super::super::legacy_closeout_source::read_query_directory(&decisions).map_err(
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

pub(crate) fn legacy_source_history_inventory(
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
            && super::super::legacy_closeout_source::integrity_problem(
                root,
                selected,
                repository_id,
            )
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
            if let Some(bytes) = super::super::legacy_closeout_source::optional_read(root, &path)? {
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

pub(super) fn build_closeout_recovery_plan(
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
                let existing =
                    super::super::read_governance_bytes(&path).map_err(|source_error| {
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
pub(super) struct CloseoutRecoveryInstalledFile {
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
            let existing = super::super::read_governance_bytes(&destination).map_err(|source| {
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
            } else if super::super::read_governance_bytes(&destination).map_err(|source| {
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

pub(super) struct CloseoutRecoveryOrigin {
    pub(super) path: String,
    pub(super) bytes: Vec<u8>,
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

pub(super) fn closeout_recovery_origin(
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
                let bytes = super::super::read_governance_bytes(&path)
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

pub(super) fn closeout_recovery_receipt(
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
    current_closeout_source_binding!(
        original.work_item_id == refreshed.work_item_id,
        original.source_repository_id == refreshed.source_repository_id,
        original.destination_repository_id == refreshed.destination_repository_id,
        original.source_snapshot_digest == refreshed.source_snapshot_digest,
        original.contract_digest == refreshed.contract_digest,
        original.files == refreshed.files,
        original.provider_facts == refreshed.provider_facts
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CloseoutRecoveryStep {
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

pub(super) fn recover_cross_checkout_closeout_with_hook<F>(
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
        let recovery_receipt_bytes = super::super::read_governance_bytes(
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
                || super::super::read_governance_bytes(&path).map_err(|source| {
                    ObserverError::Read {
                        path: path.clone(),
                        source,
                    }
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
        let source_projection = historical_closeout_projection(&plan.source_status);
        let destination_projection = historical_closeout_projection(&status);
        if source_projection != destination_projection {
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
                        match super::super::read_governance_bytes(&marker_path) {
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

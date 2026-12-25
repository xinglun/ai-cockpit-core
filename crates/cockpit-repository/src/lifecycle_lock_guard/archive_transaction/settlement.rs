use super::*;

#[path = "settlement_rule.rs"]
mod settlement_rule;

pub fn settle_protected_archive_journal(
    root: &Path,
    wi: &str,
    expected_settlement: Option<&Digest>,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(wi)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let unavailable = || {
        fault(
            &root.join(".ai/locks").join(PRIVATE_RECORDS),
            "archive_settlement_pending_journal_unavailable: no exact retained protected archive journal; use work-item status to inspect any verified terminal result",
        )
    };
    let guard = acquire_existing_nonrepairing_writer(&root, wi, unavailable)?;
    let subject = &guard.0;
    subject.verification.require_committed()?;
    let (plan_name, manifest_name, receipt_name) = names(subject);
    let records = records(subject, false)?.ok_or_else(unavailable)?;
    let plan_path = records.path.join(&plan_name);
    let fail = |message| fault(&plan_path, message);
    let plan_bytes = records.read(&plan_name)?.ok_or_else(unavailable)?;
    let plan: Plan = serde_json::from_value(parse_governance_json(&plan_path, &plan_bytes)?)
        .map_err(|error| fault(&plan_path, &error.to_string()))?;
    let areas = Areas::open(subject)?;
    validate_plan_inventory(subject, &areas, &plan_path, &plan, false)?;
    let manifest_path = areas.archive.path.join(&manifest_name);
    let manifest_bytes = areas.archive.read(&manifest_name)?.ok_or_else(|| {
        fail("archive_settlement_commit_unavailable: no exact committed archive manifest")
    })?;
    let manifest_identity = Digest::sha256_bytes(&manifest_bytes);
    if manifest_identity != plan.manifest || areas.decisions.read(&receipt_name)?.is_some() {
        return Err(fail("archive_settlement_terminal_binding_mismatch"));
    }
    let manifest = validate_manifest_binding(subject, &manifest_path, &manifest_bytes, &plan)?;
    if manifest["state"] != "archived"
        || !manifest["historicalEvidence"].is_null()
        || manifest["repositoryId"] != subject.repository_id
    {
        return Err(fail(
            "archive_settlement_original_runtime_or_publication_mismatch",
        ));
    }
    let original_authority: crate::task_authorization::ArchivePublicationAuthority = serde_json::from_value(
        manifest.get(ARCHIVE_PUBLICATION_AUTHORITY_FIELD).cloned().ok_or_else(|| fail(
            "archive_settlement_original_authority_unavailable: older journal lacks recorded original archive authority; preserve it without inferring permission",
        ))?,
    )
    .map_err(|_| fail("archive_settlement_original_authority_invalid"))?;

    if manifest["runtimeVersion"] != runtime.runtime_version
        || manifest["runtimeDigest"] != runtime.runtime_digest.to_string()
    {
        return Err(fail("archive_settlement_original_runtime_mismatch"));
    }
    let binding = cockpit_protocol::digest_json(&serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": subject.repository_id,
        "workItemId": wi,
        "archiveManifestDigest": manifest_identity,
        "archiveJournalDigest": Digest::sha256_bytes(&plan_bytes),
        "originalAuthority": original_authority,
    }))
    .map_err(|error| fault(&plan_path, &error.to_string()))?;
    if expected_settlement.is_some_and(|expected| expected != &binding) {
        return Err(fail("archive_settlement_plan_binding_mismatch"));
    }

    for item in &plan.inventory {
        if areas.archive.present(&item.name, Some(&item.archived))? != Presence::Exact {
            return Err(fail("archive_settlement_committed_artifact_mismatch"));
        }
    }
    if !active_archive_artifacts_absent(&areas, &plan, wi)? {
        return Err(fail("archive_settlement_active_originals_remain"));
    }
    let verified = crate::verify_archive_manifest_with_report_options(&root, wi, &manifest, None)?;
    if verified.archive_manifest_digest != manifest_identity
        || verified.markdown_digest_mismatch.is_some()
    {
        return Err(fail("archive_settlement_committed_archive_unconfirmed"));
    }
    let contract_name = format!("{wi}.contract.json");
    let contract_bytes = areas
        .archive
        .read(&contract_name)?
        .ok_or_else(|| fail("archive_settlement_contract_missing"))?;
    let contract_path = areas.archive.path.join(&contract_name);
    let contract = serde_json::from_value(parse_governance_json(&contract_path, &contract_bytes)?)
        .map_err(|error| fault(&contract_path, &error.to_string()))?;

    subject.require_subject(&root, wi)?;
    let current_authority = crate::task_authorization::archive_publication_authority(
        &root,
        wi,
        &contract,
        runtime,
        caller,
        crate::task_authorization::ArchiveAuthorityBoundary::CommittedJournalSettlement,
    )?;
    let exact_custody = records.read(&plan_name)?.as_deref() == Some(plan_bytes.as_slice())
        && areas.archive.read(&manifest_name)?.as_deref() == Some(manifest_bytes.as_slice())
        && active_archive_artifacts_absent(&areas, &plan, wi)?;
    let bound = settlement_rule::settlement_binding!(
        current_authority.as_ref() == Some(&original_authority),
        exact_custody
    );
    if !bound {
        return Err(fail(
            "archive_settlement_current_authority_or_custody_mismatch",
        ));
    }
    let state =
        if settlement_rule::apply_confirmed_settlement!(bound, expected_settlement.is_some()) {
            records.remove(&plan_name)?;
            "settled"
        } else {
            "pending_settlement"
        };
    Ok(serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": subject.repository_id,
        "workItemId": wi,
        "archiveManifestDigest": manifest_identity,
        "settlementBindingDigest": binding,
        "state": state,
        "archiveRepublished": false,
        "outcomeDeliveryAttempted": false
    }))
}

fn active_archive_artifacts_absent(
    areas: &Areas,
    plan: &Plan,
    wi: &str,
) -> Result<bool, ObserverError> {
    for item in &plan.inventory {
        if areas.active.present(&item.name, item.active.as_ref())? != Presence::Missing {
            return Ok(false);
        }
    }
    let entries = areas
        .active
        .directory
        .entries()
        .map_err(|source| ObserverError::Read {
            path: areas.active.path.clone(),
            source,
        })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: areas.active.path.clone(),
            source,
        })?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| artifact_name(name, wi))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

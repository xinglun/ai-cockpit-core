use super::*;

#[path = "terminal_observation_rule.rs"]
mod terminal_observation_rule;

pub(crate) struct TerminalArchiveObservation {
    pub(crate) phase: String,
    pub(crate) manifest_digest: Digest,
    pub(crate) retirement_receipt_digest: Option<Digest>,
}

const ACTIVE_SUFFIXES: [&str; 8] = [
    "contract.json",
    "summary.json",
    "outcome.json",
    "approach.json",
    "intelligence.json",
    "events.jsonl",
    "task-report.json",
    "task-report.md",
];

pub(crate) fn observe_terminal_archive(
    root: &Path,
    wi: &str,
) -> Result<Option<TerminalArchiveObservation>, ObserverError> {
    let (Some(subject), _) = inherited_subject(root, wi) else {
        return Ok(None);
    };
    subject.require_subject(root, wi)?;
    let (plan_name, manifest_name, receipt_name) = names(&subject);
    let Some(archive_records) = records(&subject, false)? else {
        return Ok(None);
    };
    if archive_records.read(&plan_name)?.is_some() {
        return Ok(None);
    }
    let areas = Areas::open(&subject)?;
    let Some(manifest_bytes) = areas.archive.read(&manifest_name)? else {
        return Ok(None);
    };
    let manifest_path = areas.archive.path.join(&manifest_name);
    let uncertain = || {
        fault(
            &manifest_path,
            "terminal_archive_result_unconfirmed: the saved archive, retirement receipt or listed originals did not match; do not resend the operation",
        )
    };
    let manifest =
        parse_governance_json(&manifest_path, &manifest_bytes).map_err(|_| uncertain())?;
    if manifest["state"] == "superseded"
        || manifest["archiveRoute"] == "historical_evidence_compatibility"
    {
        return Ok(None);
    }
    if manifest["protocolVersion"] != 1 || manifest["workItemId"] != wi {
        return Err(uncertain());
    }
    let phase = manifest["state"]
        .as_str()
        .filter(|state| matches!(*state, "archived" | "retired" | "replaced"))
        .ok_or_else(uncertain)?;
    let files = manifest["files"]
        .as_object()
        .filter(|files| files.len() <= 512)
        .ok_or_else(uncertain)?;
    let mut original_names: BTreeSet<_> = ACTIVE_SUFFIXES
        .iter()
        .map(|suffix| format!("{wi}.{suffix}"))
        .collect();
    for (key, value) in files {
        if !key.ends_with("Path") {
            continue;
        }
        let name = value
            .as_str()
            .and_then(|value| value.strip_prefix(".ai/work-items/archive/"))
            .filter(|name| artifact_name(name, wi))
            .ok_or_else(uncertain)?;
        original_names.insert(name.to_owned());
    }
    for name in original_names {
        match areas.active.directory.symlink_metadata(&name) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err(uncertain()),
        }
    }

    let manifest_digest = Digest::sha256_bytes(&manifest_bytes);
    let expected_retirement = matches!(phase, "retired" | "replaced");
    let retirement_receipt = areas.decisions.read(&receipt_name)?;
    let retirement_receipt_digest = if expected_retirement {
        let receipt_bytes = retirement_receipt.as_deref().ok_or_else(uncertain)?;
        let receipt_path = areas.decisions.path.join(&receipt_name);
        let receipt =
            parse_governance_json(&receipt_path, receipt_bytes).map_err(|_| uncertain())?;
        let candidate: cockpit_protocol::ActiveWorkItemRetirementReceipt =
            serde_json::from_value(receipt.clone()).map_err(|_| uncertain())?;
        let disposition = match phase {
            "retired" => crate::retirement_archive::RetirementDisposition::Integrated,
            "replaced" => crate::retirement_archive::RetirementDisposition::Replaced(
                manifest["successorWorkItemId"]
                    .as_str()
                    .ok_or_else(uncertain)?,
            ),
            _ => unreachable!(),
        };
        if !matches!(
            areas.decisions.directory.symlink_metadata(format!("{wi}.close.json")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        ) || crate::retirement_archive::validated_retirement_manifest_digest_in(
            root,
            wi,
            disposition,
            &candidate.contract_digest,
            &manifest,
            &areas.archive.directory,
            &areas.decisions.directory,
        )
        .as_ref()
            != Some(&manifest_digest)
            || areas.decisions.read(&receipt_name)?.as_deref() != Some(receipt_bytes)
        {
            return Err(uncertain());
        }
        Some(cockpit_protocol::digest_json(&receipt).map_err(|_| uncertain())?)
    } else {
        if retirement_receipt.is_some() || manifest["repositoryId"] != subject.repository_id {
            return Err(uncertain());
        }
        let verified =
            crate::verify_archive_manifest_with_report_options(root, wi, &manifest, None)
                .map_err(|_| uncertain())?;
        if verified.archive_manifest_digest != manifest_digest
            || verified.markdown_digest_mismatch.is_some()
        {
            return Err(uncertain());
        }
        None
    };
    subject.require_subject(root, wi)?;
    use terminal_observation_rule::may_observe_terminal_archive;
    if !may_observe_terminal_archive!(
        archive_records.read(&plan_name)?.is_none(),
        areas.archive.read(&manifest_name)?.as_deref() == Some(manifest_bytes.as_slice()),
        expected_retirement => retirement_receipt_digest
    ) {
        return Err(uncertain());
    }
    Ok(Some(TerminalArchiveObservation {
        phase: phase.into(),
        manifest_digest,
        retirement_receipt_digest,
    }))
}

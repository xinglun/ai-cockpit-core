use super::*;

pub(crate) fn validated_delegated_audit_source(
    root: &Path,
    receipt_ref: &str,
) -> Result<(DelegatedEvidenceReceipt, Digest), ObserverError> {
    let safe_external_ref = |reference: &str| {
        reference
            .strip_prefix(".ai/evidence/external/")
            .is_some_and(|name| {
                !name.is_empty()
                    && name != "."
                    && name != ".."
                    && !name.contains('/')
                    && !name.contains('\\')
            })
    };
    if !safe_external_ref(receipt_ref) {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "delegated audit receipt ref is unsafe".into(),
        });
    }
    let receipt_bytes = registered_worktree_evidence::read_registered_worktree_file_bounded(
        root,
        receipt_ref,
        MAX_REUSABLE_RECEIPT_BYTES as usize,
    )
    .map_err(|message| ObserverError::State {
        path: root.join(receipt_ref),
        message: format!("delegated audit receipt unreadable: {message}"),
    })?;
    let receipt: DelegatedEvidenceReceipt =
        serde_json::from_slice(&receipt_bytes).map_err(|source| ObserverError::State {
            path: root.join(receipt_ref),
            message: format!("delegated audit receipt invalid: {source}"),
        })?;
    if !safe_external_ref(&receipt.evidence.raw_evidence_ref) {
        return Err(ObserverError::State {
            path: root.join(receipt_ref),
            message: "delegated audit raw ref is unsafe".into(),
        });
    }
    let raw = registered_worktree_evidence::read_registered_worktree_file_bounded(
        root,
        &receipt.evidence.raw_evidence_ref,
        MAX_EXTERNAL_EVIDENCE_BYTES,
    )
    .map_err(|message| ObserverError::State {
        path: root.join(&receipt.evidence.raw_evidence_ref),
        message: format!("delegated audit raw source unreadable: {message}"),
    })?;
    if Digest::sha256_bytes(&raw) != receipt.evidence.digest {
        return Err(ObserverError::State {
            path: root.join(&receipt.evidence.raw_evidence_ref),
            message: "delegated audit raw source digest differs".into(),
        });
    }
    Ok((receipt, Digest::sha256_bytes(&receipt_bytes)))
}

pub fn export_audit_events(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<AuditExportManifest, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let repository_id = repository_id(&root).to_string();
    let mut events = Vec::new();
    let evidence_dir = root.join(".ai/evidence");
    if let Some(entries) =
        fs::read_dir(&evidence_dir)
            .map(Some)
            .or_else(|source| match source.kind() {
                std::io::ErrorKind::NotFound => Ok(None),
                _ => Err(ObserverError::Read {
                    path: evidence_dir.clone(),
                    source,
                }),
            })?
    {
        for entry in entries {
            let entry = entry.map_err(|source| ObserverError::Read {
                path: evidence_dir.clone(),
                source,
            })?;
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            if let Some(work_item_id) = name.strip_suffix(".verification.json") {
                let value: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                        path: path.clone(),
                        message: error.to_string(),
                    })?;
                let timestamp = value["createdAt"].as_str().unwrap_or("unknown");
                events.push(stable_audit_event(
                    &repository_id,
                    runtime,
                    Some(work_item_id),
                    "verification_recorded",
                    timestamp,
                    Digest::sha256_bytes(&bytes),
                    vec![format!(".ai/evidence/{name}")],
                )?);
            }
        }
    }
    let external_dir = evidence_dir.join("external");
    if let Ok(metadata) = fs::symlink_metadata(&external_dir)
        && (!metadata.is_dir() || metadata.file_type().is_symlink())
    {
        return Err(ObserverError::State {
            path: external_dir,
            message: "audit external evidence source is not a regular directory".into(),
        });
    }
    if let Some(entries) =
        fs::read_dir(&external_dir)
            .map(Some)
            .or_else(|source| match source.kind() {
                std::io::ErrorKind::NotFound => Ok(None),
                _ => Err(ObserverError::Read {
                    path: external_dir.clone(),
                    source,
                }),
            })?
    {
        for entry in entries {
            let entry = entry.map_err(|source| ObserverError::Read {
                path: external_dir.clone(),
                source,
            })?;
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".delegated.json") else {
                continue;
            };
            let Some((work_item_id, digest_hex)) = stem.rsplit_once('.') else {
                return Err(ObserverError::State {
                    path: external_dir.join(&name),
                    message: "audit export found an invalid delegated receipt filename".into(),
                });
            };
            let receipt_ref = format!(".ai/evidence/external/{name}");
            let (receipt, _) = validated_delegated_audit_source(&root, &receipt_ref)?;
            if validate_work_item_id(work_item_id).is_err()
                || receipt.repository_id != repository_id
                || receipt.work_item_id != work_item_id
                || receipt.evidence.digest.as_str().strip_prefix("sha256:") != Some(digest_hex)
            {
                return Err(ObserverError::State {
                    path: external_dir.join(&name),
                    message: "audit export found a delegated receipt identity or digest mismatch"
                        .into(),
                });
            }
            events.push(stable_audit_event(
                &repository_id,
                runtime,
                Some(work_item_id),
                "external_evidence_bound",
                &receipt.bound_at,
                receipt.evidence.digest.clone(),
                vec![
                    format!(".ai/evidence/external/{name}"),
                    receipt.evidence.raw_evidence_ref,
                ],
            )?);
        }
    }
    let decisions_dir = root.join(".ai/decisions");
    if let Some(entries) = fs::read_dir(&decisions_dir)
        .map(Some)
        .or_else(|source| match source.kind() {
            std::io::ErrorKind::NotFound => Ok(None),
            _ => Err(ObserverError::Read {
                path: decisions_dir.clone(),
                source,
            }),
        })?
    {
        for entry in entries {
            let entry = entry.map_err(|source| ObserverError::Read {
                path: decisions_dir.clone(),
                source,
            })?;
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(work_item_id) = [
                ".close.json",
                ".branch-publication.json",
                ".rule-change.json",
            ]
            .iter()
            .find_map(|suffix| name.strip_suffix(suffix)) else {
                continue;
            };
            let path = entry.path();
            let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            // A request nobody has decided yet is not a decision.
            if !name.ends_with(".close.json") && value["structuredDecision"].is_null() {
                continue;
            }
            let timestamp = value["structuredDecision"]["decidedAt"]
                .as_str()
                .unwrap_or("unknown");
            let refs = value["structuredDecision"]["evidenceRefs"]
                .as_array()
                .map(|refs| {
                    refs.iter()
                        .filter_map(|reference| reference.as_str().map(str::to_owned))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            events.push(stable_audit_event(
                &repository_id,
                runtime,
                Some(work_item_id),
                "human_decision_recorded",
                timestamp,
                Digest::sha256_bytes(&bytes),
                refs,
            )?);
        }
    }
    append_publication_events(&root, &repository_id, runtime, &mut events)?;
    events.sort_by(|left, right| left.event_id.cmp(&right.event_id));
    let export_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "repositoryId": repository_id,
        "runtimeVersion": &runtime.runtime_version,
        "runtimeDigest": &runtime.runtime_digest,
        "events": events,
    }))
    .map_err(|error| ObserverError::State {
        path: root.join(".ai"),
        message: error.to_string(),
    })?;
    Ok(AuditExportManifest {
        schema_version: 1,
        repository_id,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        export_digest,
        external_retention_required: true,
        events,
    })
}

fn append_publication_events(
    root: &Path,
    repository_id: &str,
    runtime: &RuntimeContext,
    events: &mut Vec<AuditEvent>,
) -> Result<(), ObserverError> {
    use crate::governance::branch_publication::{PUBLICATION_RECEIPTS, PublicationReceipt};
    let directory = root.join(PUBLICATION_RECEIPTS);
    let read_error = |source| ObserverError::Read {
        path: directory.clone(),
        source,
    };
    let entries = match fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => return Err(read_error(source)),
    };
    for entry in entries {
        let entry = entry.map_err(read_error)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".json") || !entry.file_type().map_err(read_error)?.is_file() {
            continue;
        }
        let path = entry.path();
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let receipt: PublicationReceipt =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
        for attempt in &receipt.attempts {
            events.push(stable_audit_event(
                repository_id,
                runtime,
                Some(&receipt.work_item_id),
                &format!(
                    "branch_publication_{}",
                    attempt.outcome.as_deref().unwrap_or("intended")
                ),
                attempt
                    .settled_at
                    .as_deref()
                    .unwrap_or(&attempt.intended_at),
                Digest::sha256_bytes(&bytes),
                vec![format!("{PUBLICATION_RECEIPTS}/{name}")],
            )?);
        }
    }
    Ok(())
}

pub(crate) fn stable_audit_event(
    repository_id: &str,
    runtime: &RuntimeContext,
    work_item_id: Option<&str>,
    event_type: &str,
    timestamp: &str,
    digest: Digest,
    evidence_refs: Vec<String>,
) -> Result<AuditEvent, ObserverError> {
    let payload = serde_json::json!({
        "repositoryId": repository_id,
        "runtimeVersion": &runtime.runtime_version,
        "runtimeDigest": &runtime.runtime_digest,
        "workItemId": work_item_id,
        "eventType": event_type,
        "timestamp": timestamp,
        "digest": digest,
        "evidenceRefs": evidence_refs,
    });
    let event_digest =
        cockpit_protocol::digest_json(&payload).map_err(|error| ObserverError::State {
            path: PathBuf::from(".ai/audit"),
            message: error.to_string(),
        })?;
    Ok(AuditEvent {
        event_id: event_digest.to_string(),
        repository_id: repository_id.into(),
        work_item_id: work_item_id.map(str::to_owned),
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        timestamp: timestamp.into(),
        event_type: event_type.into(),
        digest,
        evidence_refs,
    })
}

pub(crate) fn parse_epoch_seconds(value: &str) -> Option<u64> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(seconds);
    }
    DateTime::parse_from_rfc3339(value)
        .ok()
        .and_then(|timestamp| timestamp.with_timezone(&Utc).timestamp().try_into().ok())
}

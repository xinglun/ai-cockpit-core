use super::*;

pub fn set_evidence_retention_policy(
    root: &Path,
    work_item_id: &str,
    retention: EvidenceRetention,
    runtime: &RuntimeContext,
) -> Result<EvidenceRetentionPolicy, ObserverError> {
    validate_work_item_id(work_item_id)?;
    validate_evidence_retention(&retention).map_err(|error| ObserverError::State {
        path: root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.retention.json")),
        message: error.to_string(),
    })?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let policy = EvidenceRetentionPolicy {
        schema_version: 1,
        repository_id: contract.repository_id,
        work_item_id: work_item_id.into(),
        retention,
        created_at: now(),
    };
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.retention.json"));
    if path.exists() {
        let existing = read_evidence_retention_policy(&root, work_item_id)?.ok_or_else(|| {
            ObserverError::State {
                path: path.clone(),
                message: "retention policy disappeared while reading".into(),
            }
        })?;
        if existing.repository_id != policy.repository_id
            || existing.work_item_id != policy.work_item_id
            || existing.retention != policy.retention
        {
            return Err(ObserverError::State {
                path,
                message: "conflicting retention policy already exists".into(),
            });
        }
        return Ok(existing);
    }
    let policy_value = serde_json::to_value(&policy).map_err(|error| ObserverError::State {
        path: path.clone(),
        message: error.to_string(),
    })?;
    atomic_json(&path, &policy_value)?;
    let _ = runtime;
    Ok(policy)
}

pub fn read_evidence_retention_policy(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<EvidenceRetentionPolicy>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.retention.json"));
    let value = match read_json(&path) {
        Ok(value) => value,
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let policy: EvidenceRetentionPolicy =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    validate_retention_policy_binding(
        &policy,
        &repository_id(&root).to_string(),
        work_item_id,
        &path,
    )?;
    validate_evidence_retention(&policy.retention).map_err(|error| ObserverError::State {
        path: path.clone(),
        message: error.to_string(),
    })?;
    if DateTime::parse_from_rfc3339(&policy.created_at).is_err()
        || policy
            .retention
            .expires_at
            .as_deref()
            .is_some_and(|value| !valid_retention_expiry(value))
    {
        return Err(ObserverError::State {
            path,
            message: "retention policy timestamps must be RFC3339".into(),
        });
    }
    Ok(Some(policy))
}

pub(crate) fn validate_retention_policy_binding(
    policy: &EvidenceRetentionPolicy,
    expected_repository_id: &str,
    expected_work_item_id: &str,
    path: &Path,
) -> Result<(), ObserverError> {
    if policy.schema_version != 1 {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: format!(
                "unsupported retention policy schemaVersion {}; expected 1",
                policy.schema_version
            ),
        });
    }
    if policy.repository_id != expected_repository_id
        || policy.work_item_id != expected_work_item_id
    {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "retention policy repository/work item binding mismatch".into(),
        });
    }
    Ok(())
}

pub(crate) fn valid_retention_expiry(value: &str) -> bool {
    DateTime::parse_from_rfc3339(value).is_ok() || parse_epoch_seconds(value).is_some()
}

pub fn evidence_purge_plan(
    root: &Path,
    now_epoch_seconds: u64,
) -> Result<Vec<EvidenceDispositionItem>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let evidence_dir = root.join(".ai/evidence");
    let mut items = Vec::new();
    let entries = match fs::read_dir(&evidence_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(items),
        Err(source) => {
            return Err(ObserverError::Read {
                path: evidence_dir,
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: root.join(".ai/evidence"),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(work_item_id) = name.strip_suffix(".verification.json") else {
            continue;
        };
        let path = entry.path();
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let digest = Digest::sha256_bytes(&bytes);
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
        let policy = read_evidence_retention_policy(&root, work_item_id)?;
        let Some(policy) = policy else {
            items.push(EvidenceDispositionItem {
                path: format!(".ai/evidence/{name}"),
                digest,
                classification: DataClassification::Internal,
                persistence: EvidencePersistence::FullCapture,
                disposition: EvidenceDisposition::Retain,
                reason: "no repository retention policy is bound; no automatic disposal".into(),
            });
            continue;
        };
        let expired = policy
            .retention
            .expires_at
            .as_deref()
            .and_then(parse_epoch_seconds)
            .is_some_and(|expiry| expiry <= now_epoch_seconds)
            || policy.retention.retention_days.is_some_and(|days| {
                value["createdAt"]
                    .as_str()
                    .and_then(parse_epoch_seconds)
                    .is_some_and(|created| {
                        created.saturating_add(days.saturating_mul(86_400)) <= now_epoch_seconds
                    })
            });
        items.push(EvidenceDispositionItem {
            path: format!(".ai/evidence/{name}"),
            digest,
            classification: policy.retention.classification,
            persistence: policy.retention.persistence,
            disposition: if expired {
                EvidenceDisposition::PurgePlanned
            } else {
                EvidenceDisposition::Retain
            },
            reason: if expired {
                format!(
                    "retention expired; explicit disposal action={}",
                    policy.retention.disposal_action
                )
            } else {
                "retention window is still active".into()
            },
        });
    }
    items.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(items)
}

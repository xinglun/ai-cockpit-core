use super::*;

pub(crate) fn external_evidence_directory(root: &Path) -> Result<PathBuf, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let ai = root.join(".ai");
    let evidence = ai.join("evidence");
    let external = evidence.join("external");
    for directory in [&ai, &evidence, &external] {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: directory.to_path_buf(),
                    message: "external evidence parent must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: directory.to_path_buf(),
                    message: "external evidence parent is not a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                match fs::create_dir(directory) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let metadata = fs::symlink_metadata(directory).map_err(|source| {
                            ObserverError::Read {
                                path: directory.to_path_buf(),
                                source,
                            }
                        })?;
                        if metadata.file_type().is_symlink() || !metadata.is_dir() {
                            return Err(ObserverError::State {
                                path: directory.to_path_buf(),
                                message: "external evidence parent must be a regular directory"
                                    .into(),
                            });
                        }
                    }
                    Err(source) => {
                        return Err(ObserverError::Read {
                            path: directory.to_path_buf(),
                            source,
                        });
                    }
                }
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: directory.to_path_buf(),
                    source,
                });
            }
        }
    }
    Ok(external)
}

pub(crate) fn existing_external_evidence_directory(
    root: &Path,
) -> Result<Option<PathBuf>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let parents = [
        root.join(".ai"),
        root.join(".ai/evidence"),
        root.join(".ai/evidence/external"),
    ];
    for parent in &parents {
        match fs::symlink_metadata(parent) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: parent.clone(),
                    message: "external evidence parent must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: parent.clone(),
                    message: "external evidence parent is not a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: parent.clone(),
                    source,
                });
            }
        }
    }
    Ok(Some(parents[2].clone()))
}

pub(crate) fn delegated_evidence_observation_directory(
    root: &Path,
    create: bool,
) -> Result<Option<PathBuf>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let directories = [
        root.join(".ai"),
        root.join(".ai/evidence"),
        root.join(".ai/evidence/observations"),
    ];
    for directory in &directories {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: directory.clone(),
                    message: "delegated observation parent must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: directory.clone(),
                    message: "delegated observation parent is not a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && create => {
                match fs::create_dir(directory) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let metadata = fs::symlink_metadata(directory).map_err(|source| {
                            ObserverError::Read {
                                path: directory.clone(),
                                source,
                            }
                        })?;
                        if metadata.file_type().is_symlink() || !metadata.is_dir() {
                            return Err(ObserverError::State {
                                path: directory.clone(),
                                message: "delegated observation parent must be a regular directory"
                                    .into(),
                            });
                        }
                    }
                    Err(source) => {
                        return Err(ObserverError::Read {
                            path: directory.clone(),
                            source,
                        });
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: directory.clone(),
                    source,
                });
            }
        }
    }
    Ok(Some(directories[2].clone()))
}

pub(crate) fn external_evidence_file(
    root: &Path,
    reference: &str,
) -> Result<PathBuf, ObserverError> {
    let Some(name) = reference.strip_prefix(".ai/evidence/external/") else {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "rawEvidenceRef must stay under .ai/evidence/external".into(),
        });
    };
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "rawEvidenceRef must be one safe repository-relative filename".into(),
        });
    }
    let external = external_evidence_directory(root)?;
    let path = external.join(name);
    if let Ok(metadata) = fs::symlink_metadata(&path)
        && metadata.file_type().is_symlink()
    {
        return Err(ObserverError::State {
            path,
            message: "raw evidence leaf must not be a symlink".into(),
        });
    }
    Ok(path)
}

pub(crate) fn delegated_receipt_path(
    root: &Path,
    work_item_id: &str,
    digest: &Digest,
) -> Result<PathBuf, ObserverError> {
    let external = external_evidence_directory(root)?;
    let digest_hex =
        digest
            .as_str()
            .strip_prefix("sha256:")
            .ok_or_else(|| ObserverError::State {
                path: external.clone(),
                message: "delegated evidence digest must be sha256".into(),
            })?;
    Ok(external.join(format!("{work_item_id}.{digest_hex}.delegated.json")))
}

pub(crate) fn publish_immutable_bytes_no_replace(
    path: &Path,
    bytes: &[u8],
    maximum_bytes: u64,
) -> Result<Vec<u8>, ObserverError> {
    if bytes.len() as u64 > maximum_bytes {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "immutable evidence bytes exceed the bounded size limit".into(),
        });
    }

    fn read_existing(path: &Path, maximum_bytes: u64) -> Result<Vec<u8>, ObserverError> {
        let metadata = fs::symlink_metadata(path).map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: "immutable evidence leaf must be a regular non-symlink file".into(),
            });
        }
        if metadata.len() > maximum_bytes {
            return Err(ObserverError::State {
                path: path.to_path_buf(),
                message: "immutable evidence leaf exceeds the bounded size limit".into(),
            });
        }
        read_governance_bytes(path).map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })
    }

    match fs::symlink_metadata(path) {
        Ok(_) => return read_existing(path, maximum_bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    }

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ObserverError::State {
            path: path.to_path_buf(),
            message: "immutable evidence filename is invalid".into(),
        })?;
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_file_name(format!(
        ".{file_name}.tmp-{}-{sequence}",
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
    let result = match fs::hard_link(&temporary, path) {
        Ok(()) => {
            #[cfg(unix)]
            if let Some(parent) = path.parent()
                && let Err(source) =
                    fs::File::open(parent).and_then(|directory| directory.sync_all())
            {
                Err(ObserverError::Read {
                    path: parent.to_path_buf(),
                    source,
                })
            } else {
                Ok(bytes.to_vec())
            }
            #[cfg(not(unix))]
            {
                Ok(bytes.to_vec())
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            read_existing(path, maximum_bytes)
        }
        Err(source) => Err(ObserverError::Read {
            path: path.to_path_buf(),
            source,
        }),
    };
    let cleanup = fs::remove_file(&temporary);
    match cleanup {
        Ok(()) => result,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => result,
        Err(source) => match result {
            Ok(_) => Err(ObserverError::Read {
                path: temporary,
                source,
            }),
            Err(error) => Err(error),
        },
    }
}

pub(crate) fn validate_delegated_metadata(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
) -> Result<PathBuf, ObserverError> {
    if raw_bytes.len() > MAX_EXTERNAL_EVIDENCE_BYTES {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "delegated raw evidence exceeds the bounded size limit".into(),
        });
    }
    for (field, value) in [
        ("provider", evidence.provider.as_str()),
        ("subject", evidence.subject.as_str()),
        ("origin", evidence.origin.as_str()),
        ("collectedAt", evidence.collected_at.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/evidence/external"),
                message: format!("delegated evidence field {field} must not be empty"),
            });
        }
    }
    let raw_path = external_evidence_file(root, &evidence.raw_evidence_ref)?;
    let computed = Digest::sha256_bytes(raw_bytes);
    if computed != evidence.digest {
        return Err(ObserverError::State {
            path: raw_path,
            message: format!(
                "delegated evidence digest mismatch: declared {}, computed {}",
                evidence.digest, computed
            ),
        });
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract_path = if contract_path.is_file() {
        contract_path
    } else {
        root.join(".ai/work-items/archive")
            .join(format!("{work_item_id}.contract.json"))
    };
    let contract = read_contract(&contract_path)?;
    if contract.work_item_id != work_item_id
        || contract.repository_id != repository_id(root).to_string()
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "delegated evidence Work Item or repository binding mismatch".into(),
        });
    }
    Ok(raw_path)
}

pub fn import_delegated_evidence(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
    runtime: &RuntimeContext,
) -> Result<DelegatedEvidenceReceipt, ObserverError> {
    reject_untrusted_gitlab_evidence(root, evidence)?;
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let raw_path = validate_delegated_metadata(&root, work_item_id, evidence, raw_bytes)?;
    match fs::symlink_metadata(&raw_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: raw_path,
                message: "raw evidence leaf must not be a symlink".into(),
            });
        }
        Ok(_) => {
            let metadata =
                fs::symlink_metadata(&raw_path).map_err(|source| ObserverError::Read {
                    path: raw_path.clone(),
                    source,
                })?;
            if metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64 {
                return Err(ObserverError::State {
                    path: raw_path,
                    message: "existing delegated raw evidence exceeds the bounded size limit"
                        .into(),
                });
            }
            let existing =
                read_governance_bytes(&raw_path).map_err(|source| ObserverError::Read {
                    path: raw_path.clone(),
                    source,
                })?;
            if existing != raw_bytes {
                return Err(ObserverError::State {
                    path: raw_path,
                    message: "raw evidence already exists with different bytes".into(),
                });
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            atomic_write(&raw_path, raw_bytes)?;
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: raw_path,
                source,
            });
        }
    }
    let receipt = DelegatedEvidenceReceipt {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        evidence: evidence.clone(),
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        bound_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
    };
    let receipt_path = delegated_receipt_path(&root, work_item_id, &evidence.digest)?;
    if let Ok(metadata) = fs::symlink_metadata(&receipt_path) {
        if metadata.file_type().is_symlink() {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "delegated receipt leaf must not be a symlink".into(),
            });
        }
        if metadata.len() > MAX_REUSABLE_RECEIPT_BYTES {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "existing delegated receipt exceeds the bounded size limit".into(),
            });
        }
        let existing: DelegatedEvidenceReceipt =
            serde_json::from_slice(&read_governance_bytes(&receipt_path).map_err(|source| {
                ObserverError::Read {
                    path: receipt_path.clone(),
                    source,
                }
            })?)
            .map_err(|error| ObserverError::State {
                path: receipt_path.clone(),
                message: format!("invalid existing delegated receipt: {error}"),
            })?;
        if existing.repository_id != receipt.repository_id
            || existing.work_item_id != receipt.work_item_id
            || existing.evidence != receipt.evidence
        {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "delegated receipt already exists with different binding".into(),
            });
        }
        if existing.schema_version != 1 {
            return Err(ObserverError::State {
                path: receipt_path,
                message: "unsupported delegated receipt schema".into(),
            });
        }
        return Ok(existing);
    }
    let value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: receipt_path.clone(),
        message: error.to_string(),
    })?;
    atomic_json(&receipt_path, &value)?;
    Ok(receipt)
}

pub fn list_delegated_evidence(
    root: &Path,
    work_item_id: &str,
) -> Result<Vec<DelegatedEvidenceReceipt>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let Some(external) = existing_external_evidence_directory(root)? else {
        return Ok(Vec::new());
    };
    let mut receipts = Vec::new();
    let entries = fs::read_dir(&external).map_err(|source| ObserverError::Read {
        path: external.clone(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: external.clone(),
            source,
        })?;
        let path = entry.path();
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".delegated.json"))
        {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || metadata.len() > MAX_REUSABLE_RECEIPT_BYTES {
            return Err(ObserverError::State {
                path,
                message: "delegated receipt is symlinked or exceeds the bounded size limit".into(),
            });
        }
        let receipt: DelegatedEvidenceReceipt =
            serde_json::from_slice(&read_governance_bytes(&path).map_err(|source| {
                ObserverError::Read {
                    path: path.clone(),
                    source,
                }
            })?)
            .map_err(|error| ObserverError::State {
                path: path.clone(),
                message: format!("invalid delegated receipt: {error}"),
            })?;
        if receipt.schema_version != 1 {
            return Err(ObserverError::State {
                path,
                message: "unsupported delegated receipt schema".into(),
            });
        }
        if receipt.repository_id != repository_id(root).to_string() {
            return Err(ObserverError::State {
                path,
                message: "delegated receipt repository binding mismatch".into(),
            });
        }
        if receipt.work_item_id != work_item_id {
            continue;
        }
        let raw_path = external_evidence_file(root, &receipt.evidence.raw_evidence_ref)?;
        let raw_metadata =
            fs::symlink_metadata(&raw_path).map_err(|source| ObserverError::Read {
                path: raw_path.clone(),
                source,
            })?;
        if raw_metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64 {
            return Err(ObserverError::State {
                path: raw_path,
                message: "delegated raw evidence exceeds the bounded size limit".into(),
            });
        }
        let raw = read_governance_bytes(&raw_path).map_err(|source| ObserverError::Read {
            path: raw_path.clone(),
            source,
        })?;
        validate_delegated_metadata(root, work_item_id, &receipt.evidence, &raw)?;
        receipts.push(receipt);
    }
    receipts.sort_by(|left, right| {
        left.evidence
            .provider
            .cmp(&right.evidence.provider)
            .then(left.evidence.subject.cmp(&right.evidence.subject))
            .then(
                left.evidence
                    .digest
                    .as_str()
                    .cmp(right.evidence.digest.as_str()),
            )
    });
    Ok(receipts)
}

pub(crate) fn delegated_evidence_observation_path(
    root: &Path,
    work_item_id: &str,
    observation_digest: &Digest,
    create_directory: bool,
) -> Result<Option<PathBuf>, ObserverError> {
    let Some(directory) = delegated_evidence_observation_directory(root, create_directory)? else {
        return Ok(None);
    };
    let digest_hex = observation_digest
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(|| ObserverError::State {
            path: directory.clone(),
            message: "delegated observation selector must use sha256".into(),
        })?;
    Ok(Some(directory.join(format!(
        "{work_item_id}.{digest_hex}.observation.json"
    ))))
}

pub(crate) fn validate_delegated_observation_idempotent_binding(
    existing: &DelegatedEvidenceObservationReceipt,
    expected: &DelegatedEvidenceObservationReceipt,
    path: &Path,
) -> Result<(), ObserverError> {
    if existing.schema_version != expected.schema_version
        || existing.repository_id != expected.repository_id
        || existing.work_item_id != expected.work_item_id
        || existing.observation_digest != expected.observation_digest
        || existing.evidence != expected.evidence
        || existing.protocol_version != expected.protocol_version
        || existing.runtime_version != expected.runtime_version
        || existing.runtime_digest != expected.runtime_digest
    {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "delegated observation selector already exists with different binding".into(),
        });
    }
    Ok(())
}

pub(crate) fn validate_delegated_observation_bound_at(
    receipt: &DelegatedEvidenceObservationReceipt,
    path: &Path,
) -> Result<(), ObserverError> {
    if chrono::DateTime::parse_from_rfc3339(&receipt.bound_at).is_err() {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "delegated observation boundAt must be RFC3339".into(),
        });
    }
    Ok(())
}

pub(crate) fn delegated_observation_selector(
    receipt: &DelegatedEvidenceObservationReceipt,
    receipt_bytes: &[u8],
) -> DelegatedEvidenceObservationSelector {
    DelegatedEvidenceObservationSelector {
        schema_version: cockpit_protocol::DELEGATED_EVIDENCE_OBSERVATION_SELECTOR_SCHEMA_VERSION,
        observation_digest: receipt.observation_digest.clone(),
        receipt_digest: Digest::sha256_bytes(receipt_bytes),
    }
}

pub fn import_delegated_evidence_observation(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
    runtime: &RuntimeContext,
) -> Result<DelegatedEvidenceObservation, ObserverError> {
    reject_untrusted_gitlab_evidence(root, evidence)?;
    import_verified_delegated_evidence_observation(root, work_item_id, evidence, raw_bytes, runtime)
}

pub(crate) fn reject_untrusted_gitlab_evidence(
    root: &Path,
    evidence: &DelegatedEvidence,
) -> Result<(), ObserverError> {
    if evidence.provider == cockpit_protocol::gitlab_finalization::PROVIDER
        && evidence.assurance.rank() >= cockpit_protocol::AssuranceLevel::ProviderVerified.rank()
    {
        return Err(ObserverError::State {
            path: root.join(".ai/evidence/external"),
            message: "GitLab finalization evidence requires the authorized read-only host".into(),
        });
    }
    Ok(())
}

pub(crate) fn import_verified_delegated_evidence_observation(
    root: &Path,
    work_item_id: &str,
    evidence: &DelegatedEvidence,
    raw_bytes: &[u8],
    runtime: &RuntimeContext,
) -> Result<DelegatedEvidenceObservation, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let raw_path = validate_delegated_metadata(&root, work_item_id, evidence, raw_bytes)?;
    let repository_id = repository_id(&root).to_string();
    let observation_digest = cockpit_protocol::delegated_evidence_observation_digest(
        &repository_id,
        work_item_id,
        evidence,
        runtime.protocol_version,
        &runtime.runtime_version,
        &runtime.runtime_digest,
    )
    .map_err(|error| ObserverError::State {
        path: root.join(".ai/evidence/observations"),
        message: format!("serialize delegated observation binding: {error}"),
    })?;
    let expected = DelegatedEvidenceObservationReceipt {
        schema_version: cockpit_protocol::DELEGATED_EVIDENCE_OBSERVATION_SCHEMA_VERSION,
        repository_id,
        work_item_id: work_item_id.into(),
        observation_digest,
        evidence: evidence.clone(),
        protocol_version: runtime.protocol_version,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        bound_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
    };
    cockpit_protocol::validate_delegated_evidence_observation_receipt(&expected).map_err(
        |message| ObserverError::State {
            path: root.join(".ai/evidence/observations"),
            message: message.into(),
        },
    )?;
    validate_delegated_observation_bound_at(&expected, &root.join(".ai/evidence/observations"))?;
    let path = delegated_evidence_observation_path(
        &root,
        work_item_id,
        &expected.observation_digest,
        true,
    )?
    .expect("create returns the observation directory");
    let expected_bytes =
        serde_json::to_vec_pretty(&expected).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("serialize delegated observation receipt: {error}"),
        })?;
    let stored_raw = publish_immutable_bytes_no_replace(
        &raw_path,
        raw_bytes,
        MAX_EXTERNAL_EVIDENCE_BYTES as u64,
    )?;
    if stored_raw != raw_bytes {
        return Err(ObserverError::State {
            path: raw_path,
            message: "raw evidence already exists with different bytes".into(),
        });
    }
    let stored_bytes =
        publish_immutable_bytes_no_replace(&path, &expected_bytes, MAX_REUSABLE_RECEIPT_BYTES)?;
    let receipt: DelegatedEvidenceObservationReceipt = serde_json::from_slice(&stored_bytes)
        .map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("invalid delegated observation receipt: {error}"),
        })?;
    cockpit_protocol::validate_delegated_evidence_observation_receipt(&receipt).map_err(
        |message| ObserverError::State {
            path: path.clone(),
            message: message.into(),
        },
    )?;
    validate_delegated_observation_bound_at(&receipt, &path)?;
    validate_delegated_observation_idempotent_binding(&receipt, &expected, &path)?;
    Ok(DelegatedEvidenceObservation {
        selector: delegated_observation_selector(&receipt, &stored_bytes),
        receipt,
    })
}

pub fn list_delegated_evidence_observations(
    root: &Path,
    work_item_id: &str,
) -> Result<Vec<DelegatedEvidenceObservation>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let Some(directory) = delegated_evidence_observation_directory(root, false)? else {
        return Ok(Vec::new());
    };
    let expected_repository_id = repository_id(root).to_string();
    let entries = fs::read_dir(&directory).map_err(|source| ObserverError::Read {
        path: directory.clone(),
        source,
    })?;
    let mut observations = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: directory.clone(),
            source,
        })?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".observation.json") {
            continue;
        }
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(ObserverError::State {
                path,
                message: "delegated observation must be a regular non-symlink file".into(),
            });
        }
        if metadata.len() > MAX_REUSABLE_RECEIPT_BYTES {
            return Err(ObserverError::State {
                path,
                message: "delegated observation exceeds the bounded size limit".into(),
            });
        }
        let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let receipt: DelegatedEvidenceObservationReceipt =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: format!("invalid delegated observation receipt: {error}"),
            })?;
        cockpit_protocol::validate_delegated_evidence_observation_receipt(&receipt).map_err(
            |message| ObserverError::State {
                path: path.clone(),
                message: message.into(),
            },
        )?;
        validate_delegated_observation_bound_at(&receipt, &path)?;
        validate_work_item_id(&receipt.work_item_id).map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "delegated observation Work Item identity is invalid".into(),
        })?;
        if receipt.repository_id != expected_repository_id {
            return Err(ObserverError::State {
                path,
                message: "delegated observation repository binding mismatch".into(),
            });
        }
        let expected_path = delegated_evidence_observation_path(
            root,
            &receipt.work_item_id,
            &receipt.observation_digest,
            false,
        )?
        .expect("observation directory already exists");
        if path != expected_path {
            return Err(ObserverError::State {
                path,
                message: "delegated observation filename does not match its binding digest".into(),
            });
        }
        if receipt.work_item_id != work_item_id {
            continue;
        }
        let raw_path = external_evidence_file(root, &receipt.evidence.raw_evidence_ref)?;
        let raw_metadata =
            fs::symlink_metadata(&raw_path).map_err(|source| ObserverError::Read {
                path: raw_path.clone(),
                source,
            })?;
        if raw_metadata.file_type().is_symlink() || !raw_metadata.is_file() {
            return Err(ObserverError::State {
                path: raw_path,
                message: "delegated raw evidence must be a regular non-symlink file".into(),
            });
        }
        if raw_metadata.len() > MAX_EXTERNAL_EVIDENCE_BYTES as u64 {
            return Err(ObserverError::State {
                path: raw_path,
                message: "delegated raw evidence exceeds the bounded size limit".into(),
            });
        }
        let raw = read_governance_bytes(&raw_path).map_err(|source| ObserverError::Read {
            path: raw_path.clone(),
            source,
        })?;
        validate_delegated_metadata(root, work_item_id, &receipt.evidence, &raw)?;
        observations.push(DelegatedEvidenceObservation {
            selector: delegated_observation_selector(&receipt, &bytes),
            receipt,
        });
    }
    observations.sort_by(|left, right| {
        left.receipt
            .evidence
            .provider
            .cmp(&right.receipt.evidence.provider)
            .then(
                left.receipt
                    .evidence
                    .subject
                    .cmp(&right.receipt.evidence.subject),
            )
            .then(
                left.receipt
                    .evidence
                    .digest
                    .as_str()
                    .cmp(right.receipt.evidence.digest.as_str()),
            )
            .then(
                left.selector
                    .observation_digest
                    .as_str()
                    .cmp(right.selector.observation_digest.as_str()),
            )
            .then(
                left.selector
                    .receipt_digest
                    .as_str()
                    .cmp(right.selector.receipt_digest.as_str()),
            )
    });
    Ok(observations)
}

pub(crate) fn delegated_evidence_satisfies(
    root: &Path,
    work_item_id: &str,
    requirement: &str,
) -> Result<bool, ObserverError> {
    let provider = requirement.strip_prefix("delegated:");
    if provider.is_none() && !matches!(requirement, "delegated_evidence" | "external_evidence") {
        return Ok(false);
    }
    Ok(list_delegated_evidence(root, work_item_id)?
        .into_iter()
        .any(|receipt| {
            receipt.evidence.validity == EvidenceValidity::Valid
                && provider.is_none_or(|provider| receipt.evidence.provider == provider)
        }))
}

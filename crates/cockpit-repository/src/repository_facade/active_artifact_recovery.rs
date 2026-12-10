use super::*;
use lifecycle_lock_guard::archive_transaction::{self, ArchiveItem, CommittedArchive};

pub(super) fn reject_unjournaled_archive_fragment(
    root: &Path,
    wi: &str,
) -> Result<(), ObserverError> {
    let pinned = legacy_closeout_source::PinnedRoot::open(root)?;
    let directory = pinned.directory()?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&directory, ".ai", &ai_path)?;
    let items_path = ai_path.join("work-items");
    let items = open_cap_directory_nofollow_strict(&ai, "work-items", &items_path)?;
    let archive_path = items_path.join("archive");
    let Some(archive) =
        evidence_store::open_optional_cap_directory_nofollow(&items, "archive", &archive_path)?
    else {
        return Ok(());
    };
    let manifest_name = format!("{wi}.archive.json");
    let manifest_path = archive_path.join(&manifest_name);
    let retirement_receipt_name = format!("{wi}.retirement.json");
    let manifest_absent_or_retirement_unconfirmed = match archive.symlink_metadata(&manifest_name) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Ok(file) if file.is_file() && !file.file_type().is_symlink() => {
            let bytes = legacy_closeout_source::read_regular_cap_bounded(
                &archive,
                &manifest_name,
                &manifest_path,
                4 * MAX_EXTERNAL_EVIDENCE_BYTES as u64,
            )?;
            let manifest = parse_governance_json(&manifest_path, &bytes)?;
            if !matches!(manifest["state"].as_str(), Some("retired" | "replaced")) {
                return Ok(());
            }
            let decisions_path = ai_path.join("decisions");
            let decisions = open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path)?;
            match decisions.symlink_metadata(&retirement_receipt_name) {
                Ok(_) => false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
                Err(source) => {
                    return Err(ObserverError::Read {
                        path: decisions_path.join(retirement_receipt_name),
                        source,
                    });
                }
            }
        }
        Ok(_) => return Ok(()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: manifest_path,
                source,
            });
        }
    };
    if !manifest_absent_or_retirement_unconfirmed {
        return Ok(());
    }
    let candidate_name = format!("{wi}.contract.json");
    let candidate = archive_path.join(&candidate_name);
    match archive.symlink_metadata(&candidate_name) {
        Ok(_) => {
            pinned.require_current()?;
            Err(ObserverError::State {
                path: candidate,
                message: format!(
                    "archive_unjournaled_fragment_preserved: no durable operation binds the preserved Contract to this archive or retirement. No promotion, cleanup, or reissuance was performed. Read-only recovery check: git --no-optional-locks status --short -- .ai/work-items/active/{wi}.contract.json .ai/work-items/active/{wi}.summary.json .ai/work-items/archive/{wi}.contract.json .ai/work-items/archive/{wi}.archive.json .ai/decisions/{wi}.retirement.json. Compare against independently trusted original records before any restoration; repeating this archive request cannot establish ownership."
                ),
            })
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(ObserverError::Read {
            path: candidate,
            source,
        }),
    }
}

pub fn retire_active_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    request: &ActiveWorkItemRetirementRequest,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if request.schema_version != 1 || request.decision_id != "work-item-retirement" {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "retirement request schema or decision id is invalid".into(),
        });
    }
    if !matches!(request.disposition.as_str(), "integrated" | "replaced") {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "retirement disposition must be integrated or replaced".into(),
        });
    }
    if request.actor.trim().is_empty()
        || request.authority_source.trim().is_empty()
        || request.reason.trim().is_empty()
        || runtime.runtime_version.trim().is_empty()
    {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "retirement request requires actor, authority, reason, and Runtime identity"
                .into(),
        });
    }
    if request.disposition == "integrated" && request.successor_work_item_id.is_some() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "integrated retirement cannot include a successor Work Item".into(),
        });
    }
    if request.disposition == "replaced" && request.successor_work_item_id.is_none() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "replaced retirement requires an explicitly linked successor Work Item".into(),
        });
    }

    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let verify_bound = |archive: archive_transaction::BoundArchive<'_>| {
        verify_committed_retirement_evidence(&root, work_item_id, archive)
    };
    let recovered = archive_transaction::recover(
        &lifecycle_lock,
        true,
        |committed| {
            check_committed_retirement(&root, work_item_id, request, runtime, committed).map(|_| ())
        },
        verify_bound,
    )?;
    if let Some(committed) = recovered {
        let receipt =
            check_committed_retirement(&root, work_item_id, request, runtime, &committed)?;
        if let Ok(contract) = read_contract(&root.join(format!(
            ".ai/work-items/archive/{work_item_id}.contract.json"
        ))) {
            lifecycle::discard_terminal_finish_bound_usage_origin(&root, &contract);
        }
        let _ = fs::remove_file(root.join(".ai/knowledge/index.json"));
        return Ok(receipt);
    }
    reject_unjournaled_archive_fragment(&root, work_item_id)?;
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let decisions = root.join(".ai/decisions");
    let active_contract_path = active.join(format!("{work_item_id}.contract.json"));
    let active_summary_path = active.join(format!("{work_item_id}.summary.json"));
    if !is_regular_non_symlink(&active_contract_path)?
        || !is_regular_non_symlink(&active_summary_path)?
    {
        return Err(ObserverError::State {
            path: active_contract_path,
            message: "retirement requires regular active Contract and Summary files".into(),
        });
    }
    let contract = read_contract(&active_contract_path)?;
    let summary = read_json(&active_summary_path)?;
    let expected_repository_id = repository_id(&root).to_string();
    if contract.work_item_id != work_item_id
        || contract.repository_id != expected_repository_id
        || summary["workItemId"] != serde_json::json!(work_item_id)
        || summary["repositoryId"] != serde_json::json!(expected_repository_id)
    {
        return Err(ObserverError::State {
            path: active_contract_path,
            message: "retirement active Contract/Summary identity mismatch".into(),
        });
    }
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let current_snapshot_digest = snapshot_digest(&snapshot)?;
    let current_contract_digest = contract_digest(&active_contract_path)?;
    let current_summary_digest =
        cockpit_protocol::digest_json(&summary).map_err(|error| ObserverError::State {
            path: active_summary_path.clone(),
            message: error.to_string(),
        })?;
    if request
        .repository_id
        .as_ref()
        .is_some_and(|value| value != &expected_repository_id)
        || request
            .contract_digest
            .as_ref()
            .is_some_and(|value| value != &current_contract_digest)
        || request
            .summary_digest
            .as_ref()
            .is_some_and(|value| value != &current_summary_digest)
        || request
            .repository_snapshot_digest
            .as_ref()
            .is_some_and(|value| value != &current_snapshot_digest)
    {
        return Err(ObserverError::State {
            path: active_contract_path,
            message: "retirement request contains a stale or foreign repository identity, Contract, Summary, or snapshot binding".into(),
        });
    }

    if let Some(successor_id) = request.successor_work_item_id.as_deref() {
        validate_work_item_id(successor_id).map_err(|_| ObserverError::State {
            path: root.join(".ai/work-items"),
            message: "successor Work Item identity is invalid".into(),
        })?;
        if successor_id == work_item_id {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: "successor Work Item equals retired Work Item".into(),
            });
        }
        let successor_candidates = [
            root.join(".ai/work-items/active")
                .join(format!("{successor_id}.contract.json")),
            root.join(".ai/work-items/archive")
                .join(format!("{successor_id}.contract.json")),
        ];
        let mut successor_paths = Vec::new();
        for path in successor_candidates {
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                    return Err(ObserverError::State {
                        path,
                        message:
                            "replacement successor Contract must be a regular non-symlink file"
                                .into(),
                    });
                }
                Ok(_) => successor_paths.push(path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => return Err(ObserverError::Read { path, source }),
            }
        }
        if successor_paths.is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: "replacement successor Work Item does not exist".into(),
            });
        }
        if successor_paths.len() > 1 {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message:
                    "replacement successor Work Item has duplicate active and archived Contracts"
                        .into(),
            });
        }
        let successor_path = successor_paths.pop().expect("checked non-empty");
        let successor = read_contract(&successor_path)?;
        if successor.repository_id != expected_repository_id
            || successor.predecessor_work_item_id.as_deref() != Some(work_item_id)
        {
            return Err(ObserverError::State {
                path: successor_path,
                message: "replacement successor is not explicitly linked to the retired Work Item"
                    .into(),
            });
        }
    }

    let receipt_path = decisions.join(format!("{work_item_id}.retirement.json"));
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if fs::symlink_metadata(&receipt_path).is_ok() || fs::symlink_metadata(&manifest_path).is_ok() {
        return Err(ObserverError::State {
            path: receipt_path,
            message: "Work Item retirement already has a terminal record".into(),
        });
    }

    let mut planned = Vec::<(String, PathBuf, PathBuf, Vec<u8>)>::new();
    for (key, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
        ("approach", "approach.json"),
        ("intelligence", "intelligence.json"),
        ("events", "events.jsonl"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        let source = active.join(format!("{work_item_id}.{suffix}"));
        if optional_regular_artifact(&source, "active retirement artifact")? {
            let bytes =
                read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
                    path: source.clone(),
                    source: source_error,
                })?;
            planned.push((
                key.into(),
                source,
                archive.join(format!("{work_item_id}.{suffix}")),
                bytes,
            ));
        }
    }
    for variant in active_artifact_variants(&active)? {
        let Some((variant_work_item_id, _)) = active_artifact_variant_name(&variant.name) else {
            continue;
        };
        if variant_work_item_id != work_item_id {
            continue;
        }
        let source = active.join(&variant.name);
        if !is_regular_non_symlink(&source)? {
            return Err(ObserverError::State {
                path: source,
                message: "retirement artifact variant must be a regular non-symlink file".into(),
            });
        }
        planned.push((
            format!("historicalArtifact{}", planned.len()),
            source.clone(),
            archive.join(&variant.name),
            read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
                path: source,
                source: source_error,
            })?,
        ));
    }
    if !planned.iter().any(|(key, _, _, _)| key == "outcome") {
        let outcome = serde_json::json!({
            "protocolVersion": 1,
            "workItemId": work_item_id,
            "repositoryId": expected_repository_id,
            "state": "retired",
            "verification": {
                "status": "not_verified",
                "required": true,
                "claim": "retirement never asserts verification"
            },
            "historicalStatus": request.disposition,
            "summary": "This Work Item was explicitly retired; its original active records were preserved and were not revalidated as a current result."
        });
        planned.push((
            "outcome".into(),
            PathBuf::new(),
            archive.join(format!("{work_item_id}.outcome.json")),
            serde_json::to_vec_pretty(&outcome).map_err(|error| ObserverError::State {
                path: archive.join(format!("{work_item_id}.outcome.json")),
                message: error.to_string(),
            })?,
        ));
    }
    for (_, _, target, _) in &planned {
        if fs::symlink_metadata(target).is_ok() {
            return Err(ObserverError::State {
                path: target.clone(),
                message: "retirement archive target already exists".into(),
            });
        }
    }

    let mut artifacts = BTreeMap::new();
    for (key, _, target, bytes) in &planned {
        artifacts.insert(
            key.clone(),
            ActiveWorkItemRetirementArtifact {
                path: repository_relative_path(&root, target),
                digest: Digest::sha256_bytes(bytes),
            },
        );
    }
    let mut files = serde_json::Map::new();
    for (key, artifact) in &artifacts {
        files.insert(format!("{key}Path"), serde_json::json!(artifact.path));
        files.insert(format!("{key}Digest"), serde_json::json!(artifact.digest));
    }
    fs::create_dir_all(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })?;
    fs::create_dir_all(&decisions).map_err(|source| ObserverError::Read {
        path: decisions.clone(),
        source,
    })?;

    let manifest = serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "state": if request.disposition == "integrated" { "retired" } else { "replaced" },
        "historicalEvidence": true,
        "closeRequired": false,
        "retirementDisposition": request.disposition,
        "retirementReceiptPath": repository_relative_path(&root, &receipt_path),
        "successorWorkItemId": request.successor_work_item_id,
        "files": files,
        "createdAt": now(),
    });
    let manifest_digest =
        cockpit_protocol::digest_json(&manifest).map_err(|error| ObserverError::State {
            path: manifest_path.clone(),
            message: error.to_string(),
        })?;
    let receipt = ActiveWorkItemRetirementReceipt {
        schema_version: 1,
        decision_id: request.decision_id.clone(),
        disposition: request.disposition.clone(),
        work_item_id: work_item_id.into(),
        repository_id: expected_repository_id,
        contract_digest: current_contract_digest,
        summary_digest: current_summary_digest,
        repository_snapshot_digest: current_snapshot_digest,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        actor: request.actor.clone(),
        authority_source: request.authority_source.clone(),
        reason: request.reason.clone(),
        successor_work_item_id: request.successor_work_item_id.clone(),
        artifacts,
        archive_manifest_digest: manifest_digest,
        verification_claim: "not_verified".into(),
        original_bytes_preserved: true,
        recorded_at: now(),
    };
    let receipt_value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: receipt_path.clone(),
        message: error.to_string(),
    })?;

    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|error| ObserverError::State {
            path: manifest_path,
            message: error.to_string(),
        })?;
    let receipt_bytes =
        serde_json::to_vec_pretty(&receipt_value).map_err(|error| ObserverError::State {
            path: receipt_path,
            message: error.to_string(),
        })?;
    let items = planned
        .iter()
        .map(|(_, source, target, bytes)| ArchiveItem {
            name: target
                .file_name()
                .and_then(|name| name.to_str())
                .expect("planned archive file name"),
            active_bytes: (!source.as_os_str().is_empty()).then_some(bytes.as_slice()),
            archive_bytes: bytes,
        })
        .collect::<Vec<_>>();
    archive_transaction::publish(
        &lifecycle_lock,
        &items,
        &manifest_bytes,
        Some(&receipt_bytes),
        || Ok(()),
        verify_bound,
    )?;
    lifecycle::discard_terminal_finish_bound_usage_origin(&root, &contract);
    let _ = fs::remove_file(root.join(".ai/knowledge/index.json"));
    Ok(receipt_value)
}

fn verify_committed_retirement_evidence(
    root: &Path,
    work_item_id: &str,
    archive: archive_transaction::BoundArchive<'_>,
) -> Result<(), ObserverError> {
    fn retirement_evidence_error(path: &Path, message: &str) -> ObserverError {
        ObserverError::State {
            path: path.to_path_buf(),
            message: message.into(),
        }
    }
    let receipt_path = root.join(format!(".ai/decisions/{work_item_id}.retirement.json"));
    let receipt = archive.receipt.ok_or_else(|| {
        retirement_evidence_error(
            &receipt_path,
            "archive transaction retirement receipt is missing",
        )
    })?;
    let receipt: cockpit_protocol::ActiveWorkItemRetirementReceipt =
        serde_json::from_value(parse_governance_json(&receipt_path, receipt)?)
            .map_err(|error| retirement_evidence_error(&receipt_path, &error.to_string()))?;
    let disposition = match (
        receipt.disposition.as_str(),
        receipt.successor_work_item_id.as_deref(),
    ) {
        ("integrated", None) => retirement_archive::RetirementDisposition::Integrated,
        ("replaced", Some(successor)) => {
            retirement_archive::RetirementDisposition::Replaced(successor)
        }
        _ => {
            return Err(retirement_evidence_error(
                &receipt_path,
                "archive transaction retirement disposition is inconsistent",
            ));
        }
    };
    if retirement_archive::validated_retirement_manifest_digest(
        root,
        work_item_id,
        disposition,
        &receipt.contract_digest,
        archive.manifest,
    )
    .as_ref()
        != Some(archive.manifest_digest)
    {
        return Err(retirement_evidence_error(
            &receipt_path,
            "archive transaction retirement evidence did not verify",
        ));
    }
    Ok(())
}

fn check_committed_retirement(
    root: &Path,
    work_item_id: &str,
    request: &ActiveWorkItemRetirementRequest,
    runtime: &RuntimeContext,
    committed: &CommittedArchive,
) -> Result<serde_json::Value, ObserverError> {
    let path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.retirement.json"));
    let invalid = || ObserverError::State {
        path: path.clone(),
        message: "completed retirement does not match the original decision binding".into(),
    };
    let receipt = parse_governance_json(&path, committed.receipt.as_deref().ok_or_else(invalid)?)?;
    let candidate: ActiveWorkItemRetirementReceipt = serde_json::from_value(receipt.clone())
        .map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    let manifest =
        parse_governance_json(&root.join(".ai/work-items/archive"), &committed.manifest)?;
    let manifest_digest =
        cockpit_protocol::digest_json(&manifest).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: error.to_string(),
        })?;
    if candidate.schema_version != 1
        || candidate.work_item_id != work_item_id
        || candidate.repository_id != repository_id(root).to_string()
        || candidate.decision_id != request.decision_id
        || candidate.disposition != request.disposition
        || candidate.actor != request.actor
        || candidate.authority_source != request.authority_source
        || candidate.reason != request.reason
        || candidate.successor_work_item_id != request.successor_work_item_id
        || candidate.runtime_version != runtime.runtime_version
        || candidate.runtime_digest != runtime.runtime_digest
        || candidate.archive_manifest_digest != manifest_digest
        || request
            .repository_id
            .as_ref()
            .is_some_and(|value| value != &candidate.repository_id)
        || request
            .contract_digest
            .as_ref()
            .is_some_and(|value| value != &candidate.contract_digest)
        || request
            .summary_digest
            .as_ref()
            .is_some_and(|value| value != &candidate.summary_digest)
        || request
            .repository_snapshot_digest
            .as_ref()
            .is_some_and(|value| value != &candidate.repository_snapshot_digest)
    {
        return Err(invalid());
    }
    Ok(receipt)
}

pub fn reconcile_active_artifacts(
    root: &Path,
    work_item_id: &str,
) -> Result<ActiveArtifactReconciliationReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&manifest_path)?;
    verify_archive_manifest(&root, work_item_id, &manifest)?;
    let archived_contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let archived_contract = read_contract(&archived_contract_path)?;
    let expected_repository_id = repository_id(&root).to_string();
    if archived_contract.repository_id != expected_repository_id {
        return Err(ObserverError::State {
            path: archived_contract_path,
            message: "archived Work Item repository identity does not match the current repository"
                .into(),
        });
    }
    let active_contract_path = active.join(format!("{work_item_id}.contract.json"));
    match fs::symlink_metadata(&active_contract_path) {
        Ok(_) => {
            return Err(ObserverError::State {
                path: active_contract_path,
                message:
                    "active Work Item must be archived before reconciling historical artifacts"
                        .into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: active_contract_path,
                source,
            });
        }
    }

    let variants = active_artifact_variants(&active)?
        .into_iter()
        .filter(|variant| {
            active_artifact_variant_name(&variant.name).is_some_and(|(id, _)| id == work_item_id)
        })
        .collect::<Vec<_>>();
    let receipt_path = archive.join(format!("{work_item_id}.artifact-reconciliation.json"));
    if variants.is_empty() {
        if optional_regular_artifact(&receipt_path, "artifact reconciliation receipt")? {
            let value = read_json(&receipt_path)?;
            return serde_json::from_value(value).map_err(|error| ObserverError::State {
                path: receipt_path,
                message: format!("invalid artifact reconciliation receipt: {error}"),
            });
        }
        return Ok(ActiveArtifactReconciliationReceipt {
            schema_version: 1,
            repository_id: expected_repository_id,
            work_item_id: work_item_id.into(),
            state: "already_clean".into(),
            archive_manifest_path: repository_relative_path(&root, &manifest_path),
            moved_artifacts: Vec::new(),
            recorded_at: now(),
        });
    }

    let mut moved: Vec<ActiveArtifactReconciliationArtifact> = Vec::new();
    for variant in &variants {
        let source = active.join(&variant.name);
        optional_regular_artifact(&source, "historical Work Item artifact")?;
        let target = archive.join(&variant.name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(ObserverError::State {
                path: target,
                message: "artifact reconciliation target already exists".into(),
            });
        }
        let bytes = read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
            path: source.clone(),
            source: source_error,
        })?;
        let digest = Digest::sha256_bytes(&bytes);
        if let Err(source_error) = fs::rename(&source, &target) {
            for artifact in moved.iter().rev() {
                let moved_source = root.join(&artifact.source_path);
                let moved_target = root.join(&artifact.target_path);
                let _ = fs::rename(&moved_target, &moved_source);
            }
            return Err(ObserverError::Read {
                path: target,
                source: source_error,
            });
        }
        moved.push(ActiveArtifactReconciliationArtifact {
            source_path: repository_relative_path(&root, &source),
            target_path: repository_relative_path(&root, &target),
            digest,
        });
    }

    let receipt = ActiveArtifactReconciliationReceipt {
        schema_version: 1,
        repository_id: expected_repository_id,
        work_item_id: work_item_id.into(),
        state: "reconciled".into(),
        archive_manifest_path: repository_relative_path(&root, &manifest_path),
        moved_artifacts: moved,
        recorded_at: now(),
    };
    let value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: receipt_path.clone(),
        message: error.to_string(),
    })?;
    let destination = if fs::symlink_metadata(&receipt_path).is_ok() {
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: receipt_path.clone(),
                message: error.to_string(),
            })?;
        let digest_string = digest.to_string();
        let digest_suffix = digest_string
            .strip_prefix("sha256:")
            .unwrap_or(&digest_string);
        archive.join(format!(
            "{work_item_id}.artifact-reconciliation.{digest_suffix}.json"
        ))
    } else {
        receipt_path.clone()
    };
    if let Err(error) = atomic_json(&destination, &value) {
        for artifact in &receipt.moved_artifacts {
            let source = root.join(&artifact.source_path);
            let target = root.join(&artifact.target_path);
            let _ = fs::rename(target, source);
        }
        return Err(error);
    }
    Ok(receipt)
}

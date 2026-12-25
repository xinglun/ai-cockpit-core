use super::*;
use lifecycle_lock_guard::archive_transaction::{self, ArchiveItem};

pub(crate) fn archive_work_item_internal(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    historical_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<ArchivePublication, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    if let Some(runtime) = current_runtime {
        task_authorization::require_task_caller(
            &root,
            work_item_id,
            "archive_when_reviewed",
            runtime,
            caller,
        )?;
    } else {
        task_authorization::reject_legacy_task_write(&root, work_item_id)?;
    }

    let verify_bound = |archive: archive_transaction::BoundArchive<'_>| {
        verify_archive_manifest(&root, work_item_id, archive.manifest)
    };
    if let Some(committed) =
        archive_transaction::recover(&lifecycle_lock, false, |_| Ok(()), verify_bound)?
    {
        if committed.receipt.is_some() {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items/archive"),
                message: "work item has a completed retirement, not an archive".into(),
            });
        }
        let manifest =
            parse_governance_json(&root.join(".ai/work-items/archive"), &committed.manifest)?;
        let state = manifest["state"].as_str().unwrap_or_default();
        if !matches!(state, "archived" | "superseded") {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items/archive"),
                message: "recovered archive has unexpected terminal state".into(),
            });
        }
        if state == "superseded"
            && let Ok(contract) = read_contract(&root.join(format!(
                ".ai/work-items/archive/{work_item_id}.contract.json"
            )))
        {
            lifecycle::discard_terminal_finish_bound_usage_origin(&root, &contract);
        }
        let _ = fs::remove_file(root.join(".ai/knowledge/index.json"));
        return Ok(ArchivePublication {
            receipt: LifecycleReceipt {
                work_item_id: work_item_id.into(),
                state: state.into(),
                timestamp: manifest["createdAt"].as_str().unwrap_or_default().into(),
                start_advisory: None,
                cleanup_discovery: None,
            },
            archive_identity: Digest::sha256_bytes(&committed.manifest),
        });
    }

    active_artifact_recovery::reject_unjournaled_archive_fragment(&root, work_item_id)?;
    let ai = root.join(".ai");
    let active = ai.join("work-items/active");
    let archive = ai.join("work-items/archive");
    let existing_manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    match fs::symlink_metadata(&existing_manifest_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: existing_manifest_path,
                message: "archive manifest must not be a symlink".into(),
            });
        }
        Ok(_) => {
            return Err(ObserverError::State {
                path: existing_manifest_path,
                message: "work item is already archived".into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: existing_manifest_path,
                source,
            });
        }
    }
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let summary: serde_json::Value = read_json(&summary_path)?;
    material_review::require_material_review_gate(&root, &contract, &summary_path, "archive")?;
    require_no_parallel_slot_for_archive(&root, work_item_id)?;
    if let Some(decision) = load_recovery_decision(&root, work_item_id, current_runtime)?
        .filter(|decision| decision.decision == "supersede")
    {
        if let Some(runtime) = current_runtime
            && (decision.runtime_version != runtime.runtime_version
                || decision.runtime_digest != runtime.runtime_digest)
        {
            return Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message:
                    "supersession decision Runtime identity does not match the current Runtime"
                        .into(),
            });
        }
        if let Some(runtime) = current_runtime {
            action_admission::require_current_action_admission_with_caller(
                &root,
                work_item_id,
                "archive_when_reviewed",
                runtime,
                caller,
            )?;
        }
        let archived =
            archive_superseded_work_item(&root, work_item_id, &decision, &lifecycle_lock)?;
        lifecycle::discard_terminal_finish_bound_usage_origin(&root, &contract);
        return Ok(archived);
    }
    require_explicit_resource_finalization_plan(&contract, &contract_path, "archive")?;
    if summary["state"].as_str() != Some(SummaryState::FinishReady.as_str()) {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "archive requires a finish_ready Work Item state".into(),
        });
    }
    if summary["checkpointCount"] != serde_json::json!(1)
        || summary["preflightState"] != serde_json::json!("green")
    {
        return Err(ObserverError::State {
            path: summary_path,
            message: "archive requires one checkpoint and a green preflight result".into(),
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
    if contract.checkpoint_policy.is_some() {
        let current_contract_hash = contract_digest(&contract_path)?.to_string();
        if let Err(errors) = validate_checkpoint_evidence_bindings(
            &contract,
            &summary,
            &repository_id(&root).to_string(),
            &snapshot_digest(&snapshot)?.to_string(),
            &current_contract_hash,
        ) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: format!("checkpoint evidence is invalid: {}", errors.join(", ")),
            });
        }
    }
    let historical_evidence = historical_runtime
        .map(|runtime| validate_historical_archive_evidence(&root, &contract, &snapshot, runtime))
        .transpose()?;
    let evidence_state = if historical_runtime.is_some() {
        verification_evidence_state(&root, &contract, &snapshot, false, None)?
    } else {
        verification_evidence_state(&root, &contract, &snapshot, false, current_runtime)?
    };
    if evidence_state != EvidenceState::Complete {
        return Err(ObserverError::State {
            path: root
                .join(".ai/evidence")
                .join(format!("{work_item_id}.verification.json")),
            message: "archive requires valid verification evidence".into(),
        });
    }
    if let Some(runtime) = current_runtime {
        require_green_governance_with_runtime(
            &root,
            &contract_path,
            &contract,
            &snapshot,
            "archive",
            runtime,
        )?;
    } else {
        require_green_governance(&root, &contract_path, &contract, &snapshot, "archive")?;
    }
    if let Some(runtime) = current_runtime {
        action_admission::require_current_action_admission_with_caller(
            &root,
            work_item_id,
            "archive_when_reviewed",
            runtime,
            caller,
        )?;
    }
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let outcome = read_json(&outcome_path)?;
    if outcome["verification"]["status"] != "verified" {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "archive requires a verified outcome".into(),
        });
    }
    let mut policy_bound_projection = false;
    let mut unavailable_capture = None;
    if outcome.get("taskOutcomeReport").is_some() {
        let events_path = task_outcome_event_path(&root, work_item_id, false);
        let events = validate_task_outcome_events(
            &root,
            &events_path,
            &contract.repository_id,
            work_item_id,
        )?;
        let capture = validate_active_task_outcome_projection_binding(
            &root,
            work_item_id,
            &contract,
            &summary,
            &outcome,
            &events,
            &snapshot_digest(&snapshot).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?,
        )?;
        policy_bound_projection = !summary["taskOutcomeProjectionPolicy"].is_null()
            && !summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null();
        if !policy_bound_projection {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "archive requires the validated Task Outcome projection policy and finish binding".into(),
            });
        }
        if historical_runtime.is_none() {
            unavailable_capture = capture;
        }
    }
    let cleanup_discovery =
        cleanup_recheck::register_archive_cleanup_candidate(&root, work_item_id, || {
            Ok(historical_runtime.is_none()
                && !legacy_closeout_source::has_obligation(&root, work_item_id)
                && effective_resource_context(&root, work_item_id, &contract)?.is_none())
        })?;
    fs::create_dir_all(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })?;
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if manifest_path.exists() {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "archive manifest already exists".into(),
        });
    }
    let mut artifacts: Vec<(String, String)> = vec![
        ("contract".into(), "contract.json".into()),
        ("summary".into(), "summary.json".into()),
        ("outcome".into(), "outcome.json".into()),
    ];
    let events_source = task_outcome_event_path(&root, work_item_id, false);
    if optional_regular_artifact(&events_source, "Task Outcome event stream")? {
        artifacts.push(("events".into(), "events.jsonl".into()));
    }
    let report_source = active.join(format!("{work_item_id}.task-report.json"));
    if optional_regular_artifact(&report_source, "Task Outcome report")? {
        artifacts.push(("taskReport".into(), "task-report.json".into()));
    }
    let markdown_source = active.join(format!("{work_item_id}.task-report.md"));
    if optional_regular_artifact(&markdown_source, "Task Outcome Markdown report")? {
        artifacts.push(("taskReportMarkdown".into(), "task-report.md".into()));
    }
    let approach_source = active.join(format!("{work_item_id}.approach.json"));
    if optional_regular_artifact(&approach_source, "Implementation approach")? {
        artifacts.push(("approach".into(), "approach.json".into()));
    }
    let intelligence_source = active.join(format!("{work_item_id}.intelligence.json"));
    if optional_regular_artifact(&intelligence_source, "Work Item intelligence sidecar")? {
        artifacts.push(("intelligence".into(), "intelligence.json".into()));
    }
    for (index, variant) in active_artifact_variants(&active)?.into_iter().enumerate() {
        let Some(suffix) = variant.name.strip_prefix(&format!("{work_item_id}.")) else {
            continue;
        };
        artifacts.push((format!("historicalArtifact{index}"), suffix.to_owned()));
    }
    let mut pending = Vec::new();
    let cutoff_bound_report = if unavailable_capture.is_some() {
        true
    } else if artifacts
        .iter()
        .any(|(_, suffix)| suffix == "task-report.json")
    {
        let bytes =
            read_governance_bytes(&report_source).map_err(|source| ObserverError::Read {
                path: report_source.clone(),
                source,
            })?;
        let report: TaskOutcomeReport =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: report_source.clone(),
                message: format!("active Task Outcome report is invalid: {error}"),
            })?;
        if let Some(usage) = report.usage.as_ref() {
            usage::validate_frozen_usage_snapshot(&root, usage)?;
        }
        report.usage.is_some()
    } else {
        false
    };
    for (name, suffix) in artifacts {
        let source_path = active.join(format!("{work_item_id}.{suffix}"));
        if name.starts_with("historicalArtifact")
            && !optional_regular_artifact(&source_path, "historical Work Item artifact")?
        {
            continue;
        }
        let target = archive.join(format!("{work_item_id}.{suffix}"));
        let source_bytes =
            read_governance_bytes(&source_path).map_err(|error| ObserverError::Read {
                path: source_path.clone(),
                source: error,
            })?;
        let archived_bytes = if cutoff_bound_report
            && matches!(suffix.as_str(), "task-report.json" | "task-report.md")
        {
            source_bytes.clone()
        } else {
            normalized_archive_artifact_bytes(&suffix, &source_bytes, work_item_id)?
        };
        let archived_bytes = if policy_bound_projection && suffix == "outcome.json" {
            let mut normalized: serde_json::Value = serde_json::from_slice(&archived_bytes)
                .map_err(|error| ObserverError::State {
                    path: target.clone(),
                    message: format!("invalid normalized Outcome while preserving report: {error}"),
                })?;
            let original: serde_json::Value =
                serde_json::from_slice(&source_bytes).map_err(|error| ObserverError::State {
                    path: source_path.clone(),
                    message: format!("invalid active Outcome while preserving report: {error}"),
                })?;
            if let Some(report) = original.get("taskOutcomeReport") {
                normalized["taskOutcomeReport"] = report.clone();
            }
            serde_json::to_vec_pretty(&normalized).map_err(|error| ObserverError::State {
                path: target.clone(),
                message: format!("serialize frozen Outcome report copy: {error}"),
            })?
        } else {
            archived_bytes
        };
        if target.exists() {
            return Err(ObserverError::State {
                path: target,
                message: "archive target already exists".into(),
            });
        }
        pending.push((
            name.to_string(),
            suffix.to_string(),
            source_path,
            target,
            source_bytes,
            archived_bytes,
        ));
    }
    if let Some(capture) = unavailable_capture.as_ref() {
        for (name, expected) in capture.artifacts() {
            if !pending.iter().any(|(_, suffix, _, _, source, archived)| {
                suffix == name && source == expected && archived == expected
            }) {
                return Err(ObserverError::State {
                    path: active.join(format!("{work_item_id}.{name}")),
                    message:
                        "unavailable Usage report changed after its finish binding was verified"
                            .into(),
                });
            }
        }
    }
    let task_report_digest = pending
        .iter()
        .find(|(_, suffix, ..)| suffix == "task-report.json")
        .map(|(_, _, _, _, _, bytes)| Digest::sha256_bytes(bytes).to_string());
    let task_report_markdown_digest = pending
        .iter()
        .find(|(_, suffix, ..)| suffix == "task-report.md")
        .map(|(_, _, _, _, _, bytes)| Digest::sha256_bytes(bytes).to_string());
    if let Some((_, suffix, _, _, _, archived_bytes)) = pending
        .iter_mut()
        .find(|(_, suffix, ..)| suffix == "outcome.json")
    {
        let mut outcome: serde_json::Value =
            serde_json::from_slice(archived_bytes).map_err(|error| ObserverError::State {
                path: archive.join(format!("{work_item_id}.{suffix}")),
                message: format!("invalid normalized Outcome while archiving: {error}"),
            })?;
        if let Some(digest) = task_report_digest {
            outcome["taskReportDigest"] = serde_json::Value::String(digest);
        }
        if let Some(digest) = task_report_markdown_digest {
            outcome["taskReportMarkdownDigest"] = serde_json::Value::String(digest);
        }
        *archived_bytes =
            serde_json::to_vec_pretty(&outcome).map_err(|error| ObserverError::State {
                path: archive.join(format!("{work_item_id}.{suffix}")),
                message: format!("serialize normalized Outcome while archiving: {error}"),
            })?;
    }
    let mut files = serde_json::Map::new();
    let mut historical_artifacts = Vec::new();
    for (name, suffix, _, _, _, archived_bytes) in &pending {
        files.insert(
            format!("{name}Path"),
            serde_json::Value::String(format!(".ai/work-items/archive/{work_item_id}.{suffix}")),
        );
        files.insert(
            format!("{name}Digest"),
            serde_json::Value::String(Digest::sha256_bytes(archived_bytes).to_string()),
        );
        if name.starts_with("historicalArtifact") {
            let path = format!(".ai/work-items/archive/{work_item_id}.{suffix}");
            let kind = if suffix.starts_with("outcome.") {
                "outcome"
            } else {
                "events"
            };
            historical_artifacts.push(serde_json::json!({
                "path": path,
                "kind": kind,
                "digest": Digest::sha256_bytes(archived_bytes),
            }));
        }
    }
    let timestamp = now();
    let lifecycle_time = usage::lifecycle_now();
    let archive_authority = if let Some(runtime) = current_runtime {
        task_authorization::archive_publication_authority(
            &root,
            work_item_id,
            &contract,
            runtime,
            caller,
            task_authorization::ArchiveAuthorityBoundary::OriginalPublication,
        )?
    } else {
        None
    };
    let mut manifest = serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "repositoryId": repository_id(&root).to_string(),
        "state": "archived",
        "closeRequired": true,
        "files": files,
        "historicalArtifacts": historical_artifacts,
        "createdAt": timestamp,
        "occurredAt": lifecycle_time,
        "recordedAt": lifecycle_time,
        "actorProvenance": "unknown",
    });
    if let Some(runtime) = current_runtime {
        manifest["runtimeVersion"] = runtime.runtime_version.clone().into();
        manifest["runtimeDigest"] = runtime.runtime_digest.to_string().into();
        if historical_evidence.is_none() {
            manifest[outcome_render::OUTCOME_TRANSPORT_ORIGIN_FIELD] =
                outcome_render::OUTCOME_TRANSPORT_ORIGIN_VERSION.into();
        }
    }
    if let Some(binding) = historical_evidence {
        manifest["historicalEvidence"] = binding;
        manifest["archiveRoute"] = serde_json::json!("historical_evidence_compatibility");
    }
    if let Some(authority) = archive_authority {
        manifest[archive_transaction::ARCHIVE_PUBLICATION_AUTHORITY_FIELD] =
            serde_json::to_value(authority).map_err(|error| ObserverError::State {
                path: manifest_path.clone(),
                message: error.to_string(),
            })?;
    }
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|error| ObserverError::State {
            path: manifest_path,
            message: error.to_string(),
        })?;
    let items = pending
        .iter()
        .map(|(_, _, _, target, source, archived)| ArchiveItem {
            name: target
                .file_name()
                .and_then(|name| name.to_str())
                .expect("planned archive file name"),
            active_bytes: Some(source),
            archive_bytes: archived,
        })
        .collect::<Vec<_>>();
    archive_transaction::publish(
        &lifecycle_lock,
        &items,
        &manifest_bytes,
        None,
        || {
            if let Some(capture) = unavailable_capture.as_ref() {
                capture.verify_archive_install(&root, work_item_id)?;
            }
            Ok(())
        },
        verify_bound,
    )?;
    let archive_identity = Digest::sha256_bytes(&manifest_bytes);
    let _ = fs::remove_file(ai.join("knowledge/index.json"));
    Ok(ArchivePublication {
        receipt: LifecycleReceipt {
            work_item_id: work_item_id.into(),
            state: "archived".into(),
            timestamp,
            start_advisory: None,
            cleanup_discovery,
        },
        archive_identity,
    })
}

pub(crate) fn archive_superseded_work_item(
    root: &Path,
    work_item_id: &str,
    decision: &RecoveryDecisionReceipt,
    lifecycle_lock: &LifecycleLockGuard,
) -> Result<ArchivePublication, ObserverError> {
    let ai = root.join(".ai");
    let active = ai.join("work-items/active");
    let archive = ai.join("work-items/archive");
    fs::create_dir_all(&archive).map_err(|source| ObserverError::Read {
        path: archive.clone(),
        source,
    })?;
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if fs::symlink_metadata(&manifest_path).is_ok() {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "archive manifest already exists".into(),
        });
    }
    let mut candidates: Vec<(String, String)> = vec![
        ("contract".into(), "contract.json".into()),
        ("summary".into(), "summary.json".into()),
        ("outcome".into(), "outcome.json".into()),
        ("approach".into(), "approach.json".into()),
        ("intelligence".into(), "intelligence.json".into()),
        ("events".into(), "events.jsonl".into()),
        ("taskReport".into(), "task-report.json".into()),
        ("taskReportMarkdown".into(), "task-report.md".into()),
    ];
    for (index, variant) in active_artifact_variants(&active)?.into_iter().enumerate() {
        let Some(suffix) = variant.name.strip_prefix(&format!("{work_item_id}.")) else {
            continue;
        };
        candidates.push((format!("historicalArtifact{index}"), suffix.to_owned()));
    }
    let mut files = serde_json::Map::new();
    let mut historical_artifacts = Vec::new();
    let mut pending = Vec::new();
    for (name, suffix) in candidates {
        let source = active.join(format!("{work_item_id}.{suffix}"));
        if !optional_regular_artifact(&source, name.as_str())? {
            continue;
        }
        let target = archive.join(format!("{work_item_id}.{suffix}"));
        if fs::symlink_metadata(&target).is_ok() {
            return Err(ObserverError::State {
                path: target,
                message: "superseded archive target already exists".into(),
            });
        }
        let bytes = read_governance_bytes(&source).map_err(|source_error| ObserverError::Read {
            path: source.clone(),
            source: source_error,
        })?;
        files.insert(
            format!("{name}Path"),
            serde_json::json!(format!(".ai/work-items/archive/{work_item_id}.{suffix}")),
        );
        files.insert(
            format!("{name}Digest"),
            serde_json::json!(Digest::sha256_bytes(&bytes).to_string()),
        );
        if name.starts_with("historicalArtifact") {
            historical_artifacts.push(serde_json::json!({
                "path": format!(".ai/work-items/archive/{work_item_id}.{suffix}"),
                "kind": if suffix.starts_with("outcome.") { "outcome" } else { "events" },
                "digest": Digest::sha256_bytes(&bytes),
            }));
        }
        pending.push((target, bytes));
    }
    for (required, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
    ] {
        if !files.contains_key(&format!("{required}Digest")) {
            return Err(ObserverError::State {
                path: active.join(format!("{work_item_id}.{suffix}")),
                message: "superseded archive requires contract, summary, and outcome".into(),
            });
        }
    }
    let timestamp = now();
    let decision_value = serde_json::to_value(decision).map_err(|error| ObserverError::State {
        path: ai.join("decisions"),
        message: error.to_string(),
    })?;
    let canonical_decision_path = ai
        .join("decisions")
        .join(format!("{work_item_id}.recovery.json"));
    let decision_path =
        if read_json(&canonical_decision_path).ok().as_ref() == Some(&decision_value) {
            canonical_decision_path
        } else {
            let digest = cockpit_protocol::digest_json(&decision_value).map_err(|error| {
                ObserverError::State {
                    path: ai.join("decisions"),
                    message: error.to_string(),
                }
            })?;
            let digest_string = digest.to_string();
            let suffix = digest_string
                .strip_prefix("sha256:")
                .unwrap_or(&digest_string);
            ai.join("decisions")
                .join(format!("{work_item_id}.recovery.{suffix}.json"))
        };
    let manifest = serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "state": "superseded",
        "historicalEvidence": true,
        "supersededBy": decision.successor_work_item_id,
        "supersessionDecisionPath": repository_relative_path(root, &decision_path),
        "files": files,
        "historicalArtifacts": historical_artifacts,
        "createdAt": timestamp,
    });
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|error| ObserverError::State {
            path: manifest_path,
            message: error.to_string(),
        })?;
    let items = pending
        .iter()
        .map(|(target, bytes)| ArchiveItem {
            name: target
                .file_name()
                .and_then(|name| name.to_str())
                .expect("planned archive file name"),
            active_bytes: Some(bytes),
            archive_bytes: bytes,
        })
        .collect::<Vec<_>>();
    archive_transaction::publish(
        lifecycle_lock,
        &items,
        &manifest_bytes,
        None,
        || Ok(()),
        |archive| verify_archive_manifest(root, work_item_id, archive.manifest),
    )?;
    let archive_identity = Digest::sha256_bytes(&manifest_bytes);
    let _ = fs::remove_file(ai.join("knowledge/index.json"));
    Ok(ArchivePublication {
        receipt: LifecycleReceipt {
            work_item_id: work_item_id.into(),
            state: "superseded".into(),
            timestamp,
            start_advisory: None,
            cleanup_discovery: None,
        },
        archive_identity,
    })
}

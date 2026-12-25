use super::*;

fn capture_legacy_terminal_archive(
    root: &Path,
    successor_id: &str,
    expected_repository_id: &str,
    manifest: &serde_json::Value,
    manifest_bytes: &[u8],
) -> Result<LegacyTerminalArchiveCapture, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{successor_id}.archive.json"));
    if !is_regular_non_symlink(&manifest_path)?
        || super::super::read_governance_bytes(&manifest_path).map_err(|source| {
            ObserverError::Read {
                path: manifest_path.clone(),
                source,
            }
        })? != manifest_bytes
    {
        return Err(recovery_decision_error(
            manifest_path,
            "legacy_successor_evidence_invalid",
            "legacy successor archive manifest changed during terminal verification",
        ));
    }
    let captured_manifest: serde_json::Value =
        serde_json::from_slice(manifest_bytes).map_err(|error| {
            recovery_decision_error(
                manifest_path.clone(),
                "legacy_successor_evidence_invalid",
                format!("legacy successor archive manifest is invalid: {error}"),
            )
        })?;
    if &captured_manifest != manifest
        || manifest["workItemId"] != serde_json::json!(successor_id)
        || manifest["state"] != serde_json::json!("archived")
        || manifest["closeRequired"] != serde_json::json!(true)
        || manifest
            .get("repositoryId")
            .is_some_and(|value| value != expected_repository_id)
    {
        return Err(recovery_decision_error(
            manifest_path,
            "legacy_successor_evidence_invalid",
            "legacy successor archive identity or terminal state is invalid",
        ));
    }
    let files = manifest["files"].as_object().ok_or_else(|| {
        recovery_decision_error(
            archive.join(format!("{successor_id}.archive.json")),
            "legacy_successor_evidence_invalid",
            "legacy successor archive file manifest is missing",
        )
    })?;
    let declared_files = [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
        ("events", "events.jsonl"),
        ("approach", "approach.json"),
        ("intelligence", "intelligence.json"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ];
    let mut captured = BTreeMap::<String, Vec<u8>>::new();
    for (name, suffix) in declared_files {
        let digest_key = format!("{name}Digest");
        let path_key = format!("{name}Path");
        let Some(expected) = files.get(&digest_key) else {
            if files.contains_key(&path_key) {
                return Err(recovery_decision_error(
                    archive.join(format!("{successor_id}.archive.json")),
                    "legacy_successor_evidence_invalid",
                    format!("legacy successor {name} path has no digest"),
                ));
            }
            continue;
        };
        let expected: Digest = serde_json::from_value(expected.clone()).map_err(|error| {
            recovery_decision_error(
                archive.join(format!("{successor_id}.archive.json")),
                "legacy_successor_evidence_invalid",
                format!("legacy successor {name} digest is invalid: {error}"),
            )
        })?;
        let expected_path = format!(".ai/work-items/archive/{successor_id}.{suffix}");
        if files
            .get(&path_key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|path| path != expected_path)
        {
            return Err(recovery_decision_error(
                archive.join(format!("{successor_id}.archive.json")),
                "legacy_successor_evidence_invalid",
                format!("legacy successor {name} path is not canonical"),
            ));
        }
        let path = archive.join(format!("{successor_id}.{suffix}"));
        if !is_regular_non_symlink(&path)? {
            return Err(recovery_decision_error(
                path,
                "legacy_successor_evidence_missing",
                format!("legacy successor {name} file is missing or not regular"),
            ));
        }
        let bytes =
            super::super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
        if Digest::sha256_bytes(&bytes) != expected {
            return Err(recovery_decision_error(
                path,
                "legacy_successor_evidence_invalid",
                format!("legacy successor {name} bytes do not match the archive manifest"),
            ));
        }
        captured.insert(name.to_owned(), bytes);
    }
    for name in ["contract", "summary", "outcome"] {
        if !captured.contains_key(name) {
            return Err(recovery_decision_error(
                archive.join(format!("{successor_id}.{name}.json")),
                "legacy_successor_evidence_missing",
                format!("legacy successor archive is missing {name}"),
            ));
        }
    }
    let contract_path = archive.join(format!("{successor_id}.contract.json"));
    let contract_document = super::super::parse_contract_document(
        captured
            .get("contract")
            .expect("required captured Contract"),
        &contract_path,
    )?;
    let contract = contract_document.contract;
    let summary: serde_json::Value =
        serde_json::from_slice(captured.get("summary").expect("required captured Summary"))
            .map_err(|error| {
                recovery_decision_error(
                    archive.join(format!("{successor_id}.summary.json")),
                    "legacy_successor_evidence_invalid",
                    format!("legacy successor Summary is invalid: {error}"),
                )
            })?;
    let outcome: serde_json::Value =
        serde_json::from_slice(captured.get("outcome").expect("required captured Outcome"))
            .map_err(|error| {
                recovery_decision_error(
                    archive.join(format!("{successor_id}.outcome.json")),
                    "legacy_successor_evidence_invalid",
                    format!("legacy successor Outcome is invalid: {error}"),
                )
            })?;
    if contract.work_item_id != successor_id || contract.repository_id != expected_repository_id {
        return Err(recovery_decision_error(
            contract_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Contract identity is not repository-bound",
        ));
    }
    reject_current_task_outcome_markers_in_legacy_archive(
        root,
        successor_id,
        manifest,
        &summary,
        &outcome,
        captured.get("events").map(Vec::as_slice),
    )?;
    if let Some(events) = captured.get("events") {
        let events_path = archive.join(format!("{successor_id}.events.jsonl"));
        super::super::validate_task_outcome_events_bytes(
            &events_path,
            events,
            expected_repository_id,
            successor_id,
        )?;
    }
    Ok(LegacyTerminalArchiveCapture {
        contract,
        contract_digest: contract_document.digest,
        summary,
        outcome,
    })
}

pub(super) fn validate_legacy_successor_terminal_evidence(
    root: &Path,
    successor_id: &str,
    expected_repository_id: &str,
    successor_contract_path: &Path,
) -> Result<(), ObserverError> {
    let archive = root
        .join(".ai/work-items/archive")
        .join(format!("{successor_id}.archive.json"));
    let has_manifest = is_regular_non_symlink(&archive).map_err(|error| {
        recovery_decision_error(&archive, "legacy_successor_evidence_missing", error)
    })?;
    if !has_manifest {
        return Err(recovery_decision_error(
            archive,
            "legacy_successor_evidence_missing",
            "legacy successor has no archive manifest",
        ));
    }
    let manifest_bytes =
        super::super::read_governance_bytes(&archive).map_err(|source| ObserverError::Read {
            path: archive.clone(),
            source,
        })?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_bytes).map_err(|error| {
        recovery_decision_error(&archive, "legacy_successor_evidence_invalid", error)
    })?;
    let capture = capture_legacy_terminal_archive(
        root,
        successor_id,
        expected_repository_id,
        &manifest,
        &manifest_bytes,
    )?;
    let LegacyTerminalArchiveCapture {
        contract: successor_contract,
        contract_digest: expected_contract_digest,
        summary,
        outcome,
    } = capture;
    if successor_contract.work_item_id != successor_id
        || successor_contract.repository_id != expected_repository_id
    {
        return Err(recovery_decision_error(
            successor_contract_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Contract identity is not repository-bound",
        ));
    }

    let summary_path = root
        .join(".ai/work-items/archive")
        .join(format!("{successor_id}.summary.json"));
    if summary["workItemId"] != serde_json::json!(successor_id)
        || summary["state"].as_str() != Some(ActiveWorkItemSummaryState::FinishReady.as_str())
        || summary["checkpointCount"] != serde_json::json!(1)
        || summary["preflightState"] != serde_json::json!("green")
    {
        return Err(recovery_decision_error(
            summary_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Summary is not a verified terminal projection",
        ));
    }

    let outcome_path = root
        .join(".ai/work-items/archive")
        .join(format!("{successor_id}.outcome.json"));
    if outcome["workItemId"] != serde_json::json!(successor_id)
        || outcome["verification"]["status"] != serde_json::json!("verified")
    {
        return Err(recovery_decision_error(
            outcome_path,
            "legacy_successor_evidence_invalid",
            "legacy successor Outcome is not verified",
        ));
    }

    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{successor_id}.verification.json"));
    if !is_regular_non_symlink(&evidence_path).map_err(|error| {
        recovery_decision_error(&evidence_path, "legacy_successor_evidence_missing", error)
    })? {
        return Err(recovery_decision_error(
            evidence_path,
            "legacy_successor_evidence_missing",
            "legacy successor has no verification evidence",
        ));
    }
    let evidence = read_json(&evidence_path).map_err(|error| {
        recovery_decision_error(&evidence_path, "legacy_successor_evidence_invalid", error)
    })?;
    let runtime_version = evidence["runtimeVersion"].as_str().unwrap_or_default();
    let runtime_digest = evidence["runtimeDigest"].as_str().unwrap_or_default();
    let snapshot_digest = evidence["repositorySnapshotDigest"]
        .as_str()
        .unwrap_or_default();
    if evidence["evidenceSchemaVersion"] != serde_json::json!(2)
        || evidence["workItemId"] != serde_json::json!(successor_id)
        || evidence["repositoryId"] != serde_json::json!(expected_repository_id)
        || evidence["passed"] != serde_json::json!(true)
        || evidence["contractDigest"] != serde_json::json!(expected_contract_digest)
        || runtime_version.trim().is_empty()
        || !valid_sha256_digest(runtime_digest)
        || !valid_sha256_digest(snapshot_digest)
    {
        return Err(recovery_decision_error(
            evidence_path,
            "legacy_successor_evidence_invalid",
            "legacy successor verification evidence is missing a strict identity binding",
        ));
    }
    if let Some(receipt) = evidence.get("receipt") {
        let Some(receipt_digest) = evidence["receiptDigest"].as_str() else {
            return Err(recovery_decision_error(
                evidence_path,
                "legacy_successor_evidence_invalid",
                "legacy successor verification receipt digest is missing",
            ));
        };
        let actual = cockpit_protocol::digest_json(receipt).map_err(|error| {
            recovery_decision_error(&evidence_path, "legacy_successor_evidence_invalid", error)
        })?;
        if receipt_digest != actual.to_string() {
            return Err(recovery_decision_error(
                evidence_path,
                "legacy_successor_evidence_invalid",
                "legacy successor verification receipt digest is stale",
            ));
        }
    }
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{successor_id}.close.json"));
    if !close_decision_is_valid_for_status(root, successor_id, expected_repository_id) {
        return Err(recovery_decision_error(
            close_path,
            "legacy_successor_evidence_missing",
            "legacy successor has no valid confirmed close decision",
        ));
    }
    Ok(())
}

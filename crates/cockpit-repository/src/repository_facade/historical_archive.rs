use super::*;

pub(crate) fn validate_legacy_archive_git_anchor(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    captured: &CapturedArchiveProjection,
) -> Result<Option<TaskOutcomeReport>, ObserverError> {
    let manifest_path = format!(".ai/work-items/archive/{work_item_id}.archive.json");
    let revisions = git_text(
        root,
        &[
            "log",
            "--reverse",
            "--diff-filter=A",
            "--format=%H",
            "HEAD",
            "--",
            &manifest_path,
        ],
    )
    .filter(|revisions| !revisions.trim().is_empty())
    .ok_or_else(|| ObserverError::State {
        path: root.join(&manifest_path),
        message: "legacy Task Outcome has no fixed archive-introduction revision; preserve the raw report and use a Runtime with a supported adapter".into(),
    })?;
    let revision = revisions.lines().next().ok_or_else(|| ObserverError::State {
        path: root.join(&manifest_path),
        message: "legacy Task Outcome has no fixed archive-introduction revision; preserve the raw report and use a Runtime with a supported adapter".into(),
    })?;
    let mut paths = vec![
        manifest_path.clone(),
        format!(".ai/work-items/archive/{work_item_id}.contract.json"),
        format!(".ai/work-items/archive/{work_item_id}.summary.json"),
        format!(".ai/work-items/archive/{work_item_id}.outcome.json"),
    ];
    for (name, suffix) in [
        ("eventsDigest", "events.jsonl"),
        ("taskReportDigest", "task-report.json"),
        ("taskReportMarkdownDigest", "task-report.md"),
    ] {
        if manifest["files"][name].is_string() {
            paths.push(format!(".ai/work-items/archive/{work_item_id}.{suffix}"));
        }
    }
    let evidence_path = format!(".ai/evidence/{work_item_id}.verification.json");
    let mut fixed_files = BTreeMap::<String, Vec<u8>>::new();
    for path in paths {
        let committed = git_revision_blob_bytes(root, revision, &path).map_err(|_| ObserverError::State {
            path: root.join(&path),
            message: format!("legacy Task Outcome path {path} is not present at fixed Git revision {revision}"),
        })?;
        let current =
            captured_archive_file_bytes(captured, &path).ok_or_else(|| ObserverError::State {
                path: root.join(&path),
                message: format!(
                    "legacy Task Outcome path {path} was not captured by archive verification"
                ),
            })?;
        if committed != current {
            return Err(ObserverError::State {
                path: root.join(&path),
                message: format!(
                    "legacy Task Outcome bytes differ from fixed Git revision {revision}; preserve the original and use a Runtime with a supported adapter"
                ),
            });
        }
        fixed_files.insert(path, committed);
    }
    let fixed_manifest_bytes = fixed_files
        .get(&manifest_path)
        .expect("fixed manifest path is included");
    let fixed_manifest: serde_json::Value =
        serde_json::from_slice(fixed_manifest_bytes).map_err(|error| ObserverError::State {
            path: root.join(&manifest_path),
            message: format!("fixed legacy archive manifest is invalid: {error}"),
        })?;
    if &fixed_manifest != manifest {
        return Err(ObserverError::State {
            path: root.join(&manifest_path),
            message: format!(
                "legacy Task Outcome manifest differs from fixed Git revision {revision}"
            ),
        });
    }
    if manifest["files"]["taskReportDigest"].is_string() {
        let relative_report_path =
            format!(".ai/work-items/archive/{work_item_id}.task-report.json");
        let report_path = root.join(&relative_report_path);
        let report_bytes = fixed_files
            .get(&relative_report_path)
            .expect("fixed report path is included");
        let report_value: serde_json::Value =
            serde_json::from_slice(report_bytes).map_err(|error| ObserverError::State {
                path: report_path.clone(),
                message: format!("legacy Task Outcome JSON is invalid: {error}"),
            })?;
        let report: TaskOutcomeReport =
            serde_json::from_value(report_value.clone()).map_err(|error| ObserverError::State {
                path: report_path.clone(),
                message: format!("legacy Task Outcome JSON schema is unsupported: {error}"),
            })?;
        if report.format != "ai-cockpit.task-outcome"
            || report.schema_version != 1
            || report.work_item_id != work_item_id
            || report.bindings.work_item_id != work_item_id
            || report.bindings.repository_id != captured.repository_id
        {
            return Err(ObserverError::State {
                path: report_path,
                message: "legacy Task Outcome JSON format, schema, or identity is unsupported"
                    .into(),
            });
        }
        let canonical_json =
            serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
                path: report_path.clone(),
                message: error.to_string(),
            })?;
        if canonical_json.as_slice() != report_bytes.as_slice() {
            return Err(task_outcome_projection_mismatch(
                &report_path,
                "JSON",
                "ai-cockpit.task-outcome/schema-v1",
                &canonical_json,
                report_bytes,
            ));
        }
        let relative_outcome_path = format!(".ai/work-items/archive/{work_item_id}.outcome.json");
        let outcome: serde_json::Value = serde_json::from_slice(
            fixed_files
                .get(&relative_outcome_path)
                .expect("fixed Outcome path is included"),
        )
        .map_err(|error| ObserverError::State {
            path: root.join(&relative_outcome_path),
            message: format!("fixed legacy Outcome JSON is invalid: {error}"),
        })?;
        let relative_summary_path = format!(".ai/work-items/archive/{work_item_id}.summary.json");
        let summary: serde_json::Value = serde_json::from_slice(
            fixed_files
                .get(&relative_summary_path)
                .expect("fixed Summary path is included"),
        )
        .map_err(|error| ObserverError::State {
            path: root.join(&relative_summary_path),
            message: format!("fixed legacy Summary JSON is invalid: {error}"),
        })?;
        let fixed_verification = fixed_legacy_verification_receipt(
            root,
            revision,
            work_item_id,
            &evidence_path,
            &report,
            &read_legacy_archive_verification_binding(
                root,
                work_item_id,
                &evidence_path,
                &report,
                &outcome,
                &summary,
                &captured.repository_id,
            )?,
            &captured.repository_id,
        )?;
        let current = captured
            .verification_evidence_bytes
            .as_deref()
            .ok_or_else(|| ObserverError::State {
                path: root.join(&evidence_path),
                message: "legacy Task Outcome verification receipt was not captured by archive verification".into(),
            })?;
        if current != fixed_verification {
            return Err(ObserverError::State {
                path: root.join(&evidence_path),
                message: "legacy Task Outcome verification receipt differs from the unique fixed receipt bound by its archived report".into(),
            });
        }
        let verification: VerificationEvidenceEnvelope =
            serde_json::from_slice(&fixed_verification).map_err(|error| ObserverError::State {
                path: root.join(&evidence_path),
                message: format!("fixed legacy verification receipt is invalid: {error}"),
            })?;
        if manifest["files"]["taskReportMarkdownDigest"].is_string() {
            let relative_markdown_path =
                format!(".ai/work-items/archive/{work_item_id}.task-report.md");
            let markdown_path = root.join(&relative_markdown_path);
            let markdown_bytes = fixed_files
                .get(&relative_markdown_path)
                .expect("fixed Markdown path is included");
            let canonical_markdown =
                task_outcome_markdown_legacy_for_runtime(&report, &verification.runtime_version)
                    .map_err(|message| ObserverError::State {
                        path: report_path.clone(),
                        message,
                    })?
                    .into_bytes();
            if canonical_markdown.as_slice() != markdown_bytes.as_slice() {
                return Err(task_outcome_projection_mismatch(
                    &markdown_path,
                    "Markdown",
                    "ai-cockpit.task-outcome-markdown/v1",
                    &canonical_markdown,
                    markdown_bytes,
                ));
            }
        }
        return Ok(Some(report));
    } else if manifest["files"]["taskReportMarkdownDigest"].is_string() {
        return Err(ObserverError::State {
            path: root.join(format!(
                ".ai/work-items/archive/{work_item_id}.task-report.md"
            )),
            message: "legacy Task Outcome Markdown has no bound canonical JSON source".into(),
        });
    }
    Ok(None)
}

pub(crate) fn captured_archive_file_bytes<'a>(
    captured: &'a CapturedArchiveProjection,
    path: &str,
) -> Option<&'a [u8]> {
    if path.ends_with(".archive.json") {
        Some(&captured.archive_manifest_bytes)
    } else if path.ends_with(".contract.json") {
        Some(&captured.contract_bytes)
    } else if path.ends_with(".summary.json") {
        Some(&captured.summary_bytes)
    } else if path.ends_with(".outcome.json") {
        Some(&captured.outcome_bytes)
    } else if path.ends_with(".events.jsonl") {
        captured.events_bytes.as_deref()
    } else if path.ends_with(".task-report.json") {
        captured.task_report_json_bytes.as_deref()
    } else if path.ends_with(".task-report.md") {
        captured.task_report_markdown_bytes.as_deref()
    } else {
        None
    }
}

pub(crate) struct LegacyArchiveVerificationBinding {
    pub(crate) evidence_digest: Digest,
    pub(crate) contract_digest: Digest,
}

pub(crate) fn read_legacy_archive_verification_binding(
    root: &Path,
    work_item_id: &str,
    evidence_path: &str,
    report: &TaskOutcomeReport,
    outcome: &serde_json::Value,
    summary: &serde_json::Value,
    expected_repository_id: &str,
) -> Result<LegacyArchiveVerificationBinding, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let evidence_digest: Digest = serde_json::from_value(outcome["evidenceDigest"].clone())
        .map_err(|error| ObserverError::State {
            path: outcome_path.clone(),
            message: format!(
                "fixed legacy Outcome has no valid verification evidence digest: {error}"
            ),
        })?;
    let contract_digest: Digest =
        serde_json::from_value(summary["preflightContractDigest"].clone()).map_err(|error| {
            ObserverError::State {
                path: summary_path.clone(),
                message: format!(
                    "fixed legacy Summary has no valid preflight Contract digest: {error}"
                ),
            }
        })?;
    let source_snapshot: Digest = serde_json::from_value(
        summary["preflightRepositorySnapshotDigest"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("fixed legacy Summary has no valid preflight source digest: {error}"),
    })?;
    let outcome_refs = outcome["evidenceRefs"].as_array();
    if outcome["workItemId"].as_str() != Some(work_item_id)
        || outcome["repositoryId"].as_str() != Some(expected_repository_id)
        || !outcome_refs.is_some_and(|refs| {
            refs.iter()
                .any(|reference| reference.as_str() == Some(evidence_path))
        })
        || summary["workItemId"].as_str() != Some(work_item_id)
        || summary["repositoryId"].as_str() != Some(expected_repository_id)
        || report.bindings.repository_snapshot_digest.as_ref() != Some(&source_snapshot)
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message: "fixed legacy Outcome/Summary identity or source binding does not match the archived report".into(),
        });
    }
    Ok(LegacyArchiveVerificationBinding {
        evidence_digest,
        contract_digest,
    })
}

pub(crate) fn fixed_legacy_verification_receipt(
    root: &Path,
    archive_revision: &str,
    work_item_id: &str,
    evidence_path: &str,
    report: &TaskOutcomeReport,
    binding: &LegacyArchiveVerificationBinding,
    expected_repository_id: &str,
) -> Result<Vec<u8>, ObserverError> {
    let path = root.join(evidence_path);
    let expected_snapshot = report.bindings.repository_snapshot_digest.as_ref();
    if report.bindings.repository_id != expected_repository_id
        || report.bindings.work_item_id != work_item_id
        || report.work_item_id != work_item_id
        || expected_snapshot.is_none()
        || !report
            .bindings
            .evidence_refs
            .iter()
            .any(|reference| reference == evidence_path)
    {
        return Err(ObserverError::State {
            path,
            message: "legacy Task Outcome report does not bind its fixed verification receipt and source snapshot".into(),
        });
    }
    if git_text(
        root,
        &["merge-base", "--is-ancestor", archive_revision, "HEAD"],
    )
    .is_none()
    {
        return Err(ObserverError::State {
            path,
            message: "legacy Task Outcome archive-introduction revision is not an ancestor of the current Git history".into(),
        });
    }
    let mut revisions = vec![archive_revision.to_owned()];
    if let Some(descendants) = git_text(
        root,
        &[
            "log",
            "--reverse",
            "--format=%H",
            &format!("{archive_revision}..HEAD"),
            "--",
            evidence_path,
        ],
    ) {
        revisions.extend(
            descendants
                .lines()
                .filter(|revision| !revision.is_empty())
                .map(str::to_owned),
        );
    }

    let mut candidates = Vec::<(String, Vec<u8>)>::new();
    for revision in revisions {
        let Ok(bytes) = git_revision_blob_bytes(root, &revision, evidence_path) else {
            continue;
        };
        if !legacy_verification_receipt_matches_report(
            &bytes,
            work_item_id,
            expected_repository_id,
            expected_snapshot.expect("checked above"),
            &binding.evidence_digest,
            &binding.contract_digest,
        ) {
            continue;
        }
        if !candidates
            .iter()
            .any(|(_, existing)| existing.as_slice() == bytes.as_slice())
        {
            candidates.push((revision, bytes));
        }
    }
    if candidates.len() != 1 {
        return Err(ObserverError::State {
            path,
            message: format!(
                "legacy Task Outcome report has {} fixed Git verification receipts matching its source identity; preserve the report and use a Runtime with a supported adapter",
                candidates.len()
            ),
        });
    }
    Ok(candidates.remove(0).1)
}

pub(crate) fn legacy_verification_receipt_matches_report(
    bytes: &[u8],
    work_item_id: &str,
    repository_id: &str,
    source_snapshot_digest: &Digest,
    evidence_digest: &Digest,
    contract_digest: &Digest,
) -> bool {
    if reject_duplicate_json_keys(bytes).is_err() {
        return false;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return false;
    };
    let Ok(evidence) = serde_json::from_value::<VerificationEvidenceEnvelope>(value.clone()) else {
        return false;
    };
    let Some(raw_receipt) = value.get("receipt") else {
        return false;
    };
    let Ok(receipt) =
        serde_json::from_value::<cockpit_verification::VerificationReceipt>(raw_receipt.clone())
    else {
        return false;
    };
    cockpit_protocol::digest_json(&value).ok().as_ref() == Some(evidence_digest)
        && evidence.contract_digest.as_ref() == Some(contract_digest)
        && evidence.protocol_version == 1
        && evidence.evidence_schema_version == 2
        && evidence.work_item_id == work_item_id
        && evidence.repository_id == repository_id
        && evidence.repository_snapshot_digest == *source_snapshot_digest
        && evidence.passed
        && !evidence.runtime_version.trim().is_empty()
        && matches!(
            evidence.capture_mode,
            VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture
        )
        && cockpit_protocol::digest_json(raw_receipt).ok().as_ref()
            == Some(&evidence.receipt_digest)
        && receipt.passed
        && receipt.work_item_id.as_deref() == Some(work_item_id)
        && receipt.repository_id.as_deref() == Some(repository_id)
        && receipt.runtime_version.as_deref() == Some(evidence.runtime_version.as_str())
        && receipt.runtime_digest.as_deref() == Some(evidence.runtime_digest.to_string().as_str())
}

pub(crate) fn git_revision_blob_bytes(
    root: &Path,
    revision: &str,
    repository_path: &str,
) -> Result<Vec<u8>, ObserverError> {
    let object = format!("{revision}:{repository_path}");
    let output = cockpit_git::observation_command()
        .arg("-C")
        .arg(root)
        .args(["show", "--no-ext-diff", "--no-textconv"])
        .arg(&object)
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.join(repository_path),
            source,
        })?;
    if !output.status.success() {
        return Err(ObserverError::State {
            path: root.join(repository_path),
            message: format!("fixed Git object {object} is unavailable"),
        });
    }
    Ok(output.stdout)
}

pub(crate) fn validate_historical_archive_manifest_binding(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    evidence_bytes: Option<&[u8]>,
    archived_contract_digest: &Digest,
    expected_repository_id: &str,
) -> Result<(), ObserverError> {
    let Some(historical) = manifest.get("historicalEvidence") else {
        if manifest.get("archiveRoute").is_some() {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/work-items/archive")
                    .join(format!("{work_item_id}.archive.json")),
                message: "historical archive route is missing its evidence binding".into(),
            });
        }
        return Ok(());
    };
    if historical.as_bool() == Some(true) {
        if manifest.get("archiveRoute").is_some() {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/work-items/archive")
                    .join(format!("{work_item_id}.archive.json")),
                message: "legacy historical marker cannot carry a compatibility route".into(),
            });
        }
        return Ok(());
    }
    if manifest["archiveRoute"] != serde_json::json!("historical_evidence_compatibility") {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
            message: "historical evidence binding has an unknown archive route".into(),
        });
    }
    let binding = historical.as_object().ok_or_else(|| ObserverError::State {
        path: root
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.archive.json")),
        message: "historical evidence binding must be an object".into(),
    })?;
    let expected_path = format!(".ai/evidence/{work_item_id}.verification.json");
    if binding.get("path").and_then(serde_json::Value::as_str) != Some(expected_path.as_str()) {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
            message: "historical evidence path is not bound to the Work Item".into(),
        });
    }
    let evidence_path = root.join(&expected_path);
    if !is_regular_non_symlink(&evidence_path)? {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "historical verification evidence must remain a regular file".into(),
        });
    }
    let evidence_bytes = evidence_bytes.ok_or_else(|| ObserverError::State {
        path: evidence_path.clone(),
        message: "historical verification evidence was not captured by archive verification".into(),
    })?;
    let actual_file_digest = Digest::sha256_bytes(evidence_bytes).to_string();
    if binding
        .get("fileDigest")
        .and_then(serde_json::Value::as_str)
        != Some(actual_file_digest.as_str())
    {
        return Err(ObserverError::State {
            path: evidence_path.clone(),
            message: "historical verification evidence file digest does not match manifest".into(),
        });
    }
    let evidence: VerificationEvidenceEnvelope =
        serde_json::from_slice(evidence_bytes).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!("historical verification evidence is invalid: {error}"),
        })?;
    let archived_contract_digest = archived_contract_digest.to_string();
    let envelope_matches = binding.get("schemaVersion") == Some(&serde_json::json!(1))
        && binding.get("evidenceSchemaVersion")
            == Some(&serde_json::json!(evidence.evidence_schema_version))
        && binding.get("protocolVersion") == Some(&serde_json::json!(evidence.protocol_version))
        && binding.get("workItemId") == Some(&serde_json::json!(work_item_id))
        && binding.get("repositoryId") == Some(&serde_json::json!(expected_repository_id))
        && binding.get("contractDigest") == Some(&serde_json::json!(archived_contract_digest))
        && binding.get("repositorySnapshotDigest")
            == Some(&serde_json::json!(evidence.repository_snapshot_digest))
        && binding.get("runtimeVersion") == Some(&serde_json::json!(evidence.runtime_version))
        && binding.get("runtimeDigest") == Some(&serde_json::json!(evidence.runtime_digest))
        && binding.get("receiptDigest") == Some(&serde_json::json!(evidence.receipt_digest));
    if !envelope_matches
        || evidence.protocol_version != 1
        || evidence.evidence_schema_version != 2
        || evidence.work_item_id != work_item_id
        || evidence.repository_id != expected_repository_id
        || !evidence.passed
        || matches!(
            evidence.capture_mode,
            VerificationCaptureMode::LegacyUntyped
        )
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "historical evidence binding does not match its typed receipt".into(),
        });
    }
    Ok(())
}

pub(crate) fn validate_recovery_archive_manifest_binding(
    root: &Path,
    work_item_id: &str,
    receipt: &RecoveryDecisionReceipt,
) -> Result<(), ObserverError> {
    let contract_amendment_revalidation =
        receipt.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation");
    if receipt.decision != "supersede" && !contract_amendment_revalidation {
        return Err(recovery_decision_error(
            root.join(".ai/decisions"),
            "archive_manifest_binding_invalid",
            "predecessorArchiveManifestDigest is only valid for supersede or contract amendment revalidation decisions",
        ));
    }
    let Some(expected) = receipt.predecessor_archive_manifest_digest.as_ref() else {
        return Ok(());
    };
    let path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    if !is_regular_non_symlink(&path)? {
        return Err(recovery_decision_error(
            path,
            "archive_manifest_binding_invalid",
            "predecessor archive manifest must be a regular non-symlink file",
        ));
    }
    let bytes = read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    if Digest::sha256_bytes(&bytes) != *expected {
        return Err(recovery_decision_error(
            path,
            "archive_manifest_digest_mismatch",
            "predecessor archive manifest bytes do not match the recovery binding",
        ));
    }
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        recovery_decision_error(
            path.clone(),
            "archive_manifest_binding_invalid",
            format!("predecessor archive manifest is not valid JSON: {error}"),
        )
    })?;
    if manifest["workItemId"] != serde_json::Value::String(work_item_id.into())
        || !matches!(manifest["state"].as_str(), Some("archived" | "superseded"))
    {
        return Err(recovery_decision_error(
            path,
            "archive_manifest_binding_invalid",
            "predecessor archive manifest identity or state is invalid",
        ));
    }
    Ok(())
}

pub(crate) fn verify_historical_supersede_manifest_with_report(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    receipt: &RecoveryDecisionReceipt,
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    validate_recovery_archive_manifest_binding(root, work_item_id, receipt)?;
    verify_archive_manifest_with_report_options(root, work_item_id, manifest, Some(receipt))
}

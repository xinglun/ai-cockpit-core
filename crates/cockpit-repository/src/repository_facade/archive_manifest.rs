use super::*;

pub(crate) fn verify_archive_manifest(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
) -> Result<(), ObserverError> {
    verify_archive_manifest_with_options(root, work_item_id, manifest, None).map(|_| ())
}

pub(crate) fn verify_archive_manifest_with_options(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
) -> Result<Option<QuarantinedArchiveArtifact>, ObserverError> {
    verify_archive_manifest_with_report_options(root, work_item_id, manifest, supersede_receipt)
        .map(|verified| verified.markdown_digest_mismatch)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuarantinedArchiveArtifact {
    pub(crate) artifact: String,
    pub(crate) expected_digest: Digest,
    pub(crate) actual_digest: Digest,
}

pub(crate) fn supersede_receipt_binds_manifest_bytes(
    receipt: &RecoveryDecisionReceipt,
    work_item_id: &str,
    repository_id: &str,
    manifest_bytes: &[u8],
) -> bool {
    receipt.schema_version == 1
        && receipt.decision_id == "work-item-recovery"
        && receipt.decision == "supersede"
        && receipt.work_item_id == work_item_id
        && receipt.predecessor_work_item_id == work_item_id
        && receipt.repository_id == repository_id
        && receipt
            .successor_work_item_id
            .as_deref()
            .is_some_and(|successor| !successor.trim().is_empty() && successor != work_item_id)
        && receipt.predecessor_archive_manifest_digest.as_ref()
            == Some(&Digest::sha256_bytes(manifest_bytes))
}

pub(crate) struct VerifiedArchiveArtifacts {
    pub(crate) archived_scope: Vec<String>,
    pub(crate) archived_out_of_scope: Vec<String>,
    pub(crate) markdown_digest_mismatch: Option<QuarantinedArchiveArtifact>,
    pub(crate) task_outcome_report: Option<TaskOutcomeReport>,
    pub(crate) finish_bound_usage: Option<cockpit_protocol::UsageSummary>,
    pub(crate) archived_summary: serde_json::Value,
    pub(crate) archived_outcome: serde_json::Value,
    pub(crate) archived_contract_digest: Digest,
    pub(crate) archived_events_bytes: Option<Vec<u8>>,
    pub(crate) verification_evidence_bytes: Option<Vec<u8>>,
    pub(crate) archive_manifest_digest: Digest,
    pub(crate) archive_manifest: serde_json::Value,
}

#[derive(Clone, Debug)]
pub(crate) enum ArchiveTaskOutcomeValidationContext {
    OrdinaryRead,
    KnowledgeRead,
    InitialContractAmendmentRevalidation {
        predecessor_contract_digest: Digest,
        current_contract_digest: Digest,
        verification_evidence_digest: Digest,
    },
}

pub(crate) struct CapturedArchiveProjection {
    pub(crate) archive_manifest_bytes: Vec<u8>,
    pub(crate) repository_id: String,
    pub(crate) contract_bytes: Vec<u8>,
    pub(crate) summary_bytes: Vec<u8>,
    pub(crate) outcome_bytes: Vec<u8>,
    pub(crate) events_bytes: Option<Vec<u8>>,
    pub(crate) contract: CanonicalContractDocument,
    pub(crate) summary: serde_json::Value,
    pub(crate) outcome: serde_json::Value,
    pub(crate) events: Vec<TaskOutcomeEvent>,
    pub(crate) task_report_json_bytes: Option<Vec<u8>>,
    pub(crate) task_report_markdown_bytes: Option<Vec<u8>>,
    pub(crate) verification_evidence_bytes: Option<Vec<u8>>,
}

pub(crate) fn verify_archive_manifest_with_report_options(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    let mut no_op = || {};
    verify_archive_manifest_with_report_options_and_hook(
        root,
        work_item_id,
        manifest,
        supersede_receipt,
        &mut no_op,
    )
}

pub(crate) fn verify_archive_manifest_with_report_options_and_hook(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    verify_archive_manifest_with_context_and_hook(
        root,
        work_item_id,
        manifest,
        supersede_receipt,
        ArchiveTaskOutcomeValidationContext::OrdinaryRead,
        after_outer_digest_checks,
    )
}

pub(crate) fn verify_archive_manifest_for_contract_amendment_revalidation(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    predecessor_contract_digest: Digest,
    current_contract_digest: Digest,
    verification_evidence_digest: Digest,
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    let mut no_op = || {};
    verify_archive_manifest_with_context_and_hook(
        root,
        work_item_id,
        manifest,
        None,
        ArchiveTaskOutcomeValidationContext::InitialContractAmendmentRevalidation {
            predecessor_contract_digest,
            current_contract_digest,
            verification_evidence_digest,
        },
        &mut no_op,
    )
}

pub(crate) fn verify_archive_manifest_with_context_and_hook(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
    validation_context: ArchiveTaskOutcomeValidationContext,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    verify_archive_manifest_with_reader(
        root,
        work_item_id,
        manifest,
        supersede_receipt,
        validation_context,
        after_outer_digest_checks,
        &|path| {
            read_governance_bytes(path).map_err(|source| ObserverError::Read {
                path: path.into(),
                source,
            })
        },
    )
}

pub(crate) fn verify_archive_manifest_with_reader(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
    validation_context: ArchiveTaskOutcomeValidationContext,
    after_outer_digest_checks: &mut dyn FnMut(),
    read: &dyn Fn(&Path) -> Result<Vec<u8>, ObserverError>,
) -> Result<VerifiedArchiveArtifacts, ObserverError> {
    if manifest["workItemId"] != serde_json::Value::String(work_item_id.into())
        || !matches!(
            manifest["state"].as_str(),
            Some("archived" | "superseded" | "retired" | "replaced")
        )
    {
        return Err(ObserverError::State {
            path: root
                .join(".ai/work-items/archive")
                .join(format!("{work_item_id}.archive.json")),
            message: "archive manifest identity or state is invalid".into(),
        });
    }
    let archive = root.join(".ai/work-items/archive");
    let archive_manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    if !is_regular_non_symlink(&archive_manifest_path)? {
        return Err(ObserverError::State {
            path: archive_manifest_path,
            message: "archive manifest must be a regular non-symlink file".into(),
        });
    }
    let archive_manifest_bytes = read(&archive_manifest_path)?;
    let captured_manifest: serde_json::Value = serde_json::from_slice(&archive_manifest_bytes)
        .map_err(|error| ObserverError::State {
            path: archive_manifest_path.clone(),
            message: format!("archive manifest JSON is invalid: {error}"),
        })?;
    if &captured_manifest != manifest {
        return Err(ObserverError::State {
            path: archive_manifest_path,
            message: "archive manifest changed after it was read for Outcome projection".into(),
        });
    }
    if let Some(receipt) = supersede_receipt
        && !supersede_receipt_binds_manifest_bytes(
            receipt,
            work_item_id,
            &repository_id(root).to_string(),
            &archive_manifest_bytes,
        )
    {
        return Err(ObserverError::State {
            path: archive_manifest_path.clone(),
            message:
                "supersede quarantine receipt does not bind the captured archive manifest bytes"
                    .into(),
        });
    }
    let mut captured_files = BTreeMap::<String, Vec<u8>>::new();
    let expected_repository_id = repository_id(root).to_string();
    for name in ["contract", "summary", "outcome"] {
        let path = archive.join(format!("{work_item_id}.{name}.json"));
        if !is_regular_non_symlink(&path)? {
            return Err(ObserverError::State {
                path,
                message: format!("archived {name} must be a regular non-symlink file"),
            });
        }
        let bytes = read(&path)?;
        let expected = manifest["files"][format!("{name}Digest")]
            .as_str()
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: format!("archive manifest is missing {name} digest"),
            })?;
        let actual = Digest::sha256_bytes(&bytes).to_string();
        if actual != expected {
            return Err(ObserverError::State {
                path,
                message: format!("archived {name} digest does not match manifest"),
            });
        }
        captured_files.insert(name.to_owned(), bytes);
    }
    if !matches!(
        manifest["state"].as_str(),
        Some("superseded" | "retired" | "replaced")
    ) {
        let archived_outcome: serde_json::Value = serde_json::from_slice(
            captured_files
                .get("outcome")
                .expect("mandatory archived Outcome bytes were captured"),
        )
        .map_err(|error| ObserverError::State {
            path: archive.join(format!("{work_item_id}.outcome.json")),
            message: format!("archived Outcome JSON is invalid: {error}"),
        })?;
        for name in ["taskReport", "taskReportMarkdown"] {
            let manifest_digest = manifest["files"][format!("{name}Digest")].as_str();
            let outcome_key = match name {
                "taskReport" => "taskReportDigest",
                _ => "taskReportMarkdownDigest",
            };
            let outcome_digest = archived_outcome
                .get(outcome_key)
                .and_then(|value| value.as_str());
            if manifest_digest != outcome_digest {
                return Err(ObserverError::State {
                    path: archive.join(format!("{work_item_id}.outcome.json")),
                    message: format!("archived outcome and manifest {name} digests are not bound"),
                });
            }
        }
    }
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let summary: serde_json::Value = serde_json::from_slice(
        captured_files
            .get("summary")
            .expect("mandatory archived Summary bytes were captured"),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("archived Summary JSON is invalid: {error}"),
    })?;
    let finish_bound_policy = summary["taskOutcomeProjectionPolicy"]["schemaVersion"]
        == cockpit_protocol::TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION;
    let mut non_finish_bound_usage = None;
    for (name, suffix) in [
        ("events", "events.jsonl"),
        ("approach", "approach.json"),
        ("intelligence", "intelligence.json"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        if !manifest["files"][format!("{name}Digest")].is_string() {
            continue;
        }
        let path = archive.join(format!("{work_item_id}.{suffix}"));
        if !optional_regular_artifact(&path, "archived manifest file")? {
            return Err(ObserverError::State {
                path,
                message: format!("archived {name} is missing"),
            });
        }
        let bytes = read(&path)?;
        captured_files.insert(name.to_owned(), bytes.clone());
        let expected = manifest["files"][format!("{name}Digest")]
            .as_str()
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: format!("archive manifest has an invalid {name} digest"),
            })?;
        if Digest::sha256_bytes(&bytes).to_string() != expected {
            if supersede_receipt.is_some() && name == "taskReportMarkdown" {
                continue;
            }
            return Err(ObserverError::State {
                path: path.clone(),
                message: format!("archived {name} digest does not match manifest"),
            });
        }
        if name == "events" {
            validate_task_outcome_events_bytes(
                &path,
                &bytes,
                &expected_repository_id,
                work_item_id,
            )?;
        } else if name == "taskReport" {
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            let report: TaskOutcomeReport =
                serde_json::from_value(value).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: format!("archived Task Outcome report is invalid: {error}"),
                })?;
            if report.bindings.repository_id != expected_repository_id
                || report.bindings.work_item_id != work_item_id
                || report.work_item_id != work_item_id
            {
                return Err(ObserverError::State {
                    path,
                    message: "archived Task Outcome report identity does not match repository or Work Item".into(),
                });
            }
            if !finish_bound_policy {
                non_finish_bound_usage = report.usage;
            }
        } else if name == "intelligence" {
            let value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                })?;
            let intelligence: WorkItemIntelligence =
                serde_json::from_value(value).map_err(|error| ObserverError::State {
                    path: path.clone(),
                    message: format!("archived Work Item intelligence is invalid: {error}"),
                })?;
            if intelligence.repository_id != expected_repository_id
                || intelligence.work_item_id != work_item_id
            {
                return Err(ObserverError::State {
                    path,
                    message: "archived Work Item intelligence identity does not match repository or Work Item".into(),
                });
            }
        }
    }
    if let Some(historical) = manifest.get("historicalArtifacts") {
        let entries = historical.as_array().ok_or_else(|| ObserverError::State {
            path: archive.join(format!("{work_item_id}.archive.json")),
            message: "archive historicalArtifacts must be an array".into(),
        })?;
        let expected_prefix = format!(".ai/work-items/archive/{work_item_id}.");
        let mut paths = BTreeSet::new();
        for entry in entries {
            let path_value = entry
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| ObserverError::State {
                    path: archive.join(format!("{work_item_id}.archive.json")),
                    message: "archive historical artifact path is missing".into(),
                })?;
            let digest = entry
                .get("digest")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| ObserverError::State {
                    path: archive.join(format!("{work_item_id}.archive.json")),
                    message: "archive historical artifact digest is missing".into(),
                })?;
            if !path_value.starts_with(&expected_prefix)
                || path_value.contains("..")
                || path_value.contains('\\')
                || !paths.insert(path_value.to_owned())
            {
                return Err(ObserverError::State {
                    path: archive.join(format!("{work_item_id}.archive.json")),
                    message: "archive historical artifact path is unsafe or duplicated".into(),
                });
            }
            let relative = path_value.strip_prefix("./").unwrap_or(path_value);
            let path = root.join(relative);
            if !optional_regular_artifact(&path, "archived historical Work Item artifact")? {
                return Err(ObserverError::State {
                    path,
                    message: "archive historical artifact is missing".into(),
                });
            }
            let bytes = if let Some(bytes) =
                captured_files.get(path_value.strip_prefix("./").unwrap_or(path_value))
            {
                bytes.clone()
            } else {
                read(&path)?
            };
            let actual = Digest::sha256_bytes(&bytes);
            if actual.to_string() != digest {
                return Err(ObserverError::State {
                    path,
                    message: "archive historical artifact digest does not match manifest".into(),
                });
            }
        }
    }
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let contract = parse_contract_document(
        captured_files
            .get("contract")
            .expect("mandatory archived Contract bytes were captured"),
        &contract_path,
    )?;
    let outcome: serde_json::Value = serde_json::from_slice(
        captured_files
            .get("outcome")
            .expect("mandatory archived Outcome bytes were captured"),
    )
    .map_err(|error| ObserverError::State {
        path: outcome_path,
        message: format!("archived Outcome JSON is invalid: {error}"),
    })?;
    let event_bytes = captured_files.get("events");
    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
    let events = event_bytes
        .map(|bytes| {
            validate_task_outcome_events_bytes(
                &events_path,
                bytes,
                &contract.contract.repository_id,
                work_item_id,
            )
        })
        .transpose()?
        .unwrap_or_default();
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let verification_evidence_bytes =
        if optional_regular_artifact(&evidence_path, "archived verification evidence")? {
            Some(read(&evidence_path)?)
        } else {
            None
        };
    let projection = CapturedArchiveProjection {
        archive_manifest_bytes,
        repository_id: expected_repository_id,
        contract_bytes: captured_files
            .get("contract")
            .expect("mandatory archived Contract bytes were captured")
            .clone(),
        summary_bytes: captured_files
            .get("summary")
            .expect("mandatory archived Summary bytes were captured")
            .clone(),
        outcome_bytes: captured_files
            .get("outcome")
            .expect("mandatory archived Outcome bytes were captured")
            .clone(),
        events_bytes: event_bytes.cloned(),
        contract,
        summary,
        outcome,
        events,
        task_report_json_bytes: captured_files.get("taskReport").cloned(),
        task_report_markdown_bytes: captured_files.get("taskReportMarkdown").cloned(),
        verification_evidence_bytes,
    };
    validate_historical_archive_manifest_binding(
        root,
        work_item_id,
        manifest,
        projection.verification_evidence_bytes.as_deref(),
        &projection.contract.digest,
        &projection.repository_id,
    )?;
    after_outer_digest_checks();
    let task_outcome_report = validate_archived_task_outcome_projection_binding(
        root,
        work_item_id,
        manifest,
        &projection,
        supersede_receipt,
        &validation_context,
    )?;
    if let Some(snapshot) = non_finish_bound_usage.as_ref() {
        let bound = task_outcome_report
            .as_ref()
            .and_then(|report| report.usage.as_ref())
            == Some(snapshot);
        if close_usage_rule::must_validate_live_archive_usage!(
            bound,
            finish_advisory_usage_is_empty(
                snapshot,
                &projection.summary,
                &projection.outcome,
                work_item_id,
                false,
            )
        ) {
            usage::validate_frozen_usage_snapshot(root, snapshot)?;
        }
    }
    let finish_bound_usage = if finish_bound_policy {
        let snapshot = task_outcome_report
            .as_ref()
            .and_then(|report| report.usage.as_ref())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "finish-bound usage policy requires a verified finish snapshot".into(),
            })?;
        if !finish_advisory_usage_is_empty(
            snapshot,
            &projection.summary,
            &projection.outcome,
            work_item_id,
            true,
        ) {
            usage::validate_frozen_usage_snapshot(root, snapshot)?;
        }
        Some(snapshot.clone())
    } else {
        None
    };
    let mismatched_report = if supersede_receipt.is_some() {
        let expected = manifest["files"]["taskReportMarkdownDigest"].as_str();
        expected
            .zip(projection.task_report_markdown_bytes.as_deref())
            .and_then(|(expected, bytes)| {
                let actual_digest = Digest::sha256_bytes(bytes);
                (actual_digest.to_string() != expected)
                    .then(|| {
                        expected.parse::<Digest>().ok().map(|expected_digest| {
                            QuarantinedArchiveArtifact {
                                artifact: "taskReportMarkdown".to_owned(),
                                expected_digest,
                                actual_digest,
                            }
                        })
                    })
                    .flatten()
            })
    } else {
        None
    };
    let archive_manifest_digest = Digest::sha256_bytes(&projection.archive_manifest_bytes);
    Ok(VerifiedArchiveArtifacts {
        archived_scope: projection.contract.contract.scope,
        archived_out_of_scope: projection.contract.contract.out_of_scope,
        markdown_digest_mismatch: mismatched_report,
        task_outcome_report,
        finish_bound_usage,
        archived_summary: projection.summary,
        archived_outcome: projection.outcome,
        archived_contract_digest: projection.contract.digest,
        archived_events_bytes: projection.events_bytes,
        verification_evidence_bytes: projection.verification_evidence_bytes,
        archive_manifest_digest,
        archive_manifest: manifest.clone(),
    })
}

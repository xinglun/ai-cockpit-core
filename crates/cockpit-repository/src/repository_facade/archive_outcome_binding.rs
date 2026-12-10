use super::*;

pub(crate) fn validate_archived_task_outcome_projection_binding(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    captured: &CapturedArchiveProjection,
    supersede_receipt: Option<&RecoveryDecisionReceipt>,
    validation_context: &ArchiveTaskOutcomeValidationContext,
) -> Result<Option<TaskOutcomeReport>, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let summary_path = archive.join(format!("{work_item_id}.summary.json"));
    let outcome_path = archive.join(format!("{work_item_id}.outcome.json"));
    let summary = &captured.summary;
    validate_task_outcome_projection_predecessors(summary, &summary_path)?;
    let events_path = archive.join(format!("{work_item_id}.events.jsonl"));
    let events = &captured.events;
    let outcome = &captured.outcome;
    let policy_value = &summary["taskOutcomeProjectionPolicy"];
    if policy_value.is_null() {
        let explicit_unfinished_supersede = manifest["state"] == "superseded"
            && manifest["historicalEvidence"] == true
            && manifest["supersededBy"].is_string()
            && manifest["supersessionDecisionPath"].is_string();
        let has_finish_binding = summary
            .get("lifecycleFacts")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|facts| facts.contains_key("taskOutcomeProjectionFinishBinding"));
        let has_event_binding = events
            .iter()
            .any(|event| event.projection_binding.is_some());
        if (has_finish_binding || has_event_binding) && !explicit_unfinished_supersede {
            return Err(ObserverError::State {
                path: summary_path,
                message: "Task Outcome projection policy was removed or downgraded while a finish binding remains".into(),
            });
        }
        if explicit_unfinished_supersede {
            validate_unfinished_superseded_archive(root, work_item_id, manifest, captured)?;
            return Ok(None);
        }
        if manifest["archiveRoute"] == "historical_evidence_compatibility"
            && manifest["historicalEvidence"].is_object()
        {
            return Ok(None);
        }
        if matches!(
            validation_context,
            ArchiveTaskOutcomeValidationContext::KnowledgeRead
        ) {
            return Err(ObserverError::State {
                path: summary_path,
                message:
                    "archive requires a historical Git walk outside the Knowledge query budget"
                        .into(),
            });
        }
        return validate_legacy_archive_git_anchor(root, work_item_id, manifest, captured);
    }
    let policy: cockpit_protocol::TaskOutcomeProjectionPolicy =
        serde_json::from_value(policy_value.clone()).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: format!("archived Task Outcome projection policy is invalid: {error}"),
        })?;
    let binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding = serde_json::from_value(
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("archived Task Outcome finish binding is missing or invalid: {error}"),
    })?;
    let contract = &captured.contract.contract;
    let contract_hash = &captured.contract.digest;
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence_bytes = captured
        .verification_evidence_bytes
        .as_deref()
        .ok_or_else(|| ObserverError::State {
            path: evidence_path.clone(),
            message:
                "current-format archived Task Outcome requires its original verification receipt"
                    .into(),
        })?;
    let evidence: serde_json::Value =
        serde_json::from_slice(evidence_bytes).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!("current-format archived verification receipt is invalid: {error}"),
        })?;
    let evidence_envelope: VerificationEvidenceEnvelope = serde_json::from_value(evidence.clone())
        .map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!(
                "current-format archived verification receipt schema is invalid: {error}"
            ),
        })?;
    validate_task_outcome_projection_policy(
        &policy,
        &contract.repository_id,
        work_item_id,
        &policy.contract_digest,
        &policy.source_snapshot_digest,
    )
    .map_err(|message| ObserverError::State {
        path: summary_path.clone(),
        message,
    })?;
    require_outcome_usage_policy(&policy, contract, &summary_path)?;
    if summary["checkpointRepositorySnapshotDigest"] != policy.source_snapshot_digest.to_string()
        || summary["preflightRepositorySnapshotDigest"] != policy.source_snapshot_digest.to_string()
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "archived Task Outcome projection policy source snapshot differs from its fixed lifecycle facts".into(),
        });
    }
    let evidence_digest =
        cockpit_protocol::digest_json(&evidence).map_err(|error| ObserverError::State {
            path: evidence_path.clone(),
            message: format!(
                "current-format archived verification receipt digest is invalid: {error}"
            ),
        })?;
    let captured_receipt_matches = match evidence_envelope.capture_mode {
        VerificationCaptureMode::DigestOnly => evidence_envelope.receipt.is_none(),
        VerificationCaptureMode::FullCapture | VerificationCaptureMode::RedactedCapture => {
            evidence_envelope.receipt.as_ref().is_some_and(|receipt| {
                cockpit_protocol::digest_json(receipt).ok().as_ref()
                    == Some(&evidence_envelope.receipt_digest)
            })
        }
        VerificationCaptureMode::LegacyUntyped => {
            evidence_envelope.receipt.as_ref().is_some_and(|receipt| {
                cockpit_protocol::digest_json(receipt).ok().as_ref()
                    == Some(&evidence_envelope.receipt_digest)
            })
        }
    };
    if evidence_envelope.protocol_version != 1
        || evidence_envelope.evidence_schema_version != 2
        || !evidence_envelope.passed
        || evidence_envelope.work_item_id != work_item_id
        || evidence_envelope.repository_id != contract.repository_id
        || evidence_envelope.contract_digest.as_ref() != Some(&policy.contract_digest)
        || evidence_envelope.repository_snapshot_digest != policy.source_snapshot_digest
        || evidence_envelope.runtime_version != policy.producer_runtime_version
        || evidence_envelope.runtime_digest != policy.producer_runtime_digest
        || !captured_receipt_matches
        || outcome["evidenceDigest"] != evidence_digest.to_string()
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "archived Task Outcome projection policy differs from its fixed historical verification evidence or Outcome digest".into(),
        });
    }
    if policy.contract_digest != *contract_hash {
        let evidence_file_digest = Digest::sha256_bytes(evidence_bytes);
        let exact_initial_revalidation_context = match validation_context {
            ArchiveTaskOutcomeValidationContext::OrdinaryRead
            | ArchiveTaskOutcomeValidationContext::KnowledgeRead => false,
            ArchiveTaskOutcomeValidationContext::InitialContractAmendmentRevalidation {
                predecessor_contract_digest,
                current_contract_digest,
                verification_evidence_digest,
            } => {
                predecessor_contract_digest == &policy.contract_digest
                    && current_contract_digest == contract_hash
                    && verification_evidence_digest == &evidence_file_digest
            }
        };
        let recovery = load_recovery_decision(root, work_item_id, None)?;
        if let Some(recovery) = recovery {
            if !archived_outcome_revalidation_receipt_matches(
                &recovery,
                work_item_id,
                &contract.repository_id,
                &policy.contract_digest,
                contract_hash,
                &evidence_file_digest,
            ) {
                return Err(ObserverError::State {
                    path: root
                        .join(".ai/decisions")
                        .join(format!("{work_item_id}.recovery.json")),
                    message: "archived Task Outcome policy does not match the validated Contract amendment predecessor chain".into(),
                });
            }
        } else if !exact_initial_revalidation_context {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/decisions")
                    .join(format!("{work_item_id}.recovery.json")),
                message: "archived Task Outcome Contract differs from its fixed policy without an exact validated revalidation chain".into(),
            });
        }
    }
    let policy_digest =
        cockpit_protocol::digest_json(&policy).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    let report_json_digest = manifest["files"]["taskReportDigest"]
        .as_str()
        .and_then(|value| value.parse::<Digest>().ok());
    let report_markdown_digest = manifest["files"]["taskReportMarkdownDigest"]
        .as_str()
        .and_then(|value| value.parse::<Digest>().ok());
    if binding.schema_version != 1
        || binding.projection_policy_digest != policy_digest
        || report_json_digest.as_ref() != Some(&binding.task_report_json_digest)
        || report_markdown_digest.as_ref() != Some(&binding.task_report_markdown_digest)
        || outcome["taskReportDigest"] != binding.task_report_json_digest.to_string()
        || outcome["taskReportMarkdownDigest"] != binding.task_report_markdown_digest.to_string()
    {
        return Err(ObserverError::State {
            path: outcome_path,
            message:
                "archived Task Outcome policy, finish, Outcome, and manifest digests do not agree"
                    .into(),
        });
    }
    let completed = events
        .iter()
        .rev()
        .find(|event| event.event_type == "completed")
        .ok_or_else(|| ObserverError::State {
            path: events_path.clone(),
            message: "current-format archived Task Outcome has no completion event".into(),
        })?;
    if completed.projection_binding.as_ref() != Some(&binding) {
        return Err(ObserverError::State {
            path: events_path,
            message: "archived completion event does not repeat the finish projection binding"
                .into(),
        });
    }
    let report_path = archive.join(format!("{work_item_id}.task-report.json"));
    let report_bytes =
        captured
            .task_report_json_bytes
            .as_deref()
            .ok_or_else(|| ObserverError::State {
                path: report_path.clone(),
                message: "current-format archived Task Outcome JSON is missing".into(),
            })?;
    if Digest::sha256_bytes(report_bytes) != binding.task_report_json_digest {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message: "archived Task Outcome JSON bytes differ from the fixed finish binding".into(),
        });
    }
    let report_value: serde_json::Value =
        serde_json::from_slice(report_bytes).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("archived Task Outcome JSON is invalid: {error}"),
        })?;
    let report: TaskOutcomeReport =
        serde_json::from_value(report_value.clone()).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("archived Task Outcome JSON schema is unsupported: {error}"),
        })?;
    let outcome_report: TaskOutcomeReport =
        serde_json::from_value(outcome["taskOutcomeReport"].clone()).map_err(|error| {
            ObserverError::State {
                path: outcome_path.clone(),
                message: format!("archived Outcome Task Outcome copy is invalid: {error}"),
            }
        })?;
    if outcome_report != report {
        return Err(ObserverError::State {
            path: report_path.clone(),
            message:
                "archived Task Outcome JSON differs from the frozen report embedded in Outcome"
                    .into(),
        });
    }
    if report.format != policy.json_format
        || report.schema_version != policy.json_schema_version
        || report.work_item_id != policy.work_item_id
        || report.bindings.repository_id != policy.repository_id
        || report.bindings.work_item_id != policy.work_item_id
        || report.bindings.repository_snapshot_digest.as_ref()
            != Some(&policy.source_snapshot_digest)
    {
        return Err(ObserverError::State {
            path: report_path,
            message: "archived Task Outcome JSON format, schema, or identity differs from its fixed projection policy".into(),
        });
    }
    let canonical_json =
        serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: error.to_string(),
        })?;
    if canonical_json != report_bytes {
        return Err(task_outcome_projection_mismatch(
            &report_path,
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            &canonical_json,
            report_bytes,
        ));
    }
    let markdown_path = archive.join(format!("{work_item_id}.task-report.md"));
    let markdown_bytes = captured
        .task_report_markdown_bytes
        .as_deref()
        .ok_or_else(|| ObserverError::State {
            path: markdown_path.clone(),
            message: "current-format archived Task Outcome Markdown is missing".into(),
        })?;
    let actual_markdown_digest = Digest::sha256_bytes(markdown_bytes);
    let markdown_differs_from_finish =
        actual_markdown_digest != binding.task_report_markdown_digest;
    if markdown_differs_from_finish
        && !supersede_receipt.is_some_and(|receipt| {
            supersede_receipt_binds_manifest_bytes(
                receipt,
                work_item_id,
                &captured.repository_id,
                &captured.archive_manifest_bytes,
            )
        })
    {
        return Err(ObserverError::State {
            path: markdown_path.clone(),
            message: "archived Task Outcome Markdown bytes differ from the fixed finish binding"
                .into(),
        });
    }
    if !markdown_differs_from_finish {
        let canonical_markdown = task_outcome_markdown(&report).into_bytes();
        if canonical_markdown != markdown_bytes {
            return Err(task_outcome_projection_mismatch(
                &markdown_path,
                "Markdown",
                &format!(
                    "{}/v{}",
                    policy.markdown_renderer, policy.markdown_renderer_version
                ),
                &canonical_markdown,
                markdown_bytes,
            ));
        }
    }
    Ok(Some(report))
}

pub(crate) fn validate_unfinished_superseded_archive(
    root: &Path,
    work_item_id: &str,
    manifest: &serde_json::Value,
    captured: &CapturedArchiveProjection,
) -> Result<(), ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
    let successor_id = manifest["supersededBy"].as_str().unwrap_or_default();
    if successor_id.trim().is_empty()
        || successor_id == work_item_id
        || manifest["state"] != "superseded"
        || manifest["historicalEvidence"] != true
        || captured.summary["workItemId"] != work_item_id
        || captured.outcome["workItemId"] != work_item_id
        || captured.outcome["state"] != "blocked"
        || captured.outcome["verification"]["status"] == "verified"
        || captured.outcome.get("taskOutcomeReport").is_some()
        || manifest["files"]["taskReportDigest"].is_string()
        || manifest["files"]["taskReportMarkdownDigest"].is_string()
        || captured.task_report_json_bytes.is_some()
        || captured.task_report_markdown_bytes.is_some()
        || captured
            .summary
            .get("lifecycleFacts")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|facts| facts.contains_key("taskOutcomeProjectionFinishBinding"))
    {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "unfinished superseded archive contains completed, missing, or unsupported projection facts".into(),
        });
    }
    let events = &captured.events;
    let predecessor_bindings =
        captured.summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| {
                serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPredecessor>(
                    value.clone(),
                )
                .ok()
                .and_then(|predecessor| predecessor.finish_binding)
            })
            .collect::<Vec<_>>();
    for event in events
        .iter()
        .filter(|event| event.event_type == "completed" || event.projection_binding.is_some())
    {
        if event
            .projection_binding
            .as_ref()
            .is_none_or(|binding| !predecessor_bindings.contains(binding))
        {
            return Err(ObserverError::State {
                path: archive.join(format!("{work_item_id}.events.jsonl")),
                message: "unfinished superseded archive has a completion event without a validated preserved predecessor".into(),
            });
        }
    }
    if captured.contract.contract.repository_id != captured.repository_id
        || captured.contract.contract.work_item_id != work_item_id
        || captured.summary["repositoryId"] != captured.repository_id
    {
        return Err(ObserverError::State {
            path: archive.join(format!("{work_item_id}.contract.json")),
            message: "unfinished superseded archive identity differs from its repository".into(),
        });
    }
    let selected_path = manifest["supersessionDecisionPath"]
        .as_str()
        .ok_or_else(|| ObserverError::State {
            path: manifest_path.clone(),
            message: "unfinished superseded archive has no recovery decision path".into(),
        })?;
    let selected_relative = Path::new(selected_path);
    let selected_name = selected_relative
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let canonical = format!("{work_item_id}.recovery.json");
    let versioned_prefix = format!("{work_item_id}.recovery.");
    if selected_relative.parent() != Some(Path::new(".ai/decisions"))
        || selected_relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
        || (selected_name != canonical
            && !(selected_name.starts_with(&versioned_prefix) && selected_name.ends_with(".json")))
    {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "unfinished superseded archive recovery path is unsafe or foreign".into(),
        });
    }
    let recovery_path = root.join(selected_relative);
    if !is_regular_non_symlink(&recovery_path)? {
        return Err(ObserverError::State {
            path: recovery_path,
            message: "unfinished superseded archive recovery receipt is missing or not regular"
                .into(),
        });
    }
    let recovery_bytes =
        read_governance_bytes(&recovery_path).map_err(|source| ObserverError::Read {
            path: recovery_path.clone(),
            source,
        })?;
    reject_duplicate_json_keys(&recovery_bytes).map_err(|message| ObserverError::State {
        path: recovery_path.clone(),
        message: format!("unfinished superseded recovery JSON is invalid: {message}"),
    })?;
    let recovery_value: serde_json::Value =
        serde_json::from_slice(&recovery_bytes).map_err(|error| ObserverError::State {
            path: recovery_path.clone(),
            message: format!("unfinished superseded recovery JSON is invalid: {error}"),
        })?;
    if selected_name != canonical {
        let digest = cockpit_protocol::digest_json(&recovery_value).map_err(|error| {
            ObserverError::State {
                path: recovery_path.clone(),
                message: error.to_string(),
            }
        })?;
        let expected_name = format!(
            "{versioned_prefix}{}.json",
            digest.to_string().trim_start_matches("sha256:")
        );
        if selected_name != expected_name {
            return Err(ObserverError::State {
                path: recovery_path,
                message:
                    "unfinished superseded recovery filename does not match its content digest"
                        .into(),
            });
        }
    }
    let recovery: RecoveryDecisionReceipt =
        serde_json::from_value(recovery_value).map_err(|error| ObserverError::State {
            path: recovery_path.clone(),
            message: format!("unfinished superseded recovery schema is invalid: {error}"),
        })?;
    let outcome_digest =
        cockpit_protocol::digest_json(&captured.outcome).map_err(|error| ObserverError::State {
            path: archive.join(format!("{work_item_id}.outcome.json")),
            message: error.to_string(),
        })?;
    let summary_digest =
        cockpit_protocol::digest_json(&captured.summary).map_err(|error| ObserverError::State {
            path: archive.join(format!("{work_item_id}.summary.json")),
            message: error.to_string(),
        })?;
    let event_digest = captured.events_bytes.as_deref().map(Digest::sha256_bytes);
    if recovery.schema_version != 1
        || recovery.decision_id != "work-item-recovery"
        || recovery.decision != "supersede"
        || recovery.work_item_id != work_item_id
        || recovery.predecessor_work_item_id != work_item_id
        || recovery.repository_id != captured.repository_id
        || recovery.successor_work_item_id.as_deref() != Some(successor_id)
        || !crate::lifecycle::supersede_contract_matches(
            &recovery,
            &captured.contract.digest,
            &captured.summary,
        )
        || recovery.predecessor_summary_digest != summary_digest
        || recovery.predecessor_outcome_digest.as_ref() != Some(&outcome_digest)
        || recovery.predecessor_events_digest != event_digest
        || recovery.actor.trim().is_empty()
        || recovery.authority_source.trim().is_empty()
        || recovery.reason.trim().is_empty()
        || recovery.resume_condition.trim().is_empty()
        || chrono::DateTime::parse_from_rfc3339(&recovery.decided_at).is_err()
    {
        return Err(ObserverError::State {
            path: recovery_path,
            message:
                "unfinished superseded archive does not match its exact recovery decision facts"
                    .into(),
        });
    }
    Ok(())
}

pub(crate) fn archived_outcome_revalidation_receipt_matches(
    receipt: &RecoveryDecisionReceipt,
    work_item_id: &str,
    repository_id: &str,
    predecessor_contract_digest: &Digest,
    current_contract_digest: &Digest,
    verification_evidence_digest: &Digest,
) -> bool {
    receipt.schema_version == 1
        && receipt.decision_id == "work-item-recovery"
        && receipt.decision == "successor"
        && receipt.work_item_id == work_item_id
        && receipt.repository_id == repository_id
        && receipt.predecessor_work_item_id == work_item_id
        && receipt
            .successor_work_item_id
            .as_deref()
            .is_some_and(|successor| successor != work_item_id)
        && receipt.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
        && receipt.predecessor_contract_digest == *predecessor_contract_digest
        && receipt.current_contract_digest.as_ref() == Some(current_contract_digest)
        && receipt.predecessor_verification_evidence_digest.as_ref()
            == Some(verification_evidence_digest)
        && receipt.predecessor_archive_manifest_digest.is_some()
}

pub(crate) fn validate_task_outcome_projection_predecessors(
    summary: &serde_json::Value,
    summary_path: &Path,
) -> Result<(), ObserverError> {
    let Some(history) = summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"].as_array()
    else {
        if summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"].is_null() {
            return Ok(());
        }
        return Err(ObserverError::State {
            path: summary_path.to_path_buf(),
            message: "Task Outcome predecessor history is not an array".into(),
        });
    };
    for (index, value) in history.iter().enumerate() {
        let predecessor: cockpit_protocol::TaskOutcomeProjectionPredecessor =
            serde_json::from_value(value.clone()).map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!("Task Outcome predecessor {index} is invalid: {error}"),
            })?;
        if predecessor.schema_version != 1 {
            return Err(ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} uses unsupported schema version {}",
                    predecessor.schema_version
                ),
            });
        }
        let json = predecessor.task_report_json_utf8.as_bytes();
        let markdown = predecessor.task_report_markdown_utf8.as_bytes();
        let outcome: serde_json::Value = serde_json::from_str(&predecessor.outcome_json_utf8)
            .map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} has invalid Outcome JSON: {error}"
                ),
            })?;
        let json_digest = Digest::sha256_bytes(json);
        let markdown_digest = Digest::sha256_bytes(markdown);
        if outcome["taskReportDigest"] != json_digest.to_string()
            || outcome["taskReportMarkdownDigest"] != markdown_digest.to_string()
        {
            return Err(ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} raw bytes do not match its original Outcome digests"
                ),
            });
        }
        let report: TaskOutcomeReport =
            serde_json::from_slice(json).map_err(|error| ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!("Task Outcome predecessor {index} report is invalid: {error}"),
            })?;
        if predecessor.policy.is_some() != predecessor.finish_binding.is_some() {
            return Err(ObserverError::State {
                path: summary_path.to_path_buf(),
                message: format!(
                    "Task Outcome predecessor {index} has an incomplete policy/finish binding"
                ),
            });
        }
        if let (Some(policy), Some(binding)) = (
            predecessor.policy.as_ref(),
            predecessor.finish_binding.as_ref(),
        ) {
            let policy_digest =
                cockpit_protocol::digest_json(policy).map_err(|error| ObserverError::State {
                    path: summary_path.to_path_buf(),
                    message: error.to_string(),
                })?;
            if binding.schema_version != 1
                || binding.projection_policy_digest != policy_digest
                || binding.task_report_json_digest != json_digest
                || binding.task_report_markdown_digest != markdown_digest
                || report.bindings.repository_id != policy.repository_id
                || report.bindings.work_item_id != policy.work_item_id
            {
                return Err(ObserverError::State {
                    path: summary_path.to_path_buf(),
                    message: format!(
                        "Task Outcome predecessor {index} differs from its typed policy or finish binding"
                    ),
                });
            }
        }
    }
    Ok(())
}

pub(crate) fn finish_advisory_usage_is_empty(
    usage: &cockpit_protocol::UsageSummary,
    summary: &serde_json::Value,
    outcome: &serde_json::Value,
    work_item_id: &str,
    finish_bound_policy: bool,
) -> bool {
    let finish = &summary["lifecycleFacts"]["finish"];
    if finish["eventType"] != "work_item_finished"
        || finish["occurredAt"] != usage.cutoff
        || outcome["createdAt"] != usage.cutoff
        || chrono::DateTime::parse_from_rfc3339(&usage.cutoff).is_err()
    {
        return false;
    }
    ["usage_receipts_unavailable", "no_usage_receipts"]
        .into_iter()
        .enumerate()
        .any(|(index, reason)| {
            (index == 0 || finish_bound_policy)
                && *usage
                    == cockpit_protocol::UsageSummary::unknown(
                        work_item_id,
                        usage.cutoff.clone(),
                        reason,
                    )
        })
}

pub(crate) struct BoundUnavailableUsageCapture {
    pub(crate) report_json: Vec<u8>,
    pub(crate) report_markdown: Vec<u8>,
}

impl BoundUnavailableUsageCapture {
    pub(crate) fn artifacts(&self) -> [(&str, &[u8]); 2] {
        [
            ("task-report.json", &self.report_json),
            ("task-report.md", &self.report_markdown),
        ]
    }

    pub(crate) fn verify_archive_install(
        &self,
        root: &Path,
        work_item_id: &str,
    ) -> Result<(), ObserverError> {
        for (name, expected) in self.artifacts() {
            let reference = format!(".ai/work-items/archive/{work_item_id}.{name}");
            let path = root.join(&reference);
            let observed = registered_worktree_evidence::read_registered_worktree_file_bounded(
                root,
                &reference,
                expected.len(),
            )
            .map_err(|message| ObserverError::State {
                path: path.clone(),
                message,
            })?;
            if observed != expected {
                return Err(ObserverError::State {
                    path,
                    message:
                        "installed unavailable Usage report differs from its verified finish bytes"
                            .into(),
                });
            }
        }
        Ok(())
    }
}

pub(crate) fn validate_active_task_outcome_projection_binding(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
    summary: &serde_json::Value,
    outcome: &serde_json::Value,
    events: &[cockpit_protocol::TaskOutcomeEvent],
    current_snapshot_digest: &Digest,
) -> Result<Option<BoundUnavailableUsageCapture>, ObserverError> {
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let policy = serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPolicy>(
        summary["taskOutcomeProjectionPolicy"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("active Task Outcome projection policy is missing or invalid: {error}"),
    })?;
    let binding = serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionFinishBinding>(
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!("active Task Outcome finish binding is missing or invalid: {error}"),
    })?;
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let contract_digest = contract_digest(&contract_path)?;
    validate_task_outcome_projection_policy(
        &policy,
        &contract.repository_id,
        work_item_id,
        &contract_digest,
        current_snapshot_digest,
    )
    .map_err(|message| ObserverError::State {
        path: summary_path.clone(),
        message,
    })?;
    require_outcome_usage_policy(&policy, contract, &summary_path)?;
    let policy_digest =
        cockpit_protocol::digest_json(&policy).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    let report_path = active.join(format!("{work_item_id}.task-report.json"));
    let report_bytes =
        read_governance_bytes(&report_path).map_err(|source| ObserverError::Read {
            path: report_path.clone(),
            source,
        })?;
    let markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let markdown_bytes =
        read_governance_bytes(&markdown_path).map_err(|source| ObserverError::Read {
            path: markdown_path.clone(),
            source,
        })?;
    let completed = events
        .iter()
        .rev()
        .find(|event| event.event_type == "completed")
        .ok_or_else(|| ObserverError::State {
            path: task_outcome_event_path(root, work_item_id, false),
            message: "active Task Outcome has no completion event".into(),
        })?;
    if binding.schema_version != 1
        || binding.projection_policy_digest != policy_digest
        || binding.task_report_json_digest != Digest::sha256_bytes(&report_bytes)
        || binding.task_report_markdown_digest != Digest::sha256_bytes(&markdown_bytes)
        || outcome["taskReportDigest"] != binding.task_report_json_digest.to_string()
        || outcome["taskReportMarkdownDigest"] != binding.task_report_markdown_digest.to_string()
        || completed.projection_binding.as_ref() != Some(&binding)
    {
        return Err(ObserverError::State {
            path: report_path,
            message:
                "active Task Outcome policy, finish, Outcome, event, and report bytes do not agree"
                    .into(),
        });
    }
    let report_value: serde_json::Value =
        serde_json::from_slice(&report_bytes).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("active Task Outcome JSON is invalid: {error}"),
        })?;
    let report: TaskOutcomeReport =
        serde_json::from_value(report_value.clone()).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: format!("active Task Outcome JSON schema is unsupported: {error}"),
        })?;
    let embedded_report: TaskOutcomeReport =
        serde_json::from_value(outcome["taskOutcomeReport"].clone()).map_err(|error| {
            ObserverError::State {
                path: outcome_path.clone(),
                message: format!("active Outcome Task Outcome copy is invalid: {error}"),
            }
        })?;
    if embedded_report != report
        || report.format != policy.json_format
        || report.schema_version != policy.json_schema_version
        || report.work_item_id != work_item_id
        || report.bindings.repository_id != contract.repository_id
        || report.bindings.work_item_id != work_item_id
        || report.bindings.repository_snapshot_digest.as_ref()
            != Some(&policy.source_snapshot_digest)
    {
        return Err(ObserverError::State {
            path: report_path,
            message:
                "active Task Outcome JSON differs from its fixed finish policy or Outcome copy"
                    .into(),
        });
    }
    let canonical_json =
        serde_json::to_vec_pretty(&report_value).map_err(|error| ObserverError::State {
            path: report_path.clone(),
            message: error.to_string(),
        })?;
    if canonical_json != report_bytes {
        return Err(task_outcome_projection_mismatch(
            &report_path,
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            &canonical_json,
            &report_bytes,
        ));
    }
    let canonical_markdown = task_outcome_markdown(&report).into_bytes();
    if canonical_markdown != markdown_bytes {
        return Err(task_outcome_projection_mismatch(
            &markdown_path,
            "Markdown",
            &format!(
                "{}/v{}",
                policy.markdown_renderer, policy.markdown_renderer_version
            ),
            &canonical_markdown,
            &markdown_bytes,
        ));
    }
    let unavailable = report.usage.as_ref().is_some_and(|usage| {
        finish_advisory_usage_is_empty(
            usage,
            summary,
            outcome,
            work_item_id,
            policy.schema_version
                == cockpit_protocol::TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION,
        )
    });
    Ok((unavailable
        && summary["lifecycleFacts"]["taskOutcomeProjectionPredecessors"].is_null()
        && events
            .iter()
            .filter(|event| event.event_type == "completed")
            .count()
            == 1)
        .then_some(BoundUnavailableUsageCapture {
            report_json: report_bytes,
            report_markdown: markdown_bytes,
        }))
}

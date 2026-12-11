use super::*;

use close_usage_rule::may_read_live_close_usage;

#[path = "exact_close_replay_rule.rs"]
mod exact_close_replay_rule;

use exact_close_replay_rule::may_replay_exact_close;

pub(crate) fn git_text(root: &Path, args: &[&str]) -> Option<String> {
    let mut command = cockpit_git::observation_command();
    command.arg("-C").arg(root).args(args);
    let output = cockpit_git::observation_output(command).ok()?;
    if !output.success {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

pub(crate) fn set_resource_context_on_active_contract(
    root: &Path,
    work_item_id: &str,
    context: &ResourceFinalizationContext,
) -> Result<Contract, ObserverError> {
    cockpit_protocol::validate_resource_finalization_context(context).map_err(|error| {
        ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.contract.json")),
            message: error.to_string(),
        }
    })?;
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut value = read_json(&contract_path)?;
    value["resourceContext"] =
        serde_json::to_value(context).map_err(|error| ObserverError::State {
            path: contract_path.clone(),
            message: error.to_string(),
        })?;
    atomic_json(&contract_path, &value)?;
    read_contract(&contract_path)
}

pub(crate) fn require_explicit_resource_finalization_plan(
    contract: &Contract,
    contract_path: &Path,
    operation: &str,
) -> Result<(), ObserverError> {
    let Some(context) = contract.resource_context.as_ref() else {
        return Ok(());
    };
    if context.is_provisional() {
        return Err(ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!(
                "{operation} requires a non-provisional resource finalization plan; run finalize-plan before {operation}"
            ),
        });
    }
    cockpit_protocol::validate_resource_finalization_context(context).map_err(|error| {
        ObserverError::State {
            path: contract_path.to_path_buf(),
            message: format!("{operation} resource finalization plan is invalid: {error}"),
        }
    })
}

pub fn close_work_item(root: &Path, work_item_id: &str) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    Err(ObserverError::State {
        path: root.join(".ai/decisions"),
        message: "close requires an explicit human decision".into(),
    })
}

pub fn close_work_item_with_decision(
    root: &Path,
    work_item_id: &str,
    human_decision: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    if human_decision.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "human decision must not be empty".into(),
        });
    }
    close_work_item_with_structured_decision(
        root,
        work_item_id,
        &HumanDecision {
            decision: human_decision.trim().into(),
            actor: "legacy-cli".into(),
            authority_source: "explicit-cli".into(),
            reason:
                "legacy human-decision input; provide structured fields for enterprise assurance"
                    .into(),
            evidence_refs: Vec::new(),
            policy_refs: Vec::new(),
            decided_at: now(),
            resume_condition: None,
        },
    )
}

pub fn close_work_item_with_decision_and_runtime(
    root: &Path,
    work_item_id: &str,
    human_decision: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    if human_decision.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "human decision must not be empty".into(),
        });
    }
    close_work_item_with_structured_decision_and_runtime(
        root,
        work_item_id,
        &HumanDecision {
            decision: human_decision.trim().into(),
            actor: "legacy-cli".into(),
            authority_source: "explicit-cli".into(),
            reason:
                "legacy human-decision input; provide structured fields for enterprise assurance"
                    .into(),
            evidence_refs: Vec::new(),
            policy_refs: Vec::new(),
            decided_at: now(),
            resume_condition: None,
        },
        runtime,
    )
}

pub fn close_work_item_with_structured_decision(
    root: &Path,
    work_item_id: &str,
    human_decision: &HumanDecision,
) -> Result<LifecycleReceipt, ObserverError> {
    close_work_item_with_structured_decision_internal(root, work_item_id, human_decision, None)
}

pub fn close_work_item_with_structured_decision_and_runtime(
    root: &Path,
    work_item_id: &str,
    human_decision: &HumanDecision,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    close_work_item_with_structured_decision_internal(
        root,
        work_item_id,
        human_decision,
        Some(runtime),
    )
}

pub(crate) fn close_work_item_with_structured_decision_internal(
    root: &Path,
    work_item_id: &str,
    human_decision: &HumanDecision,
    current_runtime: Option<&RuntimeContext>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if !is_canonical_close_decision(&human_decision.decision) {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: format!(
                "human decision must be one of: {}",
                canonical_close_decisions().join(", ")
            ),
        });
    }
    for (field, value) in [
        ("decision", human_decision.decision.as_str()),
        ("actor", human_decision.actor.as_str()),
        ("authoritySource", human_decision.authority_source.as_str()),
        ("reason", human_decision.reason.as_str()),
        ("decidedAt", human_decision.decided_at.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message: format!("human decision field {field} must not be empty"),
            });
        }
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if human_decision.actor != "legacy-cli"
        && human_decision.authority_source != "explicit-cli"
        && let Some(receipt) = read_exact_close_replay(&root, work_item_id, human_decision)?
    {
        return Ok(receipt);
    }
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let archive = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&archive)?;
    let recovery_decision = load_recovery_decision(&root, work_item_id, current_runtime)?;
    let amendment_revalidation = recovery_decision.as_ref().is_some_and(|decision| {
        decision.decision == "successor"
            && decision.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
    });
    let amendment_revalidation_resolved = amendment_revalidation
        && recovery_successor_resolves_pending_close(
            &root,
            work_item_id,
            &repository_id(&root).to_string(),
        );
    let mut quarantined_archive = None;
    let mut verified_manifest_digest = None;
    let finish_bound_archive =
        match verify_archive_manifest_with_report_options(&root, work_item_id, &manifest, None) {
            Ok(verified) => {
                verified_manifest_digest = Some(verified.archive_manifest_digest.clone());
                verified.finish_bound_usage.is_some().then_some(verified)
            }
            Err(manifest_error) => {
                let can_quarantine = recovery_decision
                    .as_ref()
                    .is_some_and(|decision| decision.decision == "supersede");
                if can_quarantine {
                    if recovery_decision
                        .as_ref()
                        .and_then(|decision| decision.predecessor_archive_manifest_digest.as_ref())
                        .is_some()
                    {
                        match verify_historical_supersede_manifest_with_report(
                            &root,
                            work_item_id,
                            &manifest,
                            recovery_decision
                                .as_ref()
                                .expect("supersede decision exists"),
                        ) {
                            Ok(verified) if verified.markdown_digest_mismatch.is_some() => {
                                quarantined_archive = Some(verified);
                            }
                            Ok(_) => return Err(manifest_error),
                            Err(error) => return Err(error),
                        }
                    } else {
                        return Err(manifest_error);
                    }
                } else {
                    return Err(manifest_error);
                }
                None
            }
        };
    let manifest_superseded = manifest["state"] == serde_json::json!("superseded");
    let superseded = manifest_superseded
        || recovery_decision
            .as_ref()
            .is_some_and(|decision| decision.decision == "supersede");
    if manifest_superseded
        && (!manifest["historicalEvidence"].as_bool().unwrap_or(false)
            || manifest["supersededBy"].as_str().is_none())
    {
        return Err(ObserverError::State {
            path: archive.clone(),
            message: "superseded archive manifest is missing historical binding".into(),
        });
    }
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let effective_resource_context = effective_resource_context(&root, work_item_id, &contract)?;
    if !superseded && !amendment_revalidation_resolved {
        let documentation_findings = documentation_projection_findings(&root, &contract)?;
        if !documentation_findings.is_empty() {
            return Err(ObserverError::State {
                path: root.join("docs"),
                message: format!(
                    "close documentation projection preconditions are blocked: {}; restore the exact prearchive projection from the verified source within the Contract scope, then retry close for the same Work Item; do not change the archived evidence to bypass this check",
                    documentation_findings.join(", ")
                ),
            });
        }
    }
    let summary_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.summary.json"));
    let summary: serde_json::Value = read_json(&summary_path)?;
    let mut finalization_binding: Option<serde_json::Value> = None;
    if amendment_revalidation_resolved && effective_resource_context.is_some() {
        let finalization_path = resource_finalization_decision_path(&root, work_item_id);
        finalization_binding = Some(require_resource_finalization_for_close(
            &root,
            work_item_id,
            current_runtime,
            human_decision,
        )?);
        if !finalization_path.exists() {
            return Err(ObserverError::State {
                path: finalization_path,
                message: "resolved Contract-amendment revalidation still requires provider finalization evidence".into(),
            });
        }
    }
    if (!superseded && summary["state"].as_str() != Some(SummaryState::FinishReady.as_str()))
        || summary["checkpointCount"] != serde_json::json!(1)
        || (!superseded && summary["preflightState"] != serde_json::json!("green"))
    {
        return Err(ObserverError::State {
            path: summary_path,
            message:
                "close requires archived finish_ready state, one checkpoint, and green preflight"
                    .into(),
        });
    }
    if !superseded && !amendment_revalidation_resolved {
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
            let archived_snapshot = summary
                .get("preflightRepositorySnapshotDigest")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let expected_snapshot = if archived_snapshot.is_empty() {
                snapshot_digest(&snapshot)?.to_string()
            } else {
                archived_snapshot
            };
            if let Err(errors) = validate_checkpoint_evidence_bindings(
                &contract,
                &summary,
                &repository_id(&root).to_string(),
                &expected_snapshot,
                &current_contract_hash,
            ) {
                return Err(ObserverError::State {
                    path: summary_path.clone(),
                    message: format!("checkpoint evidence is invalid: {}", errors.join(", ")),
                });
            }
        }
        let evidence_state =
            verification_evidence_state(&root, &contract, &snapshot, true, current_runtime)?;
        if evidence_state != EvidenceState::Complete
            && !archived_evidence_is_historical(&root, &contract, &snapshot, current_runtime)?
        {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/evidence")
                    .join(format!("{work_item_id}.verification.json")),
                message: "close requires valid verification evidence".into(),
            });
        }
        require_green_governance_for_archived_contract(
            &root,
            &contract_path,
            &contract,
            &snapshot,
            "close",
            current_runtime,
        )?;
        if let Some(runtime) = current_runtime {
            let requested_action = if effective_resource_context.is_some() {
                let status = work_item_status_snapshot_with_runtime(&root, work_item_id, runtime)?;
                if status.safe_actions.iter().any(|action| action == "close") {
                    "close"
                } else {
                    "close_after_cleanup"
                }
            } else {
                "close_after_review"
            };
            action_admission::require_current_action_admission(
                &root,
                work_item_id,
                requested_action,
                runtime,
            )?;
        }
        if effective_resource_context.is_some() {
            finalization_binding = Some(require_resource_finalization_for_close(
                &root,
                work_item_id,
                current_runtime,
                human_decision,
            )?);
        }
    }
    validate_policy_decision(&root, &contract, human_decision)?;
    let outcome = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.outcome.json"));
    let outcome_value = match finish_bound_archive
        .as_ref()
        .or(quarantined_archive.as_ref())
    {
        Some(verified) => verified.archived_outcome.clone(),
        None => read_json(&outcome)?,
    };
    if !superseded && outcome_value["verification"]["status"] != "verified" {
        return Err(ObserverError::State {
            path: outcome,
            message: "close requires a verified outcome".into(),
        });
    }
    let ordinary_cleanup_binding = if effective_resource_context.is_none()
        && !superseded
        && !amendment_revalidation_resolved
    {
        current_runtime
            .map(|runtime| {
                capture_ordinary_cleanup_binding(
                    &root,
                    work_item_id,
                    &contract,
                    &contract_path,
                    &archive,
                    runtime,
                )
            })
            .transpose()?
    } else {
        None
    };
    let timestamp = now();
    let receipt = LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: "closed".into(),
        timestamp: timestamp.clone(),
        start_advisory: None,
        cleanup_discovery: None,
    };
    let receipt_value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let decision_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    if decision_path.exists() {
        if let Some(archive) = finish_bound_archive.as_ref()
            && usage::validate_existing_frozen_usage_and_report(&root, work_item_id)
                .is_ok_and(|validated| validated.final_report.is_some())
        {
            let _ = lifecycle::retire_exact_closed_usage_origin(&root, &contract, archive, None);
        }
        return Err(ObserverError::State {
            path: decision_path,
            message: "work item is already closed".into(),
        });
    }
    let mut decision = receipt_value;
    decision["repositoryId"] = contract.repository_id.clone().into();
    if !superseded
        && !amendment_revalidation_resolved
        && let Some(digest) = verified_manifest_digest
    {
        decision["archiveManifestDigest"] = digest.to_string().into();
    }
    let lifecycle_time = usage::lifecycle_now();
    decision["occurredAt"] = lifecycle_time.clone().into();
    decision["recordedAt"] = lifecycle_time.into();
    decision["actorProvenance"] = "structuredDecision.actor".into();
    if let Some(runtime) = current_runtime {
        decision["runtimeVersion"] = runtime.runtime_version.clone().into();
        decision["runtimeDigest"] = runtime.runtime_digest.to_string().into();
    }
    if let Some(binding) = finalization_binding {
        decision["resourceFinalizationHeadPath"] = binding["headPath"].clone();
        decision["resourceFinalizationHeadDigest"] = binding["headDigest"].clone();
        decision["resourceFinalizationSequence"] = binding["sequence"].clone();
    }
    if let Some(binding) = ordinary_cleanup_binding {
        let binding = serde_json::to_value(binding).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
        decision["ordinaryCleanupBindingDigest"] = cockpit_protocol::digest_json(&binding)
            .map_err(|error| ObserverError::State {
                path: root.join(".ai/decisions"),
                message: error.to_string(),
            })?
            .to_string()
            .into();
        decision["ordinaryCleanupBinding"] = binding;
    }
    decision["humanDecision"] = serde_json::Value::String(human_decision.decision.trim().into());
    decision["decisionState"] = serde_json::Value::String("confirmed".into());
    if amendment_revalidation_resolved {
        let recovery = recovery_decision
            .as_ref()
            .expect("amendment revalidation resolution has a recovery decision");
        decision["historicalRevalidation"] = serde_json::json!({
            "state": "current_successor_revalidated",
            "successorWorkItemId": recovery.successor_work_item_id,
            "historicalContractDigest": recovery.predecessor_contract_digest,
            "currentContractDigest": recovery.current_contract_digest,
            "historicalVerificationEvidenceDigest": recovery.predecessor_verification_evidence_digest,
            "archiveManifestDigest": recovery.predecessor_archive_manifest_digest,
            "assurance": "historical_low",
            "originalEvidencePreserved": true,
        });
    }
    if let Some(artifact) = quarantined_archive
        .as_ref()
        .and_then(|verified| verified.markdown_digest_mismatch.as_ref())
    {
        decision["historicalArchiveIntegrity"] = serde_json::json!({
            "state": "quarantined",
            "artifact": artifact.artifact,
            "expectedDigest": artifact.expected_digest,
            "actualDigest": artifact.actual_digest,
            "manifestDigest": recovery_decision
                .as_ref()
                .and_then(|value| value.predecessor_archive_manifest_digest.as_ref())
                .map(ToString::to_string),
            "assurance": "historical_low",
            "reason": "optional archived Task Outcome Markdown bytes differ from the immutable manifest digest; bytes were preserved"
        });
    }
    if let Some(final_report) = outcome_value.get("taskOutcomeReport") {
        let mut final_report: TaskOutcomeReport = serde_json::from_value(final_report.clone())
            .map_err(|error| ObserverError::State {
                path: outcome.clone(),
                message: format!("archived Task Outcome report is invalid: {error}"),
            })?;
        final_report.sections.human_decisions.push(OutcomeClaim {
            text: format!(
                "Human decision '{}' by {} via {} at {}.",
                human_decision.decision,
                human_decision.actor,
                human_decision.authority_source,
                human_decision.decided_at
            ),
            evidence_refs: human_decision.evidence_refs.clone(),
            inference: human_decision.evidence_refs.is_empty(),
        });
        let finish_usage = finish_bound_archive
            .as_ref()
            .or(quarantined_archive.as_ref())
            .and_then(|verified| verified.finish_bound_usage.clone());
        let read_live_usage =
            may_read_live_close_usage!(finish_usage.is_some(), quarantined_archive.is_some());
        let final_usage = match (finish_usage, read_live_usage) {
            (Some(finish), _) => finish,
            (None, false) => match final_report.usage.as_ref() {
                Some(frozen) => {
                    usage::validate_frozen_usage_snapshot(&root, frozen)?;
                    frozen.clone()
                }
                None => cockpit_protocol::UsageSummary::unknown(
                    work_item_id,
                    usage::now_nanos(),
                    "historical_usage_unavailable",
                ),
            },
            (None, true) => {
                if let Some(frozen) = final_report.usage.as_ref() {
                    usage::validate_frozen_usage_snapshot(&root, frozen)?;
                }
                let close_cutoff = usage::now_nanos();
                read_work_item_usage(&root, work_item_id, Some(&close_cutoff))?
            }
        };
        decision["usageCutoff"] = final_usage.cutoff.clone().into();
        final_report.usage = Some(final_usage);
        let final_report =
            serde_json::to_value(&final_report).map_err(|error| ObserverError::State {
                path: outcome.clone(),
                message: format!("final Task Outcome report cannot be encoded: {error}"),
            })?;
        decision["finalReport"] = final_report.clone();
        decision["finalReportDigest"] = cockpit_protocol::digest_json(&final_report)
            .map_err(|error| ObserverError::State {
                path: outcome.clone(),
                message: error.to_string(),
            })?
            .to_string()
            .into();
    }
    decision["structuredDecision"] =
        serde_json::to_value(human_decision).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
    atomic_json(&decision_path, &decision)?;
    if let Some(archive) = finish_bound_archive.as_ref() {
        let _ =
            lifecycle::retire_exact_closed_usage_origin(&root, &contract, archive, Some(&decision));
    }
    Ok(receipt)
}

pub(crate) fn read_exact_close_replay(
    root: &Path,
    work_item_id: &str,
    decision: &HumanDecision,
) -> Result<Option<LifecycleReceipt>, ObserverError> {
    let relative = format!(".ai/decisions/{work_item_id}.close.json");
    let path = root.join(&relative);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
        Ok(_) => {}
    }
    let read = |root: &Path, reference: &str| {
        registered_worktree_evidence::read_registered_worktree_file_bounded(
            root,
            reference,
            MAX_EXTERNAL_EVIDENCE_BYTES,
        )
        .map_err(|message| ObserverError::State {
            path: root.join(reference),
            message,
        })
    };
    lifecycle_lock_guard::read_committed_without_repair(root, work_item_id, |root| {
        let rejected = || {
            ObserverError::State {
            path: path.clone(),
            message: "existing close does not match the exact original structured decision and archive; inspect work-item status and Outcome, do not replace the decision".into(),
        }
        };
        let close_bytes = read(root, &relative)?;
        let stored = parse_governance_json(&path, &close_bytes)?;
        let expected = stored.get("archiveManifestDigest");
        let has_ordinary_binding = stored.get("ordinaryCleanupBinding").is_some()
            || stored.get("ordinaryCleanupBindingDigest").is_some();
        if expected.is_none() && !has_ordinary_binding {
            return Ok(None);
        }
        let repository = repository_id(root).to_string();
        let exact_decision = stored
            .get("structuredDecision")
            .cloned()
            .and_then(|value| serde_json::from_value::<HumanDecision>(value).ok())
            .as_ref()
            == Some(decision);
        if !exact_decision || !close_decision_is_valid_for_status(root, work_item_id, &repository) {
            return Err(rejected());
        }
        let archive_relative = format!(".ai/work-items/archive/{work_item_id}.archive.json");
        let manifest_bytes = read(root, &archive_relative)?;
        let manifest = parse_governance_json(&root.join(&archive_relative), &manifest_bytes)?;
        let verified =
            verify_archive_manifest_with_report_options(root, work_item_id, &manifest, None)?;
        let manifest_digest = Digest::sha256_bytes(&manifest_bytes);
        let archive_bound = if let Some(expected) = expected {
            expected.as_str() == Some(manifest_digest.to_string().as_str())
        } else {
            ordinary_cleanup_binding_from_decision(root, work_item_id, &repository, &stored)?
                .is_some()
        };
        let exact_archive = archive_bound
            && manifest_digest == verified.archive_manifest_digest
            && manifest["state"] != "superseded"
            && verified.archived_outcome["verification"]["status"] == "verified";
        let receipt: LifecycleReceipt = serde_json::from_value(stored).map_err(|_| rejected())?;
        let receipt_valid = receipt.work_item_id == work_item_id
            && receipt.state == "closed"
            && DateTime::parse_from_rfc3339(&receipt.timestamp).is_ok()
            && receipt.start_advisory.is_none()
            && receipt.cleanup_discovery.is_none();
        if !may_replay_exact_close!(exact_decision, exact_archive, receipt_valid) {
            return Err(rejected());
        }
        usage::validate_frozen_usage_and_report_with_verified_finish(
            root,
            work_item_id,
            verified.finish_bound_usage,
        )?;
        if read(root, &relative)? != close_bytes || read(root, &archive_relative)? != manifest_bytes
        {
            return Err(rejected());
        }
        Ok(Some(receipt))
    })
}

pub(crate) fn require_durable_finish_bound_close(
    root: &Path,
    contract: &Contract,
    archive: &VerifiedArchiveArtifacts,
    expected: Option<&serde_json::Value>,
) -> Result<(), ObserverError> {
    use cap_fs_ext::{FollowSymlinks, MetadataExt, OpenOptionsFollowExt};
    use std::io::Read;
    let decisions = root.join(".ai/decisions");
    let name = format!("{}.close.json", contract.work_item_id);
    let path = decisions.join(&name);
    let rejected = || ObserverError::State {
        path: path.clone(),
        message: "finish-bound usage origin requires the exact authorized durable close".into(),
    };
    let read_error = |source| ObserverError::Read {
        path: path.clone(),
        source,
    };
    let pinned = legacy_closeout_source::PinnedRoot::open(&decisions)?;
    let directory = pinned.directory()?;
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true).write(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_fs_ext::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let mut file = directory.open_with(&name, &options).map_err(read_error)?;
    let metadata = file.metadata().map_err(read_error)?;
    if !metadata.is_file() {
        return Err(rejected());
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_EXTERNAL_EVIDENCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() > MAX_EXTERNAL_EVIDENCE_BYTES {
        return Err(rejected());
    }
    let stored = parse_governance_json(&path, &bytes)?;
    if expected.is_some_and(|expected| *expected != stored)
        || !close_decision_is_valid_for_status(
            root,
            &contract.work_item_id,
            &contract.repository_id,
        )
    {
        return Err(rejected());
    }
    let structured: HumanDecision =
        serde_json::from_value(stored["structuredDecision"].clone()).map_err(|_| rejected())?;
    validate_policy_decision(root, contract, &structured)?;
    let archive_reference = format!(
        ".ai/work-items/archive/{}.archive.json",
        contract.work_item_id
    );
    let require_archive_bytes = || -> Result<(), ObserverError> {
        let bytes = registered_worktree_evidence::read_registered_worktree_file_bounded(
            root,
            &archive_reference,
            MAX_EXTERNAL_EVIDENCE_BYTES,
        )
        .map_err(|message| ObserverError::State {
            path: root.join(&archive_reference),
            message,
        })?;
        if Digest::sha256_bytes(&bytes) != archive.archive_manifest_digest {
            return Err(rejected());
        }
        Ok(())
    };
    require_archive_bytes()?;
    let usage = usage::validate_existing_frozen_usage_and_report(root, &contract.work_item_id)?;
    if archive.finish_bound_usage.is_none()
        || archive.finish_bound_usage != usage.usage
        || usage.final_report.is_none()
    {
        return Err(rejected());
    }
    pinned.require_current()?;
    file.sync_all().map_err(read_error)?;
    evidence_store::sync_cap_directory(&directory, &path)?;
    let current_file = directory.open_with(&name, &options).map_err(read_error)?;
    let current = current_file.metadata().map_err(read_error)?;
    if (current.dev(), current.ino()) != (metadata.dev(), metadata.ino()) {
        return Err(rejected());
    }
    if legacy_closeout_source::read_regular_cap_bounded(
        &directory,
        &name,
        &path,
        MAX_EXTERNAL_EVIDENCE_BYTES as u64,
    )? != bytes
    {
        return Err(rejected());
    }
    require_archive_bytes()?;
    pinned.require_current()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VerifiedResourceCloseRoute {
    HumanDecision,
    HumanDecisionCitingRetainedReceipt,
    CleanupPending,
}

pub(crate) fn verified_resource_close_route(
    result: &serde_json::Value,
) -> VerifiedResourceCloseRoute {
    use crate::retained_human_close_rule::retained_cleanup_may_request_human_close;
    use VerifiedResourceCloseRoute::*;
    let disposition = result["disposition"].as_str();
    let historical_kind = result["receipt"]["historical"]["kind"].as_str();
    let recovered_historical_kind = result["historicalKind"].as_str();
    let historical_retained = disposition == Some("retained")
        && (matches!(
            historical_kind,
            Some("shared_worktree_retained" | "direct_merge_no_pr")
        ) || matches!(
            recovered_historical_kind,
            Some("shared_worktree_retained" | "contract_amendment_revalidation")
        ));
    if matches!(disposition, Some("deleted" | "abandoned")) || historical_retained {
        HumanDecision
    } else if retained_cleanup_may_request_human_close!(
        disposition == Some("retained"),
        result["receipt"]["after"]["pullRequest"] == "merged",
        result["receipt"]["after"]["branch"] == "present",
        result["headDigest"].as_str().is_some()
    ) {
        HumanDecisionCitingRetainedReceipt
    } else {
        CleanupPending
    }
}

pub(crate) fn verified_retained_cleanup_close_reference(
    root: &Path,
    work_item_id: &str,
    result: &serde_json::Value,
) -> Option<String> {
    if verified_resource_close_route(result)
        != VerifiedResourceCloseRoute::HumanDecisionCitingRetainedReceipt
    {
        return None;
    }
    let digest = result["headDigest"].as_str()?;
    let decision_path = resource_finalization_decision_path(root, work_item_id);
    Some(format!(
        "{}@{digest}",
        repository_relative_path(root, &decision_path)
    ))
}

pub(crate) fn require_resource_finalization_for_close(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    human_decision: &HumanDecision,
) -> Result<serde_json::Value, ObserverError> {
    use VerifiedResourceCloseRoute::*;
    let result = verify_resource_finalization_internal(root, work_item_id, runtime)?;
    let route = verified_resource_close_route(&result);
    let allowed = match route {
        HumanDecision => true,
        HumanDecisionCitingRetainedReceipt => {
            matches!(human_decision.decision.as_str(), "approved" | "confirmed")
                && verified_retained_cleanup_close_reference(root, work_item_id, &result)
                    .is_some_and(|expected| human_decision.evidence_refs.contains(&expected))
        }
        CleanupPending => false,
    };
    if !allowed {
        let disposition = result["disposition"].as_str().unwrap_or_default();
        return Err(ObserverError::State {
            path: resource_finalization_decision_path(root, work_item_id),
            message: format!(
                "close requires resource finalization disposition deleted or abandoned; retained resources require cleanup before close, got {disposition}"
            ),
        });
    }
    Ok(result)
}

pub(crate) fn validate_policy_decision(
    root: &Path,
    contract: &Contract,
    decision: &HumanDecision,
) -> Result<(), ObserverError> {
    let Some(policy) = effective_policy_for_contract(root, contract)? else {
        return Ok(());
    };
    let Some(rule) = contract_policy_rule(contract, &policy) else {
        return Ok(());
    };
    match rule.approval_mode {
        ApprovalMode::NoHumanApprovalForLowRisk => Ok(()),
        ApprovalMode::SingleAuthorizedHuman => {
            if decision.actor == "legacy-cli" || decision.authority_source == "explicit-cli" {
                return Err(ObserverError::State {
                    path: root.join(".ai/decisions"),
                    message: "policy-protected close requires structured human identity and authority source".into(),
                });
            }
            let policy_ids = policy
                .policy_id
                .strip_prefix("effective:")
                .unwrap_or(&policy.policy_id)
                .split(':')
                .collect::<Vec<_>>();
            if !decision.policy_refs.iter().any(|reference| {
                reference == &policy.policy_id || policy_ids.contains(&reference.as_str())
            }) {
                return Err(ObserverError::State {
                    path: root.join(".ai/decisions"),
                    message: format!("structured decision must bind policy {}", policy.policy_id),
                });
            }
            Ok(())
        }
        ApprovalMode::MultiPartyApproval | ApprovalMode::ExternalProviderApproval => {
            Err(ObserverError::State {
                path: root.join(".ai/decisions"),
                message: format!(
                    "policy approval mode {:?} is fail-closed until its external receipt is bound",
                    rule.approval_mode
                ),
            })
        }
    }
}

pub(crate) fn archive_claims_finish_bound_usage(root: &Path, work_item_id: &str) -> bool {
    let read_header = |kind: &str| {
        registered_worktree_evidence::read_registered_worktree_file_bounded(
            root,
            &format!(".ai/work-items/archive/{work_item_id}.{kind}.json"),
            MAX_EXTERNAL_EVIDENCE_BYTES,
        )
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    };
    read_header("contract").is_some_and(|contract| {
        contract["requiredRuntimeCapabilities"]
            .as_array()
            .is_some_and(|capabilities| {
                capabilities
                    .iter()
                    .any(|capability| capability == cockpit_protocol::FINISH_BOUND_USAGE_CAPABILITY)
            })
    }) || read_header("summary").is_some_and(|summary| {
        summary["taskOutcomeProjectionPolicy"]["schemaVersion"]
            == cockpit_protocol::TASK_OUTCOME_FINISH_BOUND_USAGE_POLICY_VERSION
    })
}

pub(crate) fn read_archived_finish_bound_usage(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<cockpit_protocol::UsageSummary>, ObserverError> {
    let archive = root.join(".ai/work-items/archive");
    let contract_path = archive.join(format!("{work_item_id}.contract.json"));
    if !archive_claims_finish_bound_usage(root, work_item_id) {
        return Ok(None);
    }
    let manifest = read_json(&archive.join(format!("{work_item_id}.archive.json")))?;
    let verified =
        verify_archive_manifest_with_report_options(root, work_item_id, &manifest, None)?;
    verified
        .finish_bound_usage
        .map(Some)
        .ok_or_else(|| ObserverError::State {
            path: contract_path,
            message: "archive lacks its required verified finish-bound usage policy".into(),
        })
}

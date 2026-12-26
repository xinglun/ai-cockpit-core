use super::*;

#[path = "finish_reopen_predecessor.rs"]
mod finish_reopen_predecessor;
#[path = "finish_report_protection_rule.rs"]
mod finish_report_protection_rule;
pub(super) use finish_report_protection_rule::{
    exact_finish_string, exact_rebind_projection, exact_retry_consumption_identity,
    exact_retry_string_pair, reconciliation_publishes_projection,
    verification_reconciles_projection, verification_retry_consumption_matches,
};

const UNJOURNALED_REPORT: &str = "finish_unjournaled_report_preserved";

pub(super) fn exact_reconciled_projection(
    identity: (&str, &str),
    summary: &serde_json::Value,
    evidence: &serde_json::Value,
    outcome: &serde_json::Value,
    reports: (&[u8], &[u8]),
) -> bool {
    let Ok(digest) = cockpit_protocol::digest_json(evidence) else {
        return false;
    };
    let digest = digest.to_string();
    use finish_report_protection_rule::exact_recovery_projection;
    exact_recovery_projection!(
        typed,
        outcome["workItemId"].as_str(),
        identity.1,
        outcome["repositoryId"].as_str(),
        identity.0,
        outcome["state"].as_str(),
        "checkpointed",
        outcome["decisionState"].as_str(),
        "green",
        summary["verificationRecoveryReconciled"].as_str(),
        outcome["evidenceDigest"].as_str(),
        digest.as_str(),
        outcome["taskReportDigest"].as_str(),
        Digest::sha256_bytes(reports.0).as_str(),
        outcome["taskReportMarkdownDigest"].as_str(),
        Digest::sha256_bytes(reports.1).as_str()
    )
}

fn verify_existing_finish_reports(
    active: &Path,
    identity: (&str, &str),
    summary: &serde_json::Value,
    evidence: &serde_json::Value,
    artifacts: &[(PathBuf, Option<Vec<u8>>)],
    journaled: bool,
    reopened: impl FnOnce() -> bool,
) -> Result<(), ObserverError> {
    let present = finish_report_protection_rule::finish_artifacts_present!(
        artifacts[0].1.as_deref(),
        artifacts[1].1.as_deref()
    );
    let exact_projection = !journaled
        && present
        && (|| {
            let outcome =
                super::super::parse_governance_json(&artifacts[2].0, artifacts[2].1.as_deref()?)
                    .ok()?;
            Some(exact_reconciled_projection(
                identity,
                summary,
                evidence,
                &outcome,
                (artifacts[0].1.as_deref()?, artifacts[1].1.as_deref()?),
            ))
        })() == Some(true);
    let exact_reopen = !journaled && present && !exact_projection && reopened();
    if finish_report_protection_rule::protect_finish_reports_after_reopen!(
        journaled,
        present,
        exact_projection,
        exact_reopen
    ) {
        return Err(ObserverError::State {
            path: active.into(),
            message: format!(
                "{UNJOURNALED_REPORT}: Existing Task Outcome reports lack a matching publication record and were preserved. Do not repeat finish. Use work-item status for this exact WI; if an independently verified matching original binding is available, restore it through the documented recovery procedure. Otherwise use authorized retirement and recreate the WI with the preserved materials."
            ),
        });
    }
    Ok(())
}

pub fn finish_work_item(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    finish_work_item_internal(root, work_item_id, None, None)
}

pub fn finish_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    finish_work_item_internal(root, work_item_id, Some(runtime), None)
}

pub fn finish_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    finish_work_item_internal(root, work_item_id, Some(runtime), caller)
}

pub(super) fn snapshot_finish_artifact(path: &Path) -> Result<Option<Vec<u8>>, ObserverError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => {
            super::super::read_governance_bytes(path)
                .map(Some)
                .map_err(|source| ObserverError::Read {
                    path: path.into(),
                    source,
                })
        }
        Ok(_) => Err(ObserverError::State {
            path: path.into(),
            message: "existing finish artifact is not a regular file".into(),
        }),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ObserverError::Read {
            path: path.into(),
            source,
        }),
    }
}

fn restore_finish_artifacts(artifacts: &[(PathBuf, Option<Vec<u8>>)]) -> Result<(), ObserverError> {
    for (path, original) in artifacts.iter().rev() {
        if let Some(bytes) = original {
            atomic_write(path, bytes)?;
        } else if let Err(source) = fs::remove_file(path)
            && source.kind() != std::io::ErrorKind::NotFound
        {
            return Err(ObserverError::Read {
                path: path.clone(),
                source,
            });
        }
    }
    Ok(())
}

fn finish_work_item_internal(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let canonical_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    // A Work Item waiting on a publication decision has not finished its work.
    let pending_decision =
        if crate::governance::rule_approval::rule_change_awaiting(&canonical_root, work_item_id) {
            Some(crate::governance::rule_approval::AWAITING_BLOCKER)
        } else {
            crate::governance::branch_publication::branch_publication_awaiting(
                &canonical_root,
                work_item_id,
            )
            .then_some("branch_publication_awaits_approval")
        };
    if let Some(blocker) = pending_decision {
        return Err(ObserverError::State {
            path: canonical_root.join(".ai/decisions"),
            message: format!(
                "{blocker}: record the responsible person's decision before finishing"
            ),
        });
    }
    use super::super::lifecycle_lock_guard::ordinary_finish;
    let lifecycle_lock =
        super::super::acquire_lifecycle_lock_for_existing_finish(&canonical_root, work_item_id)?;
    if let Some(runtime) = current_runtime {
        super::super::task_authorization::require_task_caller(
            &canonical_root,
            work_item_id,
            "finish",
            runtime,
            caller,
        )?;
    } else {
        super::super::task_authorization::reject_legacy_task_write(&canonical_root, work_item_id)?;
    }
    let plan = ordinary_finish::selected(&lifecycle_lock)?;
    if plan.is_some()
        && let Some(runtime) = current_runtime
    {
        ordinary_finish::invalidate_irreconcilable_prefix(&lifecycle_lock, runtime, caller)?;
    }
    let result = finish_work_item_internal_unlocked(
        &canonical_root,
        work_item_id,
        current_runtime,
        caller,
        &lifecycle_lock,
        plan.as_ref(),
    );
    if let Err(error) = &result
        && !ordinary_finish::predecessor_changed(error)
        && !matches!(error, ObserverError::State { message, .. } if message.starts_with(UNJOURNALED_REPORT))
        && matches!(ordinary_finish::selected(&lifecycle_lock), Ok(None))
        && let Err(persist_error) =
            persist_blocked_lifecycle_outcome(&canonical_root, work_item_id, error)
    {
        return Err(ObserverError::State {
            path: canonical_root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.outcome.json")),
            message: format!(
                "lifecycle gate failed: {error}; blocked Outcome persistence failed: {persist_error}"
            ),
        });
    }
    result
}

fn finish_work_item_internal_unlocked(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    lifecycle_lock: &super::super::LifecycleLockGuard,
    plan: Option<&super::super::lifecycle_lock_guard::ordinary_finish::Plan>,
) -> Result<LifecycleReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let summary_predecessor =
        super::super::read_governance_bytes(&summary_path).map_err(|source| {
            ObserverError::Read {
                path: summary_path.clone(),
                source,
            }
        })?;
    let mut summary = super::super::parse_governance_json(&summary_path, &summary_predecessor)?;
    let summary_state = summary["state"].as_str().unwrap_or("");
    let retry_recovery_pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    let verification_recovery_reconciled =
        summary["verificationRecoveryReconciled"].as_str().is_some();
    require_current_retry_recovery_binding(&root, work_item_id, &summary, current_runtime)?;
    let active_state = ActiveWorkItemSummaryState::from_wire(summary_state);
    if active_state == Some(ActiveWorkItemSummaryState::FinishReady)
        && let (Some(plan), Some(runtime)) = (plan, current_runtime)
    {
        return plan.replay_completed(lifecycle_lock, runtime);
    }
    if active_state != Some(ActiveWorkItemSummaryState::Checkpointed) {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: format!(
                "finish is invalid from state {summary_state:?}; expected checkpointed"
            ),
        });
    }
    if summary["checkpointCount"] != serde_json::json!(1) {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "finish requires exactly one checkpoint".into(),
        });
    }
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    super::super::material_review::require_material_review_gate(
        &root,
        &contract,
        &summary_path,
        "finish",
    )?;
    if let Some(runtime) = current_runtime {
        super::super::require_current_action_admission_with_caller(
            &root,
            work_item_id,
            "finish",
            runtime,
            caller,
        )?;
    }
    if contract.checkpoint_policy.is_some() {
        let current_contract_hash = contract_digest(&contract_path)?.to_string();
        if summary["checkpointContractDigest"] != serde_json::json!(current_contract_hash) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "finish requires a checkpoint for the current Contract".into(),
            });
        }
        let checkpoint_snapshot = summary["checkpointRepositorySnapshotDigest"]
            .as_str()
            .unwrap_or_default();
        let preflight_snapshot = summary["preflightRepositorySnapshotDigest"]
            .as_str()
            .unwrap_or_default();
        if checkpoint_snapshot.is_empty() || checkpoint_snapshot != preflight_snapshot {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "finish requires a checkpoint for the current repository snapshot".into(),
            });
        }
    }
    require_explicit_resource_finalization_plan(&contract, &contract_path, "finish")?;
    let original_summary = summary.clone();
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let evidence = read_json(&evidence_path).map_err(|_| ObserverError::State {
        path: evidence_path.clone(),
        message: "finish requires a recorded verification receipt".into(),
    })?;
    if evidence["workItemId"].as_str() != Some(work_item_id)
        || evidence["passed"] != serde_json::Value::Bool(true)
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "verification receipt is not a passed receipt for this work item".into(),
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
    let current_digest = snapshot_digest(&snapshot)?;
    if summary["preflightRepositorySnapshotDigest"]
        .as_str()
        .is_none_or(|value| value != current_digest.as_str())
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "finish requires a green preflight result for the current repository snapshot"
                .into(),
        });
    }
    if evidence["repositorySnapshotDigest"] != serde_json::Value::String(current_digest.to_string())
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "verification receipt is stale for the current repository snapshot".into(),
        });
    }
    let projection_policy: cockpit_protocol::TaskOutcomeProjectionPolicy = serde_json::from_value(
        summary["taskOutcomeProjectionPolicy"].clone(),
    )
    .map_err(|error| ObserverError::State {
        path: summary_path.clone(),
        message: format!(
            "finish requires a strict Task Outcome projection policy from verification: {error}"
        ),
    })?;
    let contract_hash = contract_digest(&contract_path)?;
    super::super::validate_task_outcome_projection_policy(
        &projection_policy,
        &contract.repository_id,
        work_item_id,
        &contract_hash,
        &current_digest,
    )
    .map_err(|message| ObserverError::State {
        path: summary_path.clone(),
        message,
    })?;
    super::super::require_outcome_usage_policy(&projection_policy, &contract, &summary_path)?;
    super::super::project_governance::require_linked_submission(
        &root,
        &contract,
        &snapshot,
        &contract_hash,
    )?;
    if evidence["runtimeVersion"].as_str()
        != Some(projection_policy.producer_runtime_version.as_str())
        || serde_json::from_value::<Digest>(evidence["runtimeDigest"].clone()).ok()
            != Some(projection_policy.producer_runtime_digest.clone())
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "Task Outcome projection policy producer Runtime does not match the fixed verification receipt".into(),
        });
    }
    let controls = if let Some(runtime) = current_runtime {
        validate_work_item_governance_controls_with_runtime(&root, work_item_id, runtime)?
    } else {
        validate_work_item_governance_controls(&root, work_item_id)?
    };
    let governance_control_gaps = governance_controls_gaps_for_finish(&controls);
    if !governance_control_gaps.is_empty() {
        return Err(ObserverError::State {
            path: contract_path,
            message: format!(
                "Contract/Summary governance controls do not admit finish: {}",
                governance_control_gaps.join(", ")
            ),
        });
    }
    if verification_evidence_state(&root, &contract, &snapshot, false, current_runtime)?
        != EvidenceState::Complete
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "verification evidence is not a valid current receipt".into(),
        });
    }
    if summary["preflightState"] != serde_json::json!("green") {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "finish requires a green preflight result after verification".into(),
        });
    }
    let report_json_path = active.join(format!("{work_item_id}.task-report.json"));
    let report_markdown_path = active.join(format!("{work_item_id}.task-report.md"));
    let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
    let events_path = active.join(format!("{work_item_id}.events.jsonl"));
    let prior_artifacts = [
        report_json_path,
        report_markdown_path,
        outcome_path,
        events_path,
    ]
    .into_iter()
    .map(|path| snapshot_finish_artifact(&path).map(|bytes| (path, bytes)))
    .collect::<Result<Vec<_>, _>>()?;
    verify_existing_finish_reports(
        &active,
        (&contract.repository_id, work_item_id),
        &summary,
        &evidence,
        &prior_artifacts,
        plan.is_some(),
        || {
            current_runtime.is_none()
                && finish_reopen_predecessor::exact_reopened_report_predecessor(
                    &root,
                    work_item_id,
                    &summary,
                    &prior_artifacts,
                    lifecycle_lock,
                    current_runtime,
                )
        },
    )?;
    if contract.checkpoint_policy.is_some() {
        let current_contract_hash = contract_digest(&contract_path)?.to_string();
        let has_before_finish = summary
            .get("checkpointEvidence")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|entries| {
                entries.iter().any(|entry| {
                    entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_finish")
                })
            });
        if !has_before_finish {
            let passed = checkpoint_passed_check_count(&contract, &summary);
            append_checkpoint_evidence(
                &mut summary,
                &root,
                &contract,
                "before_finish",
                &snapshot,
                &current_contract_hash,
                passed,
                &now(),
            )?;
            atomic_json(&summary_path, &summary)?;
        }
        if let Err(errors) = validate_checkpoint_evidence_bindings(
            &contract,
            &summary,
            &repository_id(&root).to_string(),
            &current_digest.to_string(),
            &current_contract_hash,
        ) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: format!("checkpoint evidence is invalid: {}", errors.join(", ")),
            });
        }
    }
    if let Some(runtime) = current_runtime {
        require_green_governance_with_runtime(
            &root,
            &contract_path,
            &contract,
            &snapshot,
            "finish",
            runtime,
        )?;
    } else {
        require_green_governance(&root, &contract_path, &contract, &snapshot, "finish")?;
    }
    let prospective = current_runtime.is_some()
        && contract.checkpoint_policy.is_none()
        && super::super::effective_resource_context(&root, work_item_id, &contract)?.is_none();
    if plan.is_some() && !prospective {
        return Err(ObserverError::State {
            path: summary_path,
            message: "ordinary_finish_publication_context_changed".into(),
        });
    }
    let (timestamp, saved_event_time) = if let Some(plan) = plan {
        let (finish, events) = plan.clocks(&summary_path, &summary, &evidence)?;
        (finish.to_owned(), Some(events.to_owned()))
    } else {
        (super::super::usage::lifecycle_now(), None)
    };
    if let Some(object) = summary.as_object_mut() {
        object.remove("failedGate");
        object.remove("recoveryCondition");
        object.remove("outcomeState");
        object.remove("verificationRecoveryReconciled");
    }
    summary["state"] = ActiveWorkItemSummaryState::FinishReady.as_str().into();
    summary["updatedAt"] = timestamp.clone().into();
    summary["lifecycleFacts"]["finish"] = serde_json::json!({
        "eventType": "work_item_finished",
        "occurredAt": timestamp,
        "recordedAt": timestamp,
        "actorProvenance": "unknown",
    });
    if let Some(runtime) = current_runtime {
        summary["lifecycleFacts"]["finish"]["runtimeVersion"] =
            runtime.runtime_version.clone().into();
        summary["lifecycleFacts"]["finish"]["runtimeDigest"] =
            runtime.runtime_digest.to_string().into();
    }
    let file_size = super::super::repository_file_size::assess_and_enforce_repository_file_sizes(
        &root,
        snapshot.head.as_deref().unwrap_or_default(),
        &contract.base_revision,
    )?;
    if let Some(file_size) = file_size {
        summary["lifecycleFacts"]["finish"]["fileSize"] = serde_json::to_value(&file_size)
            .map_err(|error| ObserverError::State {
                path: summary_path.clone(),
                message: error.to_string(),
            })?;
    }
    let probe_summary = super::super::project_governance::completed_linked_update(
        &root,
        &contract,
        &snapshot,
        &contract_hash,
        &current_digest,
    )
    .and_then(|report| {
        let digest = cockpit_protocol::digest_json(&report).ok()?;
        summary["lifecycleFacts"]["finish"]["probeSummaryDigest"] = digest.to_string().into();
        Some(report)
    });
    let evidence_ref = format!(".ai/evidence/{work_item_id}.verification.json");
    let task_report = task_outcome_report(TaskOutcomeReportInput {
        root: &root,
        contract_path: &contract_path,
        contract: &contract,
        summary: Some(&summary),
        snapshot_digest: snapshot_digest(&snapshot).ok(),
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        summary_text: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.",
        unknowns: &["user_visible_benefit_not_declared".into()],
        evidence_ref: &evidence_ref,
        failed_gate_override: None,
        recovery_condition_override: None,
        historical: false,
        usage_cutoff: Some(&timestamp),
        closed_usage_validation: None,
    })?;
    let replace_reports = retry_recovery_pending || verification_recovery_reconciled;
    let prepared_report = if prospective {
        Some(super::super::prepare_task_outcome_artifact_bytes(
            &active,
            &task_report,
        )?)
    } else {
        None
    };
    let (task_report_digest, task_report_markdown_digest) =
        if let Some((json, markdown)) = &prepared_report {
            (
                Digest::sha256_bytes(json),
                Digest::sha256_bytes(markdown.as_bytes()),
            )
        } else {
            match write_task_outcome_artifacts(&root, work_item_id, &task_report, replace_reports) {
                Ok(digests) => digests,
                Err(error) => {
                    restore_finish_artifacts(&prior_artifacts)?;
                    return Err(error);
                }
            }
        };
    let projection_binding = cockpit_protocol::TaskOutcomeProjectionFinishBinding {
        schema_version: 1,
        projection_policy_digest: cockpit_protocol::digest_json(&projection_policy).map_err(
            |error| ObserverError::State {
                path: summary_path.clone(),
                message: error.to_string(),
            },
        )?,
        task_report_json_digest: task_report_digest.clone(),
        task_report_markdown_digest: task_report_markdown_digest.clone(),
    };
    summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"] =
        serde_json::to_value(&projection_binding).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: error.to_string(),
        })?;
    if !prospective && let Err(error) = atomic_json(&summary_path, &summary) {
        restore_finish_artifacts(&prior_artifacts)?;
        return Err(error);
    }
    if retry_recovery_pending {
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryPending");
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryDecisionPath");
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryDecisionDigest");
        summary
            .as_object_mut()
            .expect("Work Item Summary is an object")
            .remove("recoveryRetryContractDigest");
        if !prospective && let Err(error) = atomic_json(&summary_path, &summary) {
            atomic_json(&summary_path, &original_summary)?;
            restore_finish_artifacts(&prior_artifacts)?;
            return Err(error);
        }
    }
    let outcome_v2 = OutcomeV2 {
        schema_version: 2,
        source_coverage: super::super::core_source_coverage::for_outcome(&root, work_item_id, &snapshot),
        probe_summary,
        repository_id: contract.repository_id.clone(),
        work_item_id: work_item_id.into(),
        state: OutcomeState::Verified,
        decision_state: Some(DecisionState::Green),
        summary: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.".into(),
        acceptance_results: contract.acceptance_criteria.clone(),
        unknowns: vec!["user_visible_benefit_not_declared".into()],
        evidence_refs: vec![evidence_ref],
        human_benefit_report: HumanBenefitReport {
            state: OutcomeState::Unknown,
            user_visible_changes: Vec::new(),
            affected_users: Vec::new(),
            unknowns: vec!["user_visible_benefit_not_declared".into()],
            evidence_refs: vec![format!(".ai/evidence/{work_item_id}.verification.json")],
        },
        task_outcome_report: Some(task_report.clone()),
        failed_gate: None,
        recovery_condition: None,
        recovery_decision: None,
        historical_status: None,
        governance_reasons: Vec::new(),
        finalization: None,
    };
    let mut outcome = serde_json::to_value(&outcome_v2).map_err(|error| ObserverError::State {
        path: active.join(format!("{work_item_id}.outcome.json")),
        message: error.to_string(),
    })?;
    outcome["protocolVersion"] = serde_json::json!(1);
    outcome["workItemId"] = serde_json::json!(work_item_id);
    outcome["state"] = serde_json::json!("finish_ready");
    outcome["verification"] = serde_json::json!({
        "status": "verified",
        "required": true,
        "evidencePath": format!(".ai/evidence/{work_item_id}.verification.json"),
    });
    outcome["evidenceDigest"] = cockpit_protocol::digest_json(&evidence)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/evidence"),
            message: error.to_string(),
        })?
        .to_string()
        .into();
    outcome["taskReportDigest"] = task_report_digest.to_string().into();
    outcome["taskReportMarkdownDigest"] = task_report_markdown_digest.to_string().into();
    outcome["createdAt"] = timestamp.clone().into();
    if let Some((report, markdown)) = prepared_report {
        let events_path = &prior_artifacts[3].0;
        let current_events = prior_artifacts[3].1.as_deref();
        let original_events = if let Some(plan) = plan {
            plan.original_events(events_path, current_events)?
        } else {
            current_events
        };
        let existing = original_events
            .map(|bytes| {
                super::super::validate_task_outcome_events_bytes(
                    events_path,
                    bytes,
                    &contract.repository_id,
                    work_item_id,
                )
            })
            .transpose()?
            .unwrap_or_default();
        let event_time = saved_event_time.unwrap_or_else(now);
        let rows = super::super::prepare_task_outcome_events(
            events_path,
            existing,
            super::super::TaskOutcomeEventSubject {
                repository_id: &contract.repository_id,
                work_item_id,
            },
            &task_report,
            replace_reports,
            &event_time,
            Some(projection_binding),
        )?;
        let encode = |value: &serde_json::Value| {
            serde_json::to_string_pretty(value).map_err(|error| ObserverError::State {
                path: active.clone(),
                message: error.to_string(),
            })
        };
        let report = String::from_utf8(report).map_err(|error| ObserverError::State {
            path: active.clone(),
            message: error.to_string(),
        })?;
        let runtime = current_runtime.expect("prospective Runtime");
        let draft = [report, markdown, encode(&outcome)?, encode(&summary)?];
        if let Some(plan) = plan {
            return plan.publish_native(
                lifecycle_lock,
                runtime,
                caller,
                &draft,
                original_events,
                &rows,
            );
        }
        let plan = super::super::lifecycle_lock_guard::ordinary_finish::Plan::create(
            lifecycle_lock,
            runtime,
            &snapshot,
            super::super::lifecycle_lock_guard::ordinary_finish::PlanInput {
                receipt_time: timestamp,
                event_time,
                draft: draft.clone(),
                events: rows.clone(),
                inspected: std::array::from_fn(|index| {
                    if index < prior_artifacts.len() {
                        prior_artifacts[index].1.as_deref()
                    } else {
                        Some(summary_predecessor.as_slice())
                    }
                }),
                expected_contract: &contract_hash,
                expected_evidence: &evidence,
            },
        )?;
        return plan.publish_native(
            lifecycle_lock,
            runtime,
            caller,
            &draft,
            original_events,
            &rows,
        );
    }
    if let Err(error) = atomic_json(&prior_artifacts[2].0, &outcome) {
        atomic_json(&summary_path, &original_summary)?;
        restore_finish_artifacts(&prior_artifacts)?;
        return Err(error);
    }
    if let Err(error) = super::super::append_task_outcome_events_with_binding(
        &root,
        &contract,
        &task_report,
        retry_recovery_pending || verification_recovery_reconciled,
        Some(projection_binding),
    ) {
        atomic_json(&summary_path, &original_summary)?;
        restore_finish_artifacts(&prior_artifacts)?;
        return Err(error);
    }
    Ok(LifecycleReceipt {
        work_item_id: work_item_id.into(),
        state: ActiveWorkItemSummaryState::FinishReady.as_str().into(),
        timestamp,
        start_advisory: None,
        cleanup_discovery: None,
    })
}

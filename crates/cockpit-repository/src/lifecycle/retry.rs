use super::*;

#[path = "retry_summary_rule.rs"]
mod retry_summary_rule;

use retry_summary_rule::work_item_retry_summary_route;

pub(super) fn preserve_task_outcome_projection_predecessor(
    root: &Path,
    work_item_id: &str,
    summary: &mut serde_json::Value,
) -> Result<(), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let paths = [
        active.join(format!("{work_item_id}.task-report.json")),
        active.join(format!("{work_item_id}.task-report.md")),
        active.join(format!("{work_item_id}.outcome.json")),
    ];
    let present = paths
        .iter()
        .map(|path| optional_regular_artifact(path, "Task Outcome predecessor"))
        .collect::<Result<Vec<_>, _>>()?;
    super::super::validate_task_outcome_projection_predecessors(
        summary,
        &active.join(format!("{work_item_id}.summary.json")),
    )?;
    let facts = summary
        .get("lifecycleFacts")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| ObserverError::State {
            path: active.join(format!("{work_item_id}.summary.json")),
            message: "Summary lifecycleFacts is missing or invalid".into(),
        })?;
    let finish_binding_value = facts.get("taskOutcomeProjectionFinishBinding");
    let has_finish_binding_declaration = finish_binding_value.is_some();
    let finish_binding_value = finish_binding_value.unwrap_or(&serde_json::Value::Null);
    let events_path = active.join(format!("{work_item_id}.events.jsonl"));
    let has_events = optional_regular_artifact(&events_path, "Task Outcome events")?;
    let events = if has_events {
        let bytes = super::super::read_governance_bytes(&events_path).map_err(|source| {
            ObserverError::Read {
                path: events_path.clone(),
                source,
            }
        })?;
        super::super::validate_task_outcome_events_bytes(
            &events_path,
            &bytes,
            &repository_id(root).to_string(),
            work_item_id,
        )?
    } else {
        Vec::new()
    };
    let completed_event = events
        .iter()
        .rev()
        .find(|event| event.event_type == "completed");
    let has_completion_event_declaration = completed_event.is_some()
        || events
            .iter()
            .any(|event| event.projection_binding.is_some());
    let is_current_finish = has_finish_binding_declaration;

    if !is_current_finish && has_completion_event_declaration {
        let already_preserved = completed_event
            .and_then(|event| event.projection_binding.as_ref())
            .is_some_and(|event_binding| {
                facts
                    .get("taskOutcomeProjectionPredecessors")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|predecessors| {
                        predecessors.iter().any(|value| {
                            serde_json::from_value::<
                                cockpit_protocol::TaskOutcomeProjectionPredecessor,
                            >(value.clone())
                            .is_ok_and(|predecessor| {
                                predecessor.finish_binding.as_ref() == Some(event_binding)
                            })
                        })
                    })
            });
        if already_preserved {
            return Ok(());
        }
        return Err(ObserverError::State {
            path: events_path,
            message:
                "completion event exists without its fixed finish binding and preserved predecessor"
                    .into(),
        });
    }
    if !is_current_finish {
        return Ok(());
    }
    if present.iter().all(|value| !value) {
        return Err(ObserverError::State {
            path: active,
            message: "finish-bound predecessor Task Outcome projection artifacts are missing"
                .into(),
        });
    }
    if present.iter().any(|value| !value) {
        return Err(ObserverError::State {
            path: active,
            message: "cannot preserve an incomplete predecessor Task Outcome projection".into(),
        });
    }
    let policy = if summary["taskOutcomeProjectionPolicy"].is_null() {
        None
    } else {
        Some(
            serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPolicy>(
                summary["taskOutcomeProjectionPolicy"].clone(),
            )
            .map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: format!("predecessor Task Outcome projection policy is invalid: {error}"),
            })?,
        )
    };
    let finish_binding = if is_current_finish {
        Some(
            serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionFinishBinding>(
                finish_binding_value.clone(),
            )
            .map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: format!("predecessor Task Outcome finish binding is invalid: {error}"),
            })?,
        )
    } else {
        None
    };
    let json =
        super::super::read_governance_bytes(&paths[0]).map_err(|source| ObserverError::Read {
            path: paths[0].clone(),
            source,
        })?;
    let markdown =
        super::super::read_governance_bytes(&paths[1]).map_err(|source| ObserverError::Read {
            path: paths[1].clone(),
            source,
        })?;
    let outcome =
        super::super::read_governance_bytes(&paths[2]).map_err(|source| ObserverError::Read {
            path: paths[2].clone(),
            source,
        })?;
    if let Some(binding) = &finish_binding {
        let completion_event_binding =
            completed_event.and_then(|event| event.projection_binding.as_ref());
        if completion_event_binding != Some(binding) {
            return Err(ObserverError::State {
                path: events_path,
                message: "finish-bound predecessor has no matching completion event binding".into(),
            });
        }
        let policy = policy.as_ref().ok_or_else(|| ObserverError::State {
            path: paths[0].clone(),
            message: "predecessor finish binding exists without its projection policy".into(),
        })?;
        let policy_digest =
            cockpit_protocol::digest_json(policy).map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: error.to_string(),
            })?;
        let outcome_value: serde_json::Value =
            serde_json::from_slice(&outcome).map_err(|error| ObserverError::State {
                path: paths[2].clone(),
                message: format!("predecessor Outcome is invalid: {error}"),
            })?;
        if binding.projection_policy_digest != policy_digest
            || binding.task_report_json_digest != Digest::sha256_bytes(&json)
            || binding.task_report_markdown_digest != Digest::sha256_bytes(&markdown)
            || outcome_value["taskReportDigest"] != binding.task_report_json_digest.to_string()
            || outcome_value["taskReportMarkdownDigest"]
                != binding.task_report_markdown_digest.to_string()
        {
            return Err(ObserverError::State {
                path: paths[0].clone(),
                message: "predecessor Task Outcome bytes do not match their finish binding".into(),
            });
        }
    }
    let decode = |bytes: Vec<u8>, path: &Path| {
        String::from_utf8(bytes).map_err(|error| ObserverError::State {
            path: path.to_path_buf(),
            message: format!("predecessor Task Outcome bytes are not UTF-8: {error}"),
        })
    };
    let predecessor = cockpit_protocol::TaskOutcomeProjectionPredecessor {
        schema_version: 1,
        policy,
        finish_binding,
        task_report_json_utf8: decode(json, &paths[0])?,
        task_report_markdown_utf8: decode(markdown, &paths[1])?,
        outcome_json_utf8: decode(outcome, &paths[2])?,
    };
    let facts = summary
        .get_mut("lifecycleFacts")
        .and_then(serde_json::Value::as_object_mut)
        .ok_or_else(|| ObserverError::State {
            path: paths[0].clone(),
            message: "Summary lifecycleFacts is not an object".into(),
        })?;
    let history = facts
        .entry("taskOutcomeProjectionPredecessors")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .ok_or_else(|| ObserverError::State {
            path: paths[0].clone(),
            message: "Task Outcome predecessor history must be an array".into(),
        })?;
    let already_preserved = history.iter().any(|value| {
        serde_json::from_value::<cockpit_protocol::TaskOutcomeProjectionPredecessor>(value.clone())
            .is_ok_and(|existing| existing == predecessor)
    });
    if !already_preserved {
        history.push(
            serde_json::to_value(predecessor).map_err(|error| ObserverError::State {
                path: paths[0].clone(),
                message: error.to_string(),
            })?,
        );
    }
    Ok(())
}

pub(super) fn prepare_retry_summary(
    summary_path: &Path,
    mut summary: serde_json::Value,
    relative_decision_path: String,
    decision_digest: &Digest,
    current_contract: &Digest,
    refreshed_at: String,
) -> Result<serde_json::Value, ObserverError> {
    let state = summary["state"].as_str().unwrap_or_default();
    let active_state = ActiveWorkItemSummaryState::from_wire(state);
    let checkpointed = active_state == Some(ActiveWorkItemSummaryState::Checkpointed);
    let finish_ready = active_state == Some(ActiveWorkItemSummaryState::FinishReady);
    let finish_retry_admitted = finish_ready
        && summary["checkpointCount"] == serde_json::json!(1)
        && (matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
            || summary["failedGate"]
                .as_str()
                .is_some_and(|gate| gate.starts_with("finish.")));
    let (prepare, reset_finish) =
        work_item_retry_summary_route!(checkpointed, finish_ready, finish_retry_admitted);
    if !prepare {
        let message = if finish_ready {
            "retry recovery requires one checkpoint and either a non-red preflight result or a failed finish.lifecycle transition".into()
        } else {
            format!("retry recovery requires finish_ready state, got {state}")
        };
        return Err(ObserverError::State {
            path: summary_path.into(),
            message,
        });
    }
    if reset_finish {
        summary["state"] = ActiveWorkItemSummaryState::Checkpointed.as_str().into();
        summary["updatedAt"] = refreshed_at.into();
    }
    if let Some(entries) = summary
        .get_mut("checkpointEvidence")
        .and_then(serde_json::Value::as_array_mut)
    {
        entries.retain(|entry| {
            entry.get("stage").and_then(serde_json::Value::as_str) != Some("before_finish")
        });
    }
    if let Some(object) = summary.as_object_mut() {
        object.remove("failedGate");
        object.remove("recoveryCondition");
        object.remove("outcomeState");
    }
    summary["recoveryRetryPending"] = serde_json::json!(true);
    summary["recoveryRetryDecisionPath"] = relative_decision_path.into();
    summary["recoveryRetryDecisionDigest"] = decision_digest.to_string().into();
    summary["recoveryRetryContractDigest"] = current_contract.to_string().into();
    Ok(summary)
}

pub(super) fn versioned_recovery_path(decisions: &Path, id: &str, digest: &Digest) -> PathBuf {
    let digest = digest.to_string();
    decisions.join(format!(
        "{id}.recovery.{}.json",
        digest.trim_start_matches("sha256:")
    ))
}

fn retry_json_digest(path: &Path, value: &serde_json::Value) -> Result<Digest, ObserverError> {
    cockpit_protocol::digest_json(value)
        .map_err(|e| recovery_decision_error(path, "retry_digest_invalid", e))
}

struct RetryFiles<'a> {
    root: &'a Path,
    id: &'a str,
    summary: &'a Path,
    receipt: &'a Path,
    contract: &'a Path,
}

impl RetryFiles<'_> {
    fn prepare(
        &self,
        mut predecessor: serde_json::Value,
        decision: &serde_json::Value,
        updated_at: String,
    ) -> Result<(serde_json::Value, Vec<u8>), ObserverError> {
        let bytes = serde_json::to_vec(&predecessor)
            .map_err(|e| recovery_decision_error(self.summary, "predecessor_summary_invalid", e))?;
        if matches!(
            predecessor["state"]
                .as_str()
                .and_then(ActiveWorkItemSummaryState::from_wire),
            Some(
                ActiveWorkItemSummaryState::Checkpointed | ActiveWorkItemSummaryState::FinishReady
            )
        ) {
            preserve_task_outcome_projection_predecessor(self.root, self.id, &mut predecessor)?;
        }
        let mut summary = prepare_retry_summary(
            self.summary,
            predecessor,
            repository_relative_path(self.root, self.receipt),
            &retry_json_digest(self.receipt, decision)?,
            &contract_digest(self.contract)?,
            updated_at,
        )?;
        summary["recoveryRetryCommit"] =
            serde_json::json!({ "receipt": decision, "predecessorBytes": bytes.len() });
        Ok((summary, bytes))
    }
}

pub(super) fn project_committed_retry(
    guard: &super::super::LifecycleLockGuard,
    root: &Path,
    id: &str,
    contract_path: &Path,
    summary_path: &Path,
    request: &RecoveryDecisionReceipt,
    (runtime, caller): super::super::RepositoryVerificationTaskContext<'_>,
) -> Result<Option<serde_json::Value>, ObserverError> {
    if summary_path.parent() != Some(root.join(".ai/work-items/active").as_path()) {
        return Ok(None);
    }
    let summary = read_json(summary_path)?;
    let decision = serde_json::to_value(request)
        .map_err(|e| recovery_decision_error(summary_path, "candidate_schema_invalid", e))?;
    if summary["recoveryRetryPending"] != true
        || summary["state"].as_str() != Some(ActiveWorkItemSummaryState::Checkpointed.as_str())
        || summary["recoveryRetryCommit"].get("receipt") != Some(&decision)
    {
        return Ok(None);
    }
    let digest = retry_json_digest(summary_path, &decision)?;
    let decisions = root.join(".ai/decisions");
    let canonical = decisions.join(format!("{id}.recovery.json"));
    let path = match fs::symlink_metadata(&canonical) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => canonical,
        Ok(meta) if meta.is_file() => versioned_recovery_path(&decisions, id, &digest),
        Ok(_) => return Ok(None),
        Err(source) => {
            return Err(ObserverError::Read {
                path: canonical,
                source,
            });
        }
    };
    if summary["recoveryRetryDecisionPath"] != repository_relative_path(root, &path)
        || summary["recoveryRetryDecisionDigest"] != digest.to_string()
        || summary["recoveryRetryContractDigest"] != contract_digest(contract_path)?.to_string()
    {
        return Ok(None);
    }
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Ok(_) => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    let selection = retry_json_digest(summary_path, &summary)?;
    let size = summary["recoveryRetryCommit"]["predecessorBytes"]
        .as_u64()
        .ok_or_else(|| {
            recovery_decision_error(
                summary_path,
                "retry_predecessor_invalid",
                "missing committed predecessor length",
            )
        })?;
    let predecessor = guard.read_retry_predecessor(&selection, size)?;
    validate_recovery_bindings(
        root,
        id,
        request,
        Some(runtime),
        contract_path,
        RecoveryPredecessor::Admitted {
            path: summary_path,
            summary: predecessor.clone(),
        },
    )?;
    let files = RetryFiles {
        root,
        id,
        summary: summary_path,
        receipt: &path,
        contract: contract_path,
    };
    let (expected, _) = files.prepare(
        predecessor,
        &decision,
        summary["updatedAt"].as_str().unwrap_or_default().to_owned(),
    )?;
    if expected != summary {
        return Err(recovery_decision_error(
            summary_path,
            "retry_projection_mismatch",
            "current retry transition differs from its committed Summary",
        ));
    }
    require_recovery_decision_authority(root, id, request, runtime, caller)?;
    guard.project_retry_receipt(&path, &decision)?;
    Ok(Some(decision))
}

pub(super) fn publish_retry_decision(
    guard: &super::super::LifecycleLockGuard,
    root: &Path,
    work_item_id: &str,
    contract_path: &Path,
    summary_path: &Path,
    decision_path: &Path,
    decision: &serde_json::Value,
) -> Result<(), ObserverError> {
    if summary_path.parent() != Some(root.join(".ai/work-items/active").as_path()) {
        return Err(ObserverError::State {
            path: summary_path.into(),
            message: "retry recovery requires an active Work Item Summary".into(),
        });
    }
    let files = RetryFiles {
        root,
        id: work_item_id,
        summary: summary_path,
        receipt: decision_path,
        contract: contract_path,
    };
    let (bound, predecessor) = files.prepare(read_json(summary_path)?, decision, now())?;
    let selection = retry_json_digest(summary_path, &bound)?;
    guard.retain_retry_predecessor(&selection, &predecessor)?;
    #[cfg(test)]
    retry_write_point(RetryWritePoint::Prepared);
    guard.require_subject(root, work_item_id)?;
    guard.discard_verification_stages()?;
    let bytes = serde_json::to_vec_pretty(&bound).map_err(|error| ObserverError::State {
        path: summary_path.to_path_buf(),
        message: error.to_string(),
    })?;
    guard.publish_single_verification_file(
        super::super::lifecycle_lock_guard::VerificationFile::Summary,
        &bytes,
    )?;
    #[cfg(test)]
    retry_write_point(RetryWritePoint::Bound);
    guard.project_retry_receipt(decision_path, decision)?;
    #[cfg(test)]
    retry_write_point(RetryWritePoint::Committed);
    Ok(())
}

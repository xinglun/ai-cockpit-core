use super::*;

pub(crate) fn validate_contract_amendment_revalidation_ready(
    root: &Path,
    work_item_id: &str,
    summary: &serde_json::Value,
) -> Result<(), ObserverError> {
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let checkpoint_count = summary
        .get("checkpointCount")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_default();
    if checkpoint_count == 0 {
        return Ok(());
    }
    let Some(evidence) = summary
        .get("checkpointEvidence")
        .and_then(serde_json::Value::as_array)
    else {
        for (field, message) in [
            (
                "checkpointContractDigest",
                "contract amendment requires a legacy checkpoint Contract digest",
            ),
            (
                "checkpointRepositorySnapshotDigest",
                "contract amendment requires a legacy checkpoint snapshot digest",
            ),
            (
                "checkpointAt",
                "contract amendment requires a legacy checkpoint timestamp",
            ),
        ] {
            if summary
                .get(field)
                .and_then(serde_json::Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
            {
                return Err(ObserverError::State {
                    path: summary_path,
                    message: message.into(),
                });
            }
        }
        if checkpoint_count != 1 {
            return Err(ObserverError::State {
                path: summary_path,
                message: "contract amendment requires exactly one legacy checkpoint".into(),
            });
        }
        return Ok(());
    };
    let before_edit = evidence
        .iter()
        .find(|entry| entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_edit"))
        .cloned()
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "contract amendment requires a before_edit checkpoint".into(),
        })?;
    serde_json::from_value::<CheckpointEvidence>(before_edit).map_err(|error| {
        ObserverError::State {
            path: summary_path.clone(),
            message: format!("before_edit checkpoint is malformed: {error}"),
        }
    })?;
    if evidence.iter().any(|entry| {
        entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_finish")
    }) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "contract amendment after before_finish requires a recovery Work Item".into(),
        });
    }
    Ok(())
}

pub fn revalidate_contract_amendment(
    root: &Path,
    work_item_id: &str,
    reason: &str,
) -> Result<serde_json::Value, ObserverError> {
    revalidate_contract_amendment_with_scope(root, work_item_id, reason, None)
}

pub(crate) struct KnowledgeScopeRevision<'a> {
    pub before: &'a serde_json::Value,
    pub after: &'a serde_json::Value,
    pub before_contract: &'a Digest,
    pub after_contract: &'a Digest,
    pub sequence: u64,
}

pub(crate) fn revalidate_contract_amendment_with_scope(
    root: &Path,
    work_item_id: &str,
    reason: &str,
    scope: Option<KnowledgeScopeRevision<'_>>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if reason.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "contract amendment reason must not be empty".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let contract = read_contract(&contract_path)?;
    let mut summary = read_json(&summary_path)?;
    let scenario_projection_repaired =
        synchronize_scenario_coverage_projection(&contract, &mut summary);
    if !summary
        .get("checkpointEvidence")
        .is_some_and(serde_json::Value::is_array)
    {
        let legacy_contract_hash = summary
            .get("checkpointContractDigest")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires a legacy checkpoint Contract digest".into(),
            })?;
        let legacy_snapshot_digest = summary
            .get("checkpointRepositorySnapshotDigest")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires a legacy checkpoint snapshot digest".into(),
            })?;
        let recorded_at = summary
            .get("checkpointAt")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires a legacy checkpoint timestamp".into(),
            })?;
        if summary["checkpointCount"] != serde_json::json!(1) {
            return Err(ObserverError::State {
                path: summary_path.clone(),
                message: "contract amendment requires exactly one legacy checkpoint".into(),
            });
        }
        summary["checkpointEvidence"] = serde_json::json!([{
            "schemaVersion": 1,
            "repositoryId": repository_id(&root),
            "workItemId": work_item_id,
            "stage": "before_edit",
            "recorded": true,
            "contractHash": legacy_contract_hash,
            "repositorySnapshotDigest": legacy_snapshot_digest,
            "acceptanceCount": contract.acceptance_criteria.len(),
            "unknownCount": contract.unknowns.len(),
            "requiredChecks": 0,
            "requiredChecksPassed": 0,
            "recordedAt": recorded_at,
        }]);
    }
    let evidence = summary
        .get("checkpointEvidence")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "contract amendment requires typed checkpointEvidence".into(),
        })?;
    let before_edit = evidence
        .iter()
        .find(|entry| entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_edit"))
        .cloned()
        .ok_or_else(|| ObserverError::State {
            path: summary_path.clone(),
            message: "contract amendment requires a before_edit checkpoint".into(),
        })?;
    let before_edit: CheckpointEvidence =
        serde_json::from_value(before_edit).map_err(|error| ObserverError::State {
            path: summary_path.clone(),
            message: format!("before_edit checkpoint is malformed: {error}"),
        })?;
    if evidence.iter().any(|entry| {
        entry.get("stage").and_then(serde_json::Value::as_str) == Some("before_finish")
    }) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "contract amendment after before_finish requires a recovery Work Item".into(),
        });
    }
    let amendment_hashes = evidence
        .iter()
        .filter(|entry| {
            entry.get("stage").and_then(serde_json::Value::as_str)
                == Some("contract_amendment_revalidation")
        })
        .map(|entry| {
            serde_json::from_value::<CheckpointEvidence>(entry.clone()).map_err(|error| {
                ObserverError::State {
                    path: summary_path.clone(),
                    message: format!("contract amendment checkpoint is malformed: {error}"),
                }
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let previous_contract_hash = amendment_hashes
        .last()
        .map(|entry| entry.contract_hash.clone())
        .unwrap_or_else(|| before_edit.contract_hash.clone());
    let current_contract_hash = contract_digest(&contract_path)?.to_string();
    if current_contract_hash == previous_contract_hash {
        if scenario_projection_repaired {
            atomic_json(&summary_path, &summary)?;
            return Ok(serde_json::json!({
                "schemaVersion": 1,
                "repositoryId": repository_id(&root),
                "workItemId": work_item_id,
                "stage": "contract_amendment_projection_reconciliation",
                "recorded": true,
                "contractHash": current_contract_hash,
                "reason": reason.trim(),
                "recordedAt": now(),
            }));
        }
        return Err(ObserverError::State {
            path: contract_path,
            message: "contract amendment must change Contract bytes".into(),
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
    let required_checks = checkpoint_required_check_names(&contract);
    let required_checks_passed = checkpoint_passed_check_count(&contract, &summary);
    let verification_started =
        contract_amendment_verification_started(&root, work_item_id, &summary);
    let record = serde_json::json!({
        "schemaVersion": 1,
        "repositoryId": repository_id(&root),
        "workItemId": work_item_id,
        "stage": "contract_amendment_revalidation",
        "recorded": true,
        "contractHash": current_contract_hash.clone(),
        "repositorySnapshotDigest": snapshot_digest(&snapshot)?,
        "acceptanceCount": contract.acceptance_criteria.len(),
        "unknownCount": contract.unknowns.len(),
        "requiredChecks": required_checks.len(),
        "requiredChecksPassed": 0,
        "originalBeforeEditContractHash": before_edit.contract_hash,
        "previousContractHash": previous_contract_hash,
        "reason": reason.trim(),
        "verificationStarted": verification_started,
        "invalidatedRequiredChecks": if verification_started { required_checks.clone() } else { Vec::new() },
        "requiredChecksPassedAtAmendment": if verification_started { Some(required_checks_passed) } else { None },
        "recordedAt": now(),
    });
    let entries = summary
        .get_mut("checkpointEvidence")
        .and_then(serde_json::Value::as_array_mut)
        .expect("checkpointEvidence was validated as an array");
    entries.push(record.clone());
    if summary["state"].as_str() == Some(ActiveWorkItemSummaryState::FinishReady.as_str()) {
        preserve_task_outcome_projection_predecessor(&root, work_item_id, &mut summary)?;
        summary["state"] = ActiveWorkItemSummaryState::Checkpointed.as_str().into();
        if let Some(object) = summary.as_object_mut() {
            object.remove("failedGate");
            object.remove("recoveryCondition");
            object.remove("outcomeState");
        }
    }
    if let Some(scope) = scope {
        super::super::execution_checklist::stage_knowledge_scope_recommendation(
            &mut summary,
            scope.before,
            scope.after,
            scope.before_contract,
            scope.after_contract,
            scope.sequence,
        );
    }
    summary["preflightState"] = "not_run".into();
    summary["verificationInvalidatedByContractAmendment"] = serde_json::json!({
        "contractHash": current_contract_hash,
        "invalidatedRequiredChecks": if verification_started { required_checks } else { Vec::new() },
        "recordedAt": now(),
    });
    if verification_started {
        summary["verification"] = serde_json::json!([]);
    }
    if summary["recoveryRetryPending"] == serde_json::json!(true) {
        summary["recoveryRetryContractDigest"] = serde_json::json!(current_contract_hash);
    }
    atomic_json(&summary_path, &summary)?;
    Ok(record)
}

pub(crate) fn contract_amendment_verification_started(
    root: &Path,
    work_item_id: &str,
    summary: &serde_json::Value,
) -> bool {
    let formal_evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    summary
        .get("verification")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                matches!(
                    entry.get("result").and_then(serde_json::Value::as_str),
                    Some("passed" | "failed" | "warning" | "blocked")
                )
            })
        })
        || fs::symlink_metadata(&formal_evidence_path).is_ok()
}

pub fn amend_work_item_contract(
    root: &Path,
    work_item_id: &str,
    input: &serde_json::Value,
    reason: &str,
) -> Result<serde_json::Value, ObserverError> {
    let executable = std::env::current_exe().map_err(|source| ObserverError::Read {
        path: PathBuf::from("current-executable"),
        source,
    })?;
    let executable_bytes =
        super::super::read_governance_bytes(&executable).map_err(|source| ObserverError::Read {
            path: executable.clone(),
            source,
        })?;
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(&executable_bytes),
    };
    amend_work_item_contract_with_runtime(root, work_item_id, input, reason, &runtime)
}

pub fn amend_work_item_contract_with_runtime(
    root: &Path,
    work_item_id: &str,
    input: &serde_json::Value,
    reason: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let typed_request =
        crate::contract_amendment::typed_request_from_value(input).map_err(|error| {
            ObserverError::State {
                path: root.join(".ai/work-items/active"),
                message: format!("invalid typed Contract amendment request: {error}"),
            }
        })?;
    let effective_reason = typed_request
        .as_ref()
        .map_or_else(|| reason.to_owned(), |request| request.reason.clone());
    if effective_reason.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "contract amendment reason must not be empty".into(),
        });
    }
    if typed_request
        .as_ref()
        .is_some_and(|request| !reason.trim().is_empty() && reason.trim() != request.reason.trim())
    {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "typed request reason conflicts with the amendment reason argument".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_json(&path)?;
    let is_legacy = typed_request.is_none();
    let request = match typed_request {
        Some(request) => request,
        None => crate::contract_amendment::legacy_request_from_value(
            &contract,
            input,
            &effective_reason,
        )
        .map_err(|message| ObserverError::State {
            path: path.clone(),
            message,
        })?,
    };
    let legacy_input_digest = if is_legacy {
        Some(
            cockpit_protocol::digest_json(&serde_json::json!({
                "input": input,
                "reason": effective_reason,
            }))
            .map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?,
        )
    } else {
        None
    };
    let receipt = crate::contract_amendment::apply_work_item_contract_amendment_with_legacy_input(
        &root,
        work_item_id,
        &request,
        runtime,
        legacy_input_digest,
    )?;
    let mut value = serde_json::to_value(receipt).map_err(|error| ObserverError::State {
        path,
        message: error.to_string(),
    })?;
    value["stage"] = serde_json::json!(if value["checkpointed"] == serde_json::json!(true) {
        "contract_amendment_revalidation"
    } else {
        "pre_checkpoint_contract_declaration"
    });
    value["recorded"] = serde_json::json!(true);
    value["contractHash"] = value["newContractDigest"].clone();
    Ok(value)
}

pub fn apply_work_item_contract_amendment(
    root: &Path,
    work_item_id: &str,
    request: &cockpit_protocol::ContractAmendmentRequest,
    runtime: &RuntimeContext,
) -> Result<crate::contract_amendment::ContractAmendmentReceipt, ObserverError> {
    crate::contract_amendment::apply_work_item_contract_amendment(
        root,
        work_item_id,
        request,
        runtime,
    )
}

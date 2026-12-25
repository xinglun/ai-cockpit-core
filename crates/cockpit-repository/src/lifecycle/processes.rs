use super::*;

#[path = "process_cleanup_projection_rule.rs"]
mod process_cleanup_projection_rule;

use process_cleanup_projection_rule::{
    process_cleanup_may_contact_owner, process_cleanup_projection_allowed,
};

pub(crate) const ACTIVE_PROCESS_CLEANUP_SCOPE: &str = "active_work_item";

fn active_process_cleanup_path(root: &Path, path: &Path) -> bool {
    path.starts_with(root.join(".ai/work-items/active"))
}

pub(crate) fn work_item_artifact_path(
    root: &Path,
    work_item_id: &str,
    suffix: &str,
) -> Result<PathBuf, ObserverError> {
    work_item_artifact_path_optional(root, work_item_id, suffix)?.ok_or_else(|| {
        ObserverError::State {
            path: root.join(".ai/work-items"),
            message: format!("Work Item artifact not found: {work_item_id}.{suffix}"),
        }
    })
}

pub(crate) fn record_process_start(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    node_id: &str,
    runtime_digest: &str,
    process_id: u32,
) -> Result<(), ObserverError> {
    let guard = acquire_lifecycle_lock(root, work_item_id)?;
    guard.require_subject(root, work_item_id)?;
    let path = work_item_artifact_path(root, work_item_id, "summary.json")?;
    if !path.starts_with(root.join(".ai/work-items/active")) {
        return Err(ObserverError::State {
            path,
            message: "cannot record a process in an archived Summary".into(),
        });
    }
    let mut summary = read_json(&path)?;
    if summary["workItemId"] != work_item_id
        || summary["repositoryId"] != repository_id(root).to_string()
    {
        return Err(ObserverError::State {
            path,
            message: "process Summary identity mismatch".into(),
        });
    }
    let object = summary
        .as_object_mut()
        .ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "process Summary must be an object".into(),
        })?;
    let ledger = object
        .entry("processCleanup")
        .or_insert_with(|| serde_json::json!({"schemaVersion": 1, "entries": []}));
    let entries = ledger["entries"]
        .as_array_mut()
        .ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "invalid process Summary entries".into(),
        })?;
    if entries.iter().any(|entry| {
        entry["executionId"].as_str() == Some(execution_id)
            && entry["nodeId"].as_str() == Some(node_id)
    }) {
        return Err(ObserverError::State {
            path,
            message: "duplicate process start observation".into(),
        });
    }
    entries.push(serde_json::json!({
        "executionId": execution_id, "nodeId": node_id, "runtimeDigest": runtime_digest,
        "processId": process_id, "platform": std::env::consts::OS,
        "platformIdentity": null, "identityStrength": "numeric_pid_only", "startedAt": now(),
        "state": "started", "directChildReaped": false,
    }));
    summary["updatedAt"] = now().into();
    atomic_json(&path, &summary)
}

pub(crate) fn record_process_results(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    records: &[cockpit_verification::VerificationExecutionRecord],
) -> Result<(), ObserverError> {
    if !records.iter().any(|record| record.spawned) {
        return Ok(());
    }
    let guard = acquire_lifecycle_lock(root, work_item_id)?;
    guard.require_subject(root, work_item_id)?;
    let path = work_item_artifact_path(root, work_item_id, "summary.json")?;
    if !path.starts_with(root.join(".ai/work-items/active")) {
        return Err(ObserverError::State {
            path,
            message: "cannot update an archived process Summary".into(),
        });
    }
    let mut summary = read_json(&path)?;
    if summary["workItemId"] != work_item_id
        || summary["repositoryId"] != repository_id(root).to_string()
    {
        return Err(ObserverError::State {
            path,
            message: "process Summary identity mismatch".into(),
        });
    }
    let entries = summary["processCleanup"]["entries"]
        .as_array_mut()
        .ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "process Summary entries unavailable".into(),
        })?;
    for record in records.iter().filter(|record| record.spawned) {
        let entry = entries
            .iter_mut()
            .find(|entry| {
                entry["executionId"].as_str() == Some(execution_id)
                    && entry["nodeId"].as_str() == Some(record.node_id.as_str())
            })
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "spawned process has no Summary start".into(),
            })?;
        let reaped = (!record.timed_out
            && (record.exit_code.is_some() || record.termination_signal.is_some()))
            || crate::bound_linux_timeout_wait(record);
        if entry["directChildReaped"] == true && !reaped {
            continue;
        }
        entry["state"] = if reaped {
            "direct_child_reaped"
        } else {
            "unknown"
        }
        .into();
        entry["directChildReaped"] = reaped.into();
        entry["unmanagedDescendantsUnproved"] = record.unmanaged_descendants_unproved.into();
        entry["observedAt"] = now().into();
        entry["cleanupUncertainty"] =
            serde_json::to_value(&record.cleanup_uncertainty).map_err(|error| {
                ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                }
            })?;
    }
    summary["updatedAt"] = now().into();
    atomic_json(&path, &summary)
}

pub fn work_item_process_cleanup_report(
    root: &Path,
    work_item_id: &str,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let path = work_item_artifact_path(&root, work_item_id, "summary.json")?;
    let summary = read_json(&path)?;
    if summary["workItemId"] != work_item_id
        || summary["repositoryId"] != repository_id(&root).to_string()
    {
        return Err(ObserverError::State {
            path,
            message: "process Summary identity mismatch".into(),
        });
    }
    let ledger = summary.get("processCleanup");
    let entries = ledger.and_then(|ledger| ledger["entries"].as_array());
    let unresolved = entries.map_or(0, |entries| {
        entries
            .iter()
            .filter(|entry| entry["state"] != "direct_child_reaped")
            .count()
    });
    let state = if ledger.is_none() {
        "not_recorded"
    } else if entries.is_none() || unresolved > 0 {
        "unknown"
    } else if entries.is_some_and(Vec::is_empty) {
        "no_recorded_processes"
    } else {
        "direct_children_reaped"
    };
    let active = active_process_cleanup_path(&root, &path);
    let (evidence_scope, message) = if active {
        (
            ACTIVE_PROCESS_CLEANUP_SCOPE,
            "Historical numeric PIDs cannot authorize signaling or reaping; unresolved entries require owner evidence.",
        )
    } else {
        (
            "archived_local_observation",
            "Archived entries preserve what the original host observed. They do not authorize owner contact, cleanup, resource reuse, or a new execution.",
        )
    };
    Ok(serde_json::json!({
        "workItemId": work_item_id,
        "evidenceScope": evidence_scope,
        "state": state,
        "unresolvedCount": unresolved,
        "ownersContacted": 0,
        "entries": entries.cloned().unwrap_or_default(),
        "action": "no_owned_child_handle_in_separate_process",
        "descendantClosure": "unknown",
        "message": message,
    }))
}

pub fn work_item_process_cleanup_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    let authorization = super::super::task_authorization::require_task_caller(
        root,
        work_item_id,
        "process_cleanup",
        runtime,
        caller,
    );
    let caller_authorized = authorization.is_ok();
    authorization?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let original = work_item_process_cleanup_report(&root, work_item_id)?;
    let summary_path = work_item_artifact_path(&root, work_item_id, "summary.json")?;
    if !process_cleanup_may_contact_owner!(
        active_process_cleanup_path(&root, &summary_path),
        caller_authorized
    ) {
        return Ok(original);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut contacted = 0_usize;
    if let Some(entries) = original["entries"].as_array() {
        for entry in entries {
            if entry["state"] == "direct_child_reaped" || Instant::now() >= deadline {
                continue;
            }
            let (Some(execution_id), Some(node_id), Some(process_id)) = (
                entry["executionId"].as_str(),
                entry["nodeId"].as_str(),
                entry["processId"]
                    .as_u64()
                    .and_then(|value| u32::try_from(value).ok()),
            ) else {
                continue;
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            let response = cockpit_verification::request_process_cleanup_from_owner(
                &root,
                work_item_id,
                execution_id,
                node_id,
                process_id,
                remaining,
            );
            let Some(response) = response else {
                continue;
            };
            contacted += 1;
            let bound_reply_reports_reaped = response["state"] == "direct_child_reaped";
            if !bound_reply_reports_reaped {
                continue;
            }
            let guard = acquire_lifecycle_lock(&root, work_item_id)?;
            guard.require_subject(&root, work_item_id)?;
            let mut summary = read_json(&summary_path)?;
            if summary["workItemId"] != work_item_id
                || summary["repositoryId"] != repository_id(&root).to_string()
            {
                return Err(ObserverError::State {
                    path: summary_path,
                    message: "process Summary identity mismatch".into(),
                });
            }
            let Some(current) = summary["processCleanup"]["entries"]
                .as_array_mut()
                .and_then(|entries| {
                    entries.iter_mut().find(|current| {
                        process_cleanup_projection_allowed!(
                            bound_reply_reports_reaped,
                            current["executionId"].as_str(),
                            execution_id,
                            current["nodeId"].as_str(),
                            node_id,
                            current["processId"].as_u64(),
                            u64::from(process_id)
                        )
                    })
                })
            else {
                continue;
            };
            current["state"] = "direct_child_reaped".into();
            current["directChildReaped"] = true.into();
            current["observedAt"] = now().into();
            current["cleanupResponse"] = response;
            summary["updatedAt"] = now().into();
            atomic_json(&summary_path, &summary)?;
        }
    }
    let mut report = work_item_process_cleanup_report(&root, work_item_id)?;
    report["action"] = "bounded_owned_child_request".into();
    report["ownersContacted"] = serde_json::json!(contacted);
    Ok(report)
}

pub(super) fn work_item_artifact_path_optional(
    root: &Path,
    work_item_id: &str,
    suffix: &str,
) -> Result<Option<PathBuf>, ObserverError> {
    for phase in ["active", "archive"] {
        let path = root
            .join(".ai/work-items")
            .join(phase)
            .join(format!("{work_item_id}.{suffix}"));
        if fs::symlink_metadata(&path).is_ok() {
            if !is_regular_non_symlink(&path)? {
                return Err(ObserverError::State {
                    path,
                    message: "Work Item artifact must be a regular non-symlink file".into(),
                });
            }
            return Ok(Some(path));
        }
    }
    Ok(None)
}

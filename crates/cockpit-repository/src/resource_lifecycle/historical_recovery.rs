use super::{
    Command, Contract, Digest, HistoricalFinalizationKind, HistoricalFinalizationRecoveryReceipt,
    MAX_EXTERNAL_EVIDENCE_BYTES, ObserverError, Path, PathBuf, ResourceFinalizationDisposition,
    ResourceFinalizationPullRequestState, ResourceFinalizationReceipt, RuntimeContext,
    acquire_lifecycle_lock, archived_contract_digest, atomic_json,
    close_decision_is_valid_for_status, effective_resource_context, fs, git_text,
    infer_legacy_shared_worktree_retained, is_regular_non_symlink, load_recovery_decision,
    parse_resource_finalization_receipt, read_json, read_resource_finalization_receipt,
    record_resource_finalization_bytes_locked, recovery_successor_resolves_pending_close,
    reject_duplicate_json_keys, repository_id, repository_relative_path,
    require_resource_task_caller, resolve_resource_finalization_head,
    resource_finalization_decision_path, validate_historical_finalization_recovery,
    validate_resource_finalization_receipt_for, validate_work_item_id,
};

pub(crate) fn closed_finalization_projection_kind(
    root: &Path,
    work_item_id: &str,
    receipt: &ResourceFinalizationReceipt,
    receipt_path: &Path,
    receipt_digest: &Digest,
    sequence: u64,
    repository_id: &str,
) -> Option<&'static str> {
    if !close_decision_is_valid_for_status(root, work_item_id, repository_id) {
        return None;
    }
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let close = read_json(&close_path).ok()?;
    if close.get("resourceFinalizationSequence")?.as_u64()? != sequence
        || close.get("resourceFinalizationHeadPath")?.as_str()?
            != repository_relative_path(root, receipt_path)
        || close.get("resourceFinalizationHeadDigest")?.as_str()? != receipt_digest.to_string()
    {
        return None;
    }
    if close.get("historicalRevalidation").is_some()
        && let Ok(Some(recovery)) = load_recovery_decision(root, work_item_id, None)
        && recovery.predecessor_finalization_contract_digest.as_ref()
            == receipt.contract_digest.as_ref()
        && historical_revalidation_close_matches(
            root,
            work_item_id,
            repository_id,
            &close,
            &recovery,
        )
    {
        return Some("contract_amendment_revalidation");
    }
    if close.get("historicalRevalidation").is_some() {
        return None;
    }
    if matches!(
        receipt.result.disposition,
        ResourceFinalizationDisposition::Retained
    ) && receipt.before.branch == receipt.after.branch
        && receipt.before.worktree == receipt.after.worktree
    {
        Some("shared_worktree_retained")
    } else {
        Some("legacy_runtime")
    }
}

pub(crate) fn historical_revalidation_close_matches(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
    close: &serde_json::Value,
    recovery: &cockpit_protocol::RecoveryDecisionReceipt,
) -> bool {
    let Some(historical) = close.get("historicalRevalidation") else {
        return false;
    };
    recovery.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
        && historical["state"] == "current_successor_revalidated"
        && historical["assurance"] == "historical_low"
        && historical["originalEvidencePreserved"] == true
        && recovery.successor_work_item_id.as_deref() == historical["successorWorkItemId"].as_str()
        && historical_digest_matches(
            historical,
            "historicalContractDigest",
            &recovery.predecessor_contract_digest,
        )
        && recovery
            .current_contract_digest
            .as_ref()
            .is_some_and(|digest| {
                historical_digest_matches(historical, "currentContractDigest", digest)
            })
        && recovery
            .predecessor_verification_evidence_digest
            .as_ref()
            .is_some_and(|digest| {
                historical_digest_matches(
                    historical,
                    "historicalVerificationEvidenceDigest",
                    digest,
                )
            })
        && recovery
            .predecessor_archive_manifest_digest
            .as_ref()
            .is_some_and(|digest| {
                historical_digest_matches(historical, "archiveManifestDigest", digest)
            })
        && recovery_successor_resolves_pending_close(root, work_item_id, repository_id)
}

pub(crate) fn historical_finalization_recovery_at_close(
    root: &Path,
    work_item_id: &str,
    receipt: &ResourceFinalizationReceipt,
    contract: &Contract,
    close: &serde_json::Value,
) -> Result<Option<HistoricalFinalizationRecoveryReceipt>, ObserverError> {
    let path = historical_finalization_recovery_path(root, work_item_id);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    let invalid = || ObserverError::State {
        path: path.clone(),
        message: "historical finalization recovery has no bound close Runtime identity".into(),
    };
    if !path.canonicalize().is_ok_and(|path| path.starts_with(root)) {
        return Err(ObserverError::State {
            path,
            message: "historical finalization recovery must belong to the same repository".into(),
        });
    }
    let runtime_version = close["runtimeVersion"]
        .as_str()
        .filter(|version| !version.trim().is_empty())
        .ok_or_else(invalid)?;
    let runtime_digest = close["runtimeDigest"]
        .as_str()
        .and_then(|digest| digest.parse::<Digest>().ok())
        .ok_or_else(invalid)?;
    let recovery = read_historical_finalization_recovery(&path)?;
    validate_historical_finalization_recovery_binding(
        root,
        work_item_id,
        &recovery,
        receipt,
        contract,
        &path,
        &RuntimeContext {
            runtime_version: runtime_version.to_owned(),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
            runtime_digest,
        },
    )?;
    Ok(Some(recovery))
}

fn historical_digest_matches(
    historical: &serde_json::Value,
    field: &str,
    expected: &Digest,
) -> bool {
    historical
        .get(field)
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
        .is_some_and(|actual| actual == *expected)
}

pub(crate) fn ensure_resource_finalization_base_binding(
    receipt: &ResourceFinalizationReceipt,
    contract: &Contract,
    path: &Path,
) -> Result<(), ObserverError> {
    if let Some(contract_base_revision) = receipt.contract_base_revision.as_deref() {
        if contract_base_revision != contract.base_revision {
            return Err(ObserverError::State {
                path: path.into(),
                message: format!(
                    "resource finalization Contract base revision binding does not match the archived Contract base revision: expected {}, receipt has {}",
                    contract.base_revision, contract_base_revision
                ),
            });
        }
        return Ok(());
    }
    if receipt.pull_request.base_revision == contract.base_revision {
        return Ok(());
    }
    let direct_merge = receipt.historical.as_ref().filter(|historical| {
        matches!(
            historical.kind,
            cockpit_protocol::HistoricalFinalizationKind::DirectMergeNoPr
        )
    });
    if let Some(historical) = direct_merge {
        if historical.contract_base_revision.as_deref() == Some(contract.base_revision.as_str()) {
            return Ok(());
        }
        return Err(ObserverError::State {
            path: path.into(),
            message: format!(
                "historical direct-merge Contract base mismatch: receipt must bind historical.contractBaseRevision={} while pullRequest.baseRevision remains the real merge first parent ({})",
                contract.base_revision, receipt.pull_request.base_revision
            ),
        });
    }
    Err(ObserverError::State {
        path: path.into(),
        message: "resource finalization pull request base revision does not match the archived Contract base revision".into(),
    })
}

pub(crate) fn validate_historical_finalization(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    path: &Path,
) -> Result<(), ObserverError> {
    let Some(historical) = receipt.historical.as_ref() else {
        return Ok(());
    };
    match historical.kind {
        HistoricalFinalizationKind::SharedWorktreeRetained => {
            let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
                path: root.into(),
                source,
            })?;
            let worktree = fs::canonicalize(&receipt.worktree.path).map_err(|source| {
                ObserverError::State {
                    path: path.into(),
                    message: format!("historical shared worktree is not present: {source}"),
                }
            })?;
            if worktree != root || receipt.worktree.branch != receipt.branch.name {
                return Err(ObserverError::State {
                    path: path.into(),
                    message: "historical shared-worktree receipt is not bound to the primary repository worktree".into(),
                });
            }
        }
        HistoricalFinalizationKind::DirectMergeNoPr => {
            let merge_commit = receipt
                .historical
                .as_ref()
                .and_then(|value| value.merge_commit.as_deref())
                .ok_or_else(|| ObserverError::State {
                    path: path.into(),
                    message: "historical direct-merge receipt is missing merge commit".into(),
                })?;
            let observation = git_text(root, &["rev-list", "--parents", "-n", "1", merge_commit])
                .ok_or_else(|| ObserverError::State {
                path: path.into(),
                message: "historical direct-merge commit is not present in this repository".into(),
            })?;
            let parts = observation.split_whitespace().collect::<Vec<_>>();
            let parents = receipt
                .historical
                .as_ref()
                .map(|value| {
                    value
                        .merge_parents
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if parts.first().copied() != Some(merge_commit)
                || parts.get(1..).unwrap_or_default() != parents.as_slice()
                || parents.len() < 2
            {
                return Err(ObserverError::State {
                    path: path.into(),
                    message: "historical direct-merge commit parents do not match Git".into(),
                });
            }
            let base = receipt
                .historical
                .as_ref()
                .map(|value| value.base_revision.as_str())
                .unwrap_or_default();
            if parents.first().copied() != Some(base) {
                return Err(ObserverError::State {
                    path: path.into(),
                    message: format!(
                        "historical direct-merge base must equal Git's first parent: expected {}, receipt has {}",
                        parents.first().copied().unwrap_or("<missing>"),
                        base
                    ),
                });
            }
            let ancestor = Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["merge-base", "--is-ancestor", base, merge_commit])
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
            if !ancestor {
                return Err(ObserverError::State {
                    path: path.into(),
                    message: "historical direct-merge base is not an ancestor of merge commit"
                        .into(),
                });
            }
        }
        HistoricalFinalizationKind::LegacyRuntime => {}
    }
    Ok(())
}

pub(super) fn historical_finalization_recovery_path(root: &Path, work_item_id: &str) -> PathBuf {
    root.join(".ai/decisions")
        .join(format!("{work_item_id}.finalize-recovery.json"))
}

fn read_historical_finalization_recovery(
    path: &Path,
) -> Result<HistoricalFinalizationRecoveryReceipt, ObserverError> {
    if !is_regular_non_symlink(path)? {
        return Err(ObserverError::State {
            path: path.into(),
            message: "historical finalization recovery must be a regular non-symlink file".into(),
        });
    }
    let bytes = crate::read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    if bytes.len() > MAX_EXTERNAL_EVIDENCE_BYTES {
        return Err(ObserverError::State {
            path: path.into(),
            message: "historical finalization recovery exceeds the bounded size limit".into(),
        });
    }
    reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
        path: path.into(),
        message: format!("invalid historical finalization recovery JSON: {message}"),
    })?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("invalid historical finalization recovery JSON: {error}"),
        })?;
    serde_json::from_value(value).map_err(|error| ObserverError::State {
        path: path.into(),
        message: format!("invalid historical finalization recovery: {error}"),
    })
}

fn validate_historical_finalization_recovery_binding(
    root: &Path,
    work_item_id: &str,
    recovery: &HistoricalFinalizationRecoveryReceipt,
    receipt: &ResourceFinalizationReceipt,
    contract: &Contract,
    recovery_path: &Path,
    current_runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    validate_historical_finalization_recovery(recovery).map_err(|error| ObserverError::State {
        path: recovery_path.into(),
        message: error.to_string(),
    })?;
    let expected_repository_id = repository_id(root).to_string();
    if recovery.work_item_id != work_item_id
        || recovery.repository_id != expected_repository_id
        || receipt.work_item_id != work_item_id
        || receipt.repository_id != expected_repository_id
    {
        return Err(ObserverError::State {
            path: recovery_path.into(),
            message: "historical finalization recovery repository or Work Item identity mismatch"
                .into(),
        });
    }
    let expected_path = repository_relative_path(
        root,
        &resource_finalization_decision_path(root, work_item_id),
    );
    if recovery.predecessor_path != expected_path {
        return Err(ObserverError::State {
            path: recovery_path.into(),
            message: "historical finalization recovery predecessor path mismatch".into(),
        });
    }
    let predecessor_path = root.join(&recovery.predecessor_path);
    let predecessor_value =
        serde_json::to_value(receipt).map_err(|error| ObserverError::State {
            path: predecessor_path.clone(),
            message: error.to_string(),
        })?;
    let predecessor_digest =
        cockpit_protocol::digest_json(&predecessor_value).map_err(|error| {
            ObserverError::State {
                path: predecessor_path.clone(),
                message: error.to_string(),
            }
        })?;
    if recovery.predecessor_receipt_digest != predecessor_digest {
        return Err(ObserverError::State {
            path: recovery_path.into(),
            message: "historical finalization recovery predecessor digest mismatch".into(),
        });
    }
    if recovery.base_revision != contract.base_revision
        || receipt.pull_request.base_revision != contract.base_revision
    {
        return Err(ObserverError::State {
            path: recovery_path.into(),
            message: "historical finalization recovery base revision mismatch".into(),
        });
    }
    if recovery.runtime_version != current_runtime.runtime_version
        || recovery.runtime_digest != current_runtime.runtime_digest
    {
        return Err(ObserverError::State {
            path: recovery_path.into(),
            message: "historical finalization recovery Runtime identity does not match the executing Runtime".into(),
        });
    }
    if receipt.runtime_version == current_runtime.runtime_version
        && receipt.runtime_digest == current_runtime.runtime_digest
    {
        return Err(ObserverError::State {
            path: recovery_path.into(),
            message: "historical finalization recovery requires an older predecessor Runtime"
                .into(),
        });
    }
    match recovery.historical_kind {
        HistoricalFinalizationKind::SharedWorktreeRetained => {
            if !matches!(
                receipt.result.disposition,
                ResourceFinalizationDisposition::Retained
            ) {
                return Err(ObserverError::State {
                    path: recovery_path.into(),
                    message: "shared-worktree historical recovery requires retained disposition"
                        .into(),
                });
            }
            let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
                path: root.into(),
                source,
            })?;
            let worktree = fs::canonicalize(&receipt.worktree.path).map_err(|source| {
                ObserverError::State {
                    path: recovery_path.into(),
                    message: format!("historical shared worktree is not present: {source}"),
                }
            })?;
            if worktree != root || receipt.worktree.branch != receipt.branch.name {
                return Err(ObserverError::State {
                    path: recovery_path.into(),
                    message: "historical shared-worktree recovery is not bound to the primary repository worktree".into(),
                });
            }
        }
        HistoricalFinalizationKind::DirectMergeNoPr => {
            return Err(ObserverError::State {
                path: recovery_path.into(),
                message: "direct-merge history must be recorded as a complete historical finalization receipt, not a reclassification of a PR receipt".into(),
            });
        }
        HistoricalFinalizationKind::LegacyRuntime => {
            if let Err(reason) = validate_legacy_runtime_candidate(receipt) {
                return Err(ObserverError::State {
                    path: recovery_path.into(),
                    message: format!("legacy-runtime recovery is not applicable: {reason}"),
                });
            }
        }
    }
    Ok(())
}

fn validate_legacy_runtime_candidate(
    receipt: &ResourceFinalizationReceipt,
) -> Result<(), &'static str> {
    if let Some(historical) = receipt.historical.as_ref()
        && !matches!(historical.kind, HistoricalFinalizationKind::LegacyRuntime)
    {
        return Err("the predecessor historical classification does not match legacy_runtime");
    }
    if receipt.pull_request.number == 0 {
        return Err("a real merged pull request number is required");
    }
    if receipt.pull_request.merge_commit.is_none() {
        return Err("a merge commit is required");
    }
    if !matches!(
        receipt.before.pull_request,
        ResourceFinalizationPullRequestState::Merged
    ) || !matches!(
        receipt.after.pull_request,
        ResourceFinalizationPullRequestState::Merged
    ) {
        return Err(
            "the predecessor must prove merged pull-request state before and after finalization",
        );
    }
    Ok(())
}

pub(super) fn load_historical_finalization_recovery(
    root: &Path,
    work_item_id: &str,
    receipt: &ResourceFinalizationReceipt,
    contract: &Contract,
    current_runtime: &RuntimeContext,
) -> Result<Option<HistoricalFinalizationRecoveryReceipt>, ObserverError> {
    let path = historical_finalization_recovery_path(root, work_item_id);
    if fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    let recovery = read_historical_finalization_recovery(&path)?;
    validate_historical_finalization_recovery_binding(
        root,
        work_item_id,
        &recovery,
        receipt,
        contract,
        &path,
        current_runtime,
    )?;
    Ok(Some(recovery))
}

pub fn record_historical_finalization_recovery(
    root: &Path,
    work_item_id: &str,
    input_path: &Path,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    record_historical_finalization_recovery_with_caller(
        root,
        work_item_id,
        input_path,
        runtime,
        None,
    )
}

pub fn record_historical_finalization_recovery_with_caller(
    root: &Path,
    work_item_id: &str,
    input_path: &Path,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let lifecycle_guard = acquire_lifecycle_lock(&root, work_item_id)?;
    require_resource_task_caller(
        &root,
        work_item_id,
        "record_finalization",
        runtime,
        caller,
        None,
    )?;
    let (contract, contract_digest) = archived_contract_digest(&root, work_item_id)?;
    let expected_resource_context = effective_resource_context(&root, work_item_id, &contract)?;
    let predecessor_path = resource_finalization_decision_path(&root, work_item_id);
    if fs::symlink_metadata(&predecessor_path).is_err() {
        let input_bytes = crate::legacy_closeout_source::read_input_bytes(input_path)?;
        #[cfg(test)]
        super::input_capture_tests::after_capture();
        if let Ok(candidate) = parse_resource_finalization_receipt(input_path, &input_bytes)
            && matches!(
                candidate.historical.as_ref().map(|value| &value.kind),
                Some(HistoricalFinalizationKind::DirectMergeNoPr)
            )
        {
            #[cfg(test)]
            super::input_capture_tests::after_classification();
            return record_resource_finalization_bytes_locked(
                &root,
                work_item_id,
                input_path,
                &input_bytes,
                runtime,
                &lifecycle_guard,
                None,
            );
        }
        return Err(ObserverError::State {
            path: predecessor_path,
            message: "historical finalization recovery requires an existing predecessor; for a first-record direct merge use a complete direct_merge_no_pr receipt".into(),
        });
    }
    let receipt = read_resource_finalization_receipt(&predecessor_path)?;
    validate_resource_finalization_receipt_for(
        &receipt,
        &contract.repository_id,
        work_item_id,
        Some(&contract_digest),
        expected_resource_context.as_ref(),
    )
    .map_err(|error| ObserverError::State {
        path: predecessor_path.clone(),
        message: error.to_string(),
    })?;
    let recovery = read_historical_finalization_recovery(input_path)?;
    validate_historical_finalization_recovery_binding(
        &root,
        work_item_id,
        &recovery,
        &receipt,
        &contract,
        input_path,
        runtime,
    )?;
    let recovery_path = historical_finalization_recovery_path(&root, work_item_id);
    let value = serde_json::to_value(&recovery).map_err(|error| ObserverError::State {
        path: recovery_path.clone(),
        message: error.to_string(),
    })?;
    if fs::symlink_metadata(&recovery_path).is_ok() {
        if !is_regular_non_symlink(&recovery_path)? {
            return Err(ObserverError::State {
                path: recovery_path,
                message: "historical finalization recovery destination is not a regular file"
                    .into(),
            });
        }
        let existing = read_json(&recovery_path)?;
        if existing == value {
            return Ok(serde_json::json!({
                "workItemId": work_item_id,
                "state": "idempotent",
                "path": repository_relative_path(&root, &recovery_path)
            }));
        }
        return Err(ObserverError::State {
            path: recovery_path,
            message: "historical finalization recovery already exists with different content"
                .into(),
        });
    }
    atomic_json(&recovery_path, &value)?;
    Ok(serde_json::json!({
        "workItemId": work_item_id,
        "state": "recorded",
        "historicalKind": recovery.historical_kind,
        "assurance": recovery.assurance,
        "path": repository_relative_path(&root, &recovery_path)
    }))
}

pub fn historical_finalization_recovery_plan(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    merge_commit: Option<&str>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let repository_id = repository_id(&root).to_string();
    let mut result = serde_json::json!({
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "state": "needs_human_review",
        "writesRepositoryState": false,
        "humanInputRequired": ["authoritySource", "reason", "decidedAt"],
    });

    let archived_contract = archived_contract_digest(&root, work_item_id).ok();
    if let Some((contract, digest)) = archived_contract.as_ref() {
        result["contractDigest"] = digest.to_string().into();
        result["contractBaseRevision"] = contract.base_revision.clone().into();
        if let Some(context) = contract.resource_context.as_ref() {
            result["contractResourceContext"] =
                serde_json::to_value(context).map_err(|error| ObserverError::State {
                    path: root.clone(),
                    message: error.to_string(),
                })?;
        }
    }

    if let Ok((receipt, path, digest, sequence)) =
        resolve_resource_finalization_head(&root, work_item_id)
    {
        let contract = archived_contract_digest(&root, work_item_id).ok();
        if matches!(
            receipt
                .historical
                .as_ref()
                .map(|historical| &historical.kind),
            Some(HistoricalFinalizationKind::LegacyRuntime)
        ) && let Err(reason) = validate_legacy_runtime_candidate(&receipt)
        {
            return Err(ObserverError::State {
                path: path.clone(),
                message: format!("legacy-runtime recovery is not applicable: {reason}"),
            });
        }
        let kind = receipt
            .historical
            .as_ref()
            .map(|historical| match historical.kind {
                HistoricalFinalizationKind::SharedWorktreeRetained => "shared_worktree_retained",
                HistoricalFinalizationKind::DirectMergeNoPr => "direct_merge_no_pr",
                HistoricalFinalizationKind::LegacyRuntime => "legacy_runtime",
            })
            .or_else(|| {
                contract.as_ref().and_then(|(contract, _)| {
                    infer_legacy_shared_worktree_retained(&root, &receipt, contract)
                        .then_some("shared_worktree_retained")
                })
            });
        let kind = kind.or_else(|| {
            validate_legacy_runtime_candidate(&receipt)
                .is_ok()
                .then_some("legacy_runtime")
        });
        let stale = receipt.runtime_version != runtime.runtime_version
            || receipt.runtime_digest != runtime.runtime_digest;
        let closed = stale
            && contract.as_ref().is_some_and(|(contract, _)| {
                closed_finalization_projection_kind(
                    &root,
                    work_item_id,
                    &receipt,
                    &path,
                    &digest,
                    sequence,
                    &contract.repository_id,
                )
                .is_some()
            });
        result["predecessorPath"] = repository_relative_path(&root, &path).into();
        result["predecessorDigest"] = digest.to_string().into();
        result["sequence"] = sequence.into();
        result["predecessorRuntimeVersion"] = receipt.runtime_version.clone().into();
        result["predecessorRuntimeDigest"] = receipt.runtime_digest.to_string().into();
        result["historicalKind"] = kind
            .map(serde_json::Value::from)
            .unwrap_or(serde_json::Value::Null);
        result["baseRevision"] = receipt.pull_request.base_revision.clone().into();
        if closed {
            result["state"] = "already_closed_historical".into();
            result["assurance"] = "historical_low".into();
            result["humanInputRequired"] = serde_json::json!([]);
        } else if !stale {
            result["state"] = "current_runtime_no_recovery_required".into();
            result["humanInputRequired"] = serde_json::json!([]);
        } else if let Some(kind) = kind {
            result["suggestedRecovery"] = serde_json::json!({
                "kind": "historical_finalization_recovery",
                "historicalKind": kind,
                "assurance": "historical_low",
                "workItemId": work_item_id,
                "repositoryId": repository_id,
                "predecessorPath": repository_relative_path(&root, &path),
                "predecessorReceiptDigest": digest,
                "baseRevision": receipt.pull_request.base_revision,
                "runtimeVersion": runtime.runtime_version,
                "runtimeDigest": runtime.runtime_digest,
            });
        }
        return Ok(result);
    }

    let Some(merge_commit) = merge_commit else {
        result["state"] = "predecessor_missing_or_unreadable".into();
        result["safeAction"] =
            "provide a real merge commit for historical direct-merge inspection".into();
        return Ok(result);
    };
    let parents = git_text(&root, &["rev-list", "--parents", "-n", "1", merge_commit])
        .ok_or_else(|| ObserverError::State {
            path: root.clone(),
            message: "cannot inspect historical direct-merge commit".into(),
        })?
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if parents.len() < 3 {
        return Err(ObserverError::State {
            path: root,
            message: "historical direct-merge commit must have at least two parents".into(),
        });
    }
    result["state"] = "direct_merge_candidate".into();
    result["historicalKind"] = "direct_merge_no_pr".into();
    result["assurance"] = "historical_low".into();
    result["mergeCommit"] = merge_commit.into();
    result["mergeParents"] =
        serde_json::to_value(&parents[1..]).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    result["baseRevision"] = parents[1].clone().into();
    let head_revision = parents[2].clone();
    result["knownFacts"] = serde_json::json!({
        "schemaVersion": 1,
        "workItemId": work_item_id,
        "repositoryId": repository_id,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "contractBaseRevision": archived_contract
            .as_ref()
            .map(|(contract, _)| contract.base_revision.clone()),
        "pullRequest": {
            "number": 0,
            "url": format!("historical://direct-merge/{merge_commit}"),
            "headRevision": head_revision,
            "baseRevision": parents[1],
            "mergeCommit": merge_commit
        },
        "historical": {
            "kind": "direct_merge_no_pr",
            "assurance": "historical_low",
            "baseRevision": parents[1],
            "mergeCommit": merge_commit,
            "mergeParents": &parents[1..]
        }
    });
    if let Some((contract, _)) = archived_contract.as_ref() {
        result["knownFacts"]["historical"]["contractBaseRevision"] =
            contract.base_revision.clone().into();
    }
    if let Some((_, digest)) = archived_contract.as_ref() {
        result["knownFacts"]["contractDigest"] = digest.to_string().into();
    }
    if let Some((contract, _)) = archived_contract.as_ref()
        && let Some(context) = contract.resource_context.as_ref()
        && !context.is_provisional()
    {
        result["knownFacts"]["pullRequest"]["baseBranch"] = context.base_branch.clone().into();
        result["knownFacts"]["pullRequest"]["baseRemote"] = context.base_remote.clone().into();
    }
    let historical_url = format!("historical://direct-merge/{merge_commit}");
    let context = archived_contract
        .as_ref()
        .and_then(|(contract, _)| contract.resource_context.as_ref())
        .filter(|context| !context.is_provisional());
    let mut human_input_required = vec![
        "actor".to_owned(),
        "authoritySource".to_owned(),
        "reason".to_owned(),
        "timestamp".to_owned(),
    ];
    let mut suggested_receipt = serde_json::json!({
        "schemaVersion": 1,
        "receiptId": format!("historical-direct-merge-{work_item_id}-{merge_commit}"),
        "operationId": format!("historical-direct-merge-operation-{merge_commit}"),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "pullRequest": {
            "number": 0,
            "url": historical_url,
            "headRevision": parents[2],
            "baseBranch": "unknown",
            "baseRemote": "unknown",
            "baseRevision": parents[1],
            "mergeCommit": merge_commit
        },
        "provider": "historical",
        "branch": {
            "name": "unknown",
            "remote": "unknown",
            "headRevision": parents[2]
        },
        "worktree": {
            "worktreeId": "unknown",
            "path": "unknown",
            "branch": "unknown",
            "headRevision": parents[2]
        },
        "before": {
            "pullRequest": "merged",
            "branch": "unknown",
            "worktree": "unknown"
        },
        "after": {
            "pullRequest": "merged",
            "branch": "unknown",
            "worktree": "unknown"
        },
        "result": {
            "disposition": "retained",
            "failureCodes": [],
            "unknownCodes": ["historical_resource_state_unknown"]
        },
        "historical": {
            "kind": "direct_merge_no_pr",
            "assurance": "historical_low",
            "baseRevision": parents[1],
            "mergeCommit": merge_commit,
            "mergeParents": &parents[1..],
            "contractBaseRevision": archived_contract
                .as_ref()
                .map(|(contract, _)| contract.base_revision.clone())
        },
        "workItemId": work_item_id,
        "repositoryId": repository_id
    });
    if let Some(context) = context {
        suggested_receipt["pullRequest"]["baseBranch"] = context.base_branch.clone().into();
        suggested_receipt["pullRequest"]["baseRemote"] = context.base_remote.clone().into();
        suggested_receipt["branch"] = serde_json::json!({
            "name": context.branch,
            "remote": context.base_remote,
            "headRevision": parents[2]
        });
        suggested_receipt["worktree"] = serde_json::json!({
            "worktreeId": format!("historical-direct-merge-{merge_commit}"),
            "path": context.worktree,
            "branch": context.branch,
            "headRevision": parents[2]
        });
        suggested_receipt["resourceContext"] = serde_json::json!({
            "branch": context.branch,
            "worktree": context.worktree,
            "baseBranch": context.base_branch,
            "baseRemote": context.base_remote,
            "provider": "historical",
            "pullRequest": historical_url,
        });
    } else {
        human_input_required.extend([
            "pullRequest.baseBranch".to_owned(),
            "pullRequest.baseRemote".to_owned(),
            "resourceContext".to_owned(),
            "branch.name".to_owned(),
            "branch.remote".to_owned(),
            "worktree.worktreeId".to_owned(),
            "worktree.path".to_owned(),
            "worktree.branch".to_owned(),
        ]);
    }
    result["humanInputRequired"] = human_input_required.into();
    result["suggestedReceipt"] = suggested_receipt;
    if let Some((_, digest)) = archived_contract.as_ref() {
        result["suggestedReceipt"]["contractDigest"] = digest.to_string().into();
    }
    Ok(result)
}

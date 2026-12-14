use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
pub(crate) mod cleanup_observation;
mod gitlab_finalization;

use super::status_projection;
use super::{
    MAX_EXTERNAL_EVIDENCE_BYTES, ObserverError, acquire_lifecycle_lock, atomic_json,
    close_decision_is_valid_for_status, contract_digest, discover_worktree_layout,
    finalization_observation_error, git_text, infer_legacy_shared_worktree_retained,
    is_regular_non_symlink, load_recovery_decision, now, read_contract, read_json,
    recovery_decision_error, recovery_successor_resolves_pending_close, reject_duplicate_json_keys,
    repository_id, repository_readiness, repository_relative_path,
    set_resource_context_on_active_contract, valid_git_object_id, validate_work_item_id,
    verify_archive_manifest,
};
use cockpit_core::Digest;
use cockpit_protocol::{
    Contract, DelegatedEvidenceReceipt, EvidenceAssurance, EvidenceValidity, FinalizationErrorCode,
    HistoricalFinalizationKind, HistoricalFinalizationRecoveryReceipt, PostMergeSyncEvidence,
    PostMergeSyncRemoteBranchState, ResourceFinalizationContext, ResourceFinalizationDisposition,
    ResourceFinalizationPullRequestState, ResourceFinalizationReceipt,
    ResourceFinalizationTransitionReceipt, RuntimeContext,
    validate_historical_finalization_recovery, validate_resource_finalization_context,
    validate_resource_finalization_receipt_for, validate_resource_finalization_replay,
    validate_resource_finalization_transition,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ArchivedResourceContextBinding {
    schema_version: u32,
    operation: String,
    work_item_id: String,
    repository_id: String,
    contract_digest: Digest,
    archive_manifest_digest: Digest,
    resource_context: ResourceFinalizationContext,
    runtime_version: String,
    runtime_digest: Digest,
    recorded_at: String,
}

pub fn plan_resource_finalization(
    root: &Path,
    work_item_id: &str,
    context: &ResourceFinalizationContext,
) -> Result<serde_json::Value, ObserverError> {
    plan_resource_finalization_internal(root, work_item_id, context, None, None)
}

pub fn plan_resource_finalization_with_runtime(
    root: &Path,
    work_item_id: &str,
    context: &ResourceFinalizationContext,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    plan_resource_finalization_with_caller(root, work_item_id, context, runtime, None)
}

pub fn plan_resource_finalization_with_caller(
    root: &Path,
    work_item_id: &str,
    context: &ResourceFinalizationContext,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    plan_resource_finalization_internal(root, work_item_id, context, Some(runtime), caller)
}

fn plan_resource_finalization_internal(
    root: &Path,
    work_item_id: &str,
    context: &ResourceFinalizationContext,
    runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    match runtime {
        Some(runtime) => require_resource_task_caller(
            &root,
            work_item_id,
            "finalize_resources",
            runtime,
            caller,
            Some(context),
        )?,
        None => super::task_authorization::reject_legacy_task_write(&root, work_item_id)?,
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if fs::symlink_metadata(&contract_path).is_err() {
        return plan_archived_resource_finalization(&root, work_item_id, context, runtime);
    }
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let contract = read_contract(&contract_path)?;
    let summary = read_json(&summary_path)?;
    if super::task_authorization::task_policy_configured(&root, work_item_id)?
        && contract.resource_context.as_ref() != Some(context)
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "task_authorization_archive_before_resource_binding: append a reviewed target after archive without changing the owner Contract".into(),
        });
    }
    if !matches!(
        summary["state"].as_str().and_then(SummaryState::from_wire),
        Some(SummaryState::ImplementationActive | SummaryState::Checkpointed)
    ) {
        return Err(ObserverError::State {
            path: summary_path,
            message: "finalize-plan must run before verification/finish_ready; changing resource context after the verification cycle would invalidate lifecycle evidence".into(),
        });
    }
    if let Some(existing) = &contract.resource_context
        && existing != context
        && !existing.is_provisional()
    {
        return Err(ObserverError::State {
            path: contract_path,
            message:
                "resource finalization context is already bound; use the same context for replay"
                    .into(),
        });
    }
    let retry_pending = summary["recoveryRetryPending"] == serde_json::json!(true);
    let retry_binding_valid = if retry_pending {
        let recovery = load_recovery_decision(&root, work_item_id, None)?;
        if recovery
            .as_ref()
            .is_none_or(|decision| decision.decision != "retry")
        {
            return Err(recovery_decision_error(
                root.join(".ai/decisions"),
                "retry_binding_missing",
                "pending retry cannot be advanced by finalize-plan without its exact recovery receipt",
            ));
        }
        true
    } else {
        false
    };
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    let changes_identity = contract.resource_context.as_ref() != Some(context);
    let has_verification_evidence = fs::symlink_metadata(&evidence_path).is_ok();
    if changes_identity && has_verification_evidence && !retry_binding_valid {
        return Err(ObserverError::State {
            path: contract_path,
            message:
                "finalize-plan must run before verification; changing resource context now requires an explicit Contract revalidation"
                    .into(),
        });
    }
    if summary["state"].as_str() == Some(SummaryState::FinishReady.as_str())
        && fs::symlink_metadata(&evidence_path).is_ok()
        && contract.resource_context.as_ref() != Some(context)
    {
        return Err(ObserverError::State {
            path: evidence_path,
            message: "finalize-plan must run before verification evidence is recorded; re-run verify after changing the context".into(),
        });
    }
    let checkpoint_count =
        summary["checkpointCount"]
            .as_u64()
            .ok_or_else(|| ObserverError::State {
                path: summary_path.clone(),
                message: "resource binding requires a valid checkpoint count".into(),
            })?;
    let has_before_edit = summary["checkpointEvidence"]
        .as_array()
        .is_some_and(|items| items.iter().any(|v| v["stage"] == "before_edit"));
    let has_legacy_checkpoint = summary["checkpointEvidence"].is_null()
        && summary["checkpointContractDigest"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
        && summary["checkpointRepositorySnapshotDigest"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
        && summary["checkpointAt"]
            .as_str()
            .is_some_and(|v| !v.is_empty());
    if (summary["state"].as_str() == Some(SummaryState::Checkpointed.as_str())
        && (checkpoint_count != 1 || (!has_before_edit && !has_legacy_checkpoint)))
        || (summary["state"].as_str() == Some(SummaryState::ImplementationActive.as_str())
            && (checkpoint_count != 0 || has_before_edit))
    {
        return Err(ObserverError::State {
            path: summary_path.clone(),
            message: "resource binding checkpoint projection is inconsistent".into(),
        });
    }
    if checkpoint_count == 0 {
        let history =
            super::contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?;
        if !history.is_empty() {
            if changes_identity {
                return Err(ObserverError::State {path: summary_path.clone(),message:"uncheckpointed resource binding after amendment requires supported continuity".into()});
            }
            super::contract_amendment::validate_transition_chain(
                &root,
                work_item_id,
                &history,
                Some(&contract_digest(&contract_path)?),
            )?;
        }
    }
    if checkpoint_count > 0 {
        let fallback;
        let runtime = if let Some(runtime) = runtime {
            runtime
        } else {
            let exe = std::env::current_exe().map_err(|source| ObserverError::Read {
                path: "current-executable".into(),
                source,
            })?;
            let bytes = super::read_governance_bytes(&exe)
                .map_err(|source| ObserverError::Read { path: exe, source })?;
            fallback = RuntimeContext {
                runtime_version: env!("CARGO_PKG_VERSION").into(),
                protocol_version: cockpit_protocol::PROTOCOL_VERSION,
                runtime_digest: Digest::sha256_bytes(&bytes),
            };
            &fallback
        };
        super::contract_amendment::resource_transition_bind_resource_locked(
            &root,
            work_item_id,
            context,
            runtime,
        )?;
    } else {
        set_resource_context_on_active_contract(&root, work_item_id, context)?;
    }
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let digest = Digest::sha256_bytes(&super::read_governance_bytes(&contract_path).map_err(
        |source| ObserverError::Read {
            path: contract_path.clone(),
            source,
        },
    )?);
    if retry_pending {
        let mut summary = read_json(&summary_path)?;
        summary["recoveryRetryContractDigest"] =
            serde_json::json!(contract_digest(&contract_path)?.to_string());
        atomic_json(&summary_path, &summary)?;
    }
    Ok(serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "state": "planned",
        "resourceContext": context,
        "contractDigest": digest,
        "next": ["archive", "finalize", "finalize-verify", "close"]
    }))
}

fn plan_archived_resource_finalization(
    root: &Path,
    work_item_id: &str,
    context: &ResourceFinalizationContext,
    runtime: Option<&RuntimeContext>,
) -> Result<serde_json::Value, ObserverError> {
    let binding_path = archived_resource_context_binding_path(root, work_item_id);
    let runtime = runtime.ok_or_else(|| ObserverError::State {
        path: binding_path.clone(),
        message:
            "archived finalize-plan requires the Runtime-aware entrypoint so the handoff identity can be recorded"
                .into(),
    })?;
    validate_resource_finalization_context(context).map_err(|error| ObserverError::State {
        path: binding_path.clone(),
        message: error.to_string(),
    })?;
    if context.is_provisional() {
        return Err(ObserverError::State {
            path: binding_path,
            message: "archived finalize-plan requires a non-provisional resource context".into(),
        });
    }

    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&manifest_path)?;
    verify_archive_manifest(root, work_item_id, &manifest)?;
    if manifest["state"] != serde_json::json!("archived") {
        return Err(ObserverError::State {
            path: manifest_path,
            message: "archived resource binding requires an archived archive manifest".into(),
        });
    }
    let (contract, contract_digest) = archived_contract_digest(root, work_item_id)?;
    if let Some(existing) = contract.resource_context.as_ref() {
        if existing != context {
            return Err(ObserverError::State {
                path: root
                    .join(".ai/work-items/archive")
                    .join(format!("{work_item_id}.contract.json")),
                message: "archived Contract already binds a different resource context".into(),
            });
        }
        return Ok(serde_json::json!({
            "protocolVersion": 1,
            "workItemId": work_item_id,
            "state": "idempotent",
            "resourceContext": context,
            "contractDigest": contract_digest,
            "source": "archivedContract",
            "next": ["finalize", "finalize-verify", "close"]
        }));
    }

    let manifest_digest = Digest::sha256_bytes(
        &super::read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
            path: manifest_path.clone(),
            source,
        })?,
    );
    let binding = ArchivedResourceContextBinding {
        schema_version: 1,
        operation: "resource_context_binding".into(),
        work_item_id: work_item_id.into(),
        repository_id: contract.repository_id.clone(),
        contract_digest: contract_digest.clone(),
        archive_manifest_digest: manifest_digest.clone(),
        resource_context: context.clone(),
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        recorded_at: now(),
    };
    let value = serde_json::to_value(&binding).map_err(|error| ObserverError::State {
        path: binding_path.clone(),
        message: error.to_string(),
    })?;
    if fs::symlink_metadata(&binding_path).is_ok() {
        if !is_regular_non_symlink(&binding_path)? {
            return Err(ObserverError::State {
                path: binding_path,
                message: "archived resource context binding must be a regular non-symlink file"
                    .into(),
            });
        }
        let existing = read_archived_resource_context_binding(root, work_item_id, &contract)?
            .ok_or_else(|| ObserverError::State {
                path: binding_path.clone(),
                message: "archived resource context binding disappeared during replay".into(),
            })?;
        if existing.resource_context == *context {
            return Ok(serde_json::json!({
                "workItemId": work_item_id,
                "state": "idempotent",
                "resourceContext": context,
                "contractDigest": contract_digest,
                "archiveManifestDigest": manifest_digest,
                "path": repository_relative_path(root, &binding_path)
            }));
        }
        return Err(ObserverError::State {
            path: binding_path,
            message: "archived resource context binding already exists with different content"
                .into(),
        });
    }
    atomic_json(&binding_path, &value)?;
    Ok(serde_json::json!({
        "protocolVersion": 1,
        "workItemId": work_item_id,
        "state": "recorded",
        "resourceContext": context,
        "contractDigest": contract_digest,
        "archiveManifestDigest": manifest_digest,
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest,
        "path": repository_relative_path(root, &binding_path),
        "next": ["finalize", "finalize-verify", "close"]
    }))
}

pub(crate) fn archived_resource_context_binding_path(root: &Path, work_item_id: &str) -> PathBuf {
    root.join(".ai/decisions")
        .join(format!("{work_item_id}.resource-context.json"))
}

pub(crate) fn effective_resource_context(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
) -> Result<Option<ResourceFinalizationContext>, ObserverError> {
    let binding_path = archived_resource_context_binding_path(root, work_item_id);
    let binding = read_archived_resource_context_binding(root, work_item_id, contract)?;
    if let Some(context) = contract.resource_context.as_ref() {
        if let Some(binding) = binding
            && binding.resource_context != *context
        {
            return Err(ObserverError::State {
                path: binding_path,
                message: "archived resource context binding disagrees with the Contract".into(),
            });
        }
        return Ok(Some(context.clone()));
    }
    Ok(binding.map(|binding| binding.resource_context))
}

fn read_archived_resource_context_binding(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
) -> Result<Option<ArchivedResourceContextBinding>, ObserverError> {
    let path = archived_resource_context_binding_path(root, work_item_id);
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => return Err(ObserverError::Read { path, source }),
    }
    if !is_regular_non_symlink(&path)? {
        return Err(ObserverError::State {
            path,
            message: "archived resource context binding must be a regular non-symlink file".into(),
        });
    }
    let bytes = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
        path: path.clone(),
        message: format!("invalid archived resource context binding JSON: {message}"),
    })?;
    let binding: ArchivedResourceContextBinding =
        serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
            path: path.clone(),
            message: format!("invalid archived resource context binding: {error}"),
        })?;
    if binding.schema_version != 1
        || binding.operation != "resource_context_binding"
        || binding.work_item_id != work_item_id
        || binding.repository_id != contract.repository_id
        || binding.runtime_version.trim().is_empty()
    {
        return Err(ObserverError::State {
            path,
            message: "archived resource context binding identity is invalid".into(),
        });
    }
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let expected_contract_digest = Digest::sha256_bytes(
        &super::read_governance_bytes(&contract_path).map_err(|source| ObserverError::Read {
            path: contract_path.clone(),
            source,
        })?,
    );
    if binding.contract_digest != expected_contract_digest {
        return Err(ObserverError::State {
            path: path.clone(),
            message: "archived resource context binding contract digest is stale".into(),
        });
    }
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&manifest_path)?;
    verify_archive_manifest(root, work_item_id, &manifest)?;
    let expected_manifest_digest = Digest::sha256_bytes(
        &super::read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
            path: manifest_path.clone(),
            source,
        })?,
    );
    if binding.archive_manifest_digest != expected_manifest_digest {
        return Err(ObserverError::State {
            path,
            message: "archived resource context binding archive manifest digest is stale".into(),
        });
    }
    validate_resource_finalization_context(&binding.resource_context).map_err(|error| {
        ObserverError::State {
            path: archived_resource_context_binding_path(root, work_item_id),
            message: format!("archived resource context binding is invalid: {error}"),
        }
    })?;
    if binding.resource_context.is_provisional() {
        return Err(ObserverError::State {
            path: archived_resource_context_binding_path(root, work_item_id),
            message: "archived resource context binding must not be provisional".into(),
        });
    }
    Ok(Some(binding))
}

pub(crate) fn read_resource_finalization_receipt(
    path: &Path,
) -> Result<ResourceFinalizationReceipt, ObserverError> {
    if !is_regular_non_symlink(path)? {
        return Err(ObserverError::State {
            path: path.into(),
            message: "resource finalization receipt must be a regular non-symlink file".into(),
        });
    }
    let bytes = super::read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    parse_resource_finalization_receipt(path, &bytes)
}

fn parse_resource_finalization_receipt(
    path: &Path,
    bytes: &[u8],
) -> Result<ResourceFinalizationReceipt, ObserverError> {
    reject_duplicate_json_keys(bytes).map_err(|message| ObserverError::State {
        path: path.into(),
        message: format!("invalid resource finalization receipt JSON: {message}"),
    })?;
    serde_json::from_slice(bytes).map_err(|error| ObserverError::State {
        path: path.into(),
        message: format!("invalid resource finalization receipt: {error}"),
    })
}

fn post_merge_finalization_observation_error(path: &Path, error: ObserverError) -> ObserverError {
    let code = match &error {
        ObserverError::HistoricalMaterialRecipeUnsupported { .. } => {
            FinalizationErrorCode::HistoricalMaterialRecipeUnsupported
        }
        ObserverError::HistoricalArchiveAuthorityUnavailable { .. } => {
            FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable
        }
        _ => FinalizationErrorCode::IdentityMismatch,
    };
    finalization_observation_error(path, code, error)
}

#[cfg(test)]
#[test]
fn post_merge_observation_keeps_both_history_reasons_distinct_from_identity_mismatch() {
    let path = Path::new("synthetic.archive.json");
    let assert_code = |error, expected| {
        let observation = post_merge_finalization_observation_error(path, error);
        assert!(
            matches!(
                observation,
                ObserverError::FinalizationObservation { code, .. } if code == expected
            ),
            "{observation}"
        );
    };
    assert_code(
        ObserverError::HistoricalArchiveAuthorityUnavailable { path: path.into() },
        FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable,
    );
    assert_code(
        ObserverError::HistoricalMaterialRecipeUnsupported { path: path.into() },
        FinalizationErrorCode::HistoricalMaterialRecipeUnsupported,
    );
    assert_code(
        ObserverError::State {
            path: path.into(),
            message: "synthetic bad binding".into(),
        },
        FinalizationErrorCode::IdentityMismatch,
    );
}

pub(crate) fn resource_finalization_decision_path(root: &Path, work_item_id: &str) -> PathBuf {
    root.join(".ai/decisions")
        .join(format!("{work_item_id}.finalize.json"))
}

pub(crate) fn read_resource_finalization_transition(
    path: &Path,
) -> Result<ResourceFinalizationTransitionReceipt, ObserverError> {
    if !is_regular_non_symlink(path)? {
        return Err(ObserverError::State {
            path: path.into(),
            message: "resource finalization transition must be a regular non-symlink file".into(),
        });
    }
    let bytes = super::read_governance_bytes(path).map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
        path: path.into(),
        message: format!("invalid resource finalization transition JSON: {message}"),
    })?;
    serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
        path: path.into(),
        message: format!("invalid resource finalization transition: {error}"),
    })
}

pub fn record_resource_finalization(
    root: &Path,
    work_item_id: &str,
    receipt_path: &Path,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    record_resource_finalization_with_caller(root, work_item_id, receipt_path, runtime, None)
}

pub fn record_resource_finalization_with_caller(
    root: &Path,
    work_item_id: &str,
    receipt_path: &Path,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    record_resource_finalization_with_gitlab_observer(
        root,
        work_item_id,
        receipt_path,
        runtime,
        caller,
        None,
    )
}

pub fn record_resource_finalization_with_gitlab_observer(
    root: &Path,
    work_item_id: &str,
    receipt_path: &Path,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    observer: Option<&dyn cockpit_protocol::gitlab_finalization::GitlabFinalizationObserver>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let guard = acquire_lifecycle_lock(&root, work_item_id)?;
    require_resource_task_caller(
        &root,
        work_item_id,
        "record_finalization",
        runtime,
        caller,
        None,
    )?;
    let input_bytes = super::legacy_closeout_source::read_input_bytes(receipt_path)?;
    record_resource_finalization_bytes_locked(
        &root,
        work_item_id,
        receipt_path,
        &input_bytes,
        runtime,
        &guard,
        observer,
    )
}

#[cfg(test)]
pub(crate) fn record_resource_finalization_locked(
    root: &Path,
    work_item_id: &str,
    receipt_path: &Path,
    runtime: &RuntimeContext,
    guard: &super::LifecycleLockGuard,
) -> Result<serde_json::Value, ObserverError> {
    guard.require_subject(root, work_item_id)?;
    require_resource_task_caller(
        root,
        work_item_id,
        "record_finalization",
        runtime,
        None,
        None,
    )?;
    let input_bytes = super::legacy_closeout_source::read_input_bytes(receipt_path)?;
    record_resource_finalization_bytes_locked(
        root,
        work_item_id,
        receipt_path,
        &input_bytes,
        runtime,
        guard,
        None,
    )
}

fn record_resource_finalization_bytes_locked(
    root: &Path,
    work_item_id: &str,
    receipt_path: &Path,
    input_bytes: &[u8],
    runtime: &RuntimeContext,
    guard: &super::LifecycleLockGuard,
    observer: Option<&dyn cockpit_protocol::gitlab_finalization::GitlabFinalizationObserver>,
) -> Result<serde_json::Value, ObserverError> {
    guard.require_subject(root, work_item_id)?;
    reject_duplicate_json_keys(input_bytes).map_err(|message| ObserverError::State {
        path: receipt_path.into(),
        message,
    })?;
    let mut input_value: serde_json::Value =
        serde_json::from_slice(input_bytes).map_err(|error| ObserverError::State {
            path: receipt_path.into(),
            message: error.to_string(),
        })?;
    if input_value.get("receipt").unwrap_or(&input_value)["provider"]
        == cockpit_protocol::gitlab_finalization::PROVIDER
    {
        if super::legacy_closeout_source::has_obligation(root, work_item_id) {
            return Err(post_merge_sync_error(
                root,
                "GitLab finalization requires the current Work Item lifecycle",
            ));
        }
        let observer = observer.ok_or_else(|| {
            post_merge_sync_error(
                root,
                "GitLab finalization requires an authorized read-only host",
            )
        })?;
        gitlab_finalization::capture(root, work_item_id, &mut input_value, runtime, observer)?;
    }
    if super::legacy_closeout_source::has_obligation(root, work_item_id) {
        return super::legacy_closeout_source::record_finalization_locked(
            root,
            work_item_id,
            &input_value,
            input_bytes,
            runtime,
            guard,
        );
    }
    let prepared =
        prepare_resource_finalization(root, work_item_id, &input_value, receipt_path, runtime)?;
    if let Some(value) = prepared.value {
        if prepared.result["disposition"]
            == serde_json::json!(ResourceFinalizationDisposition::Retained)
        {
            super::cleanup_recheck::register_cleanup_candidate(root, work_item_id)?;
        }
        fs::create_dir_all(prepared.path.parent().unwrap_or(root)).map_err(|source| {
            ObserverError::Read {
                path: prepared.path.clone(),
                source,
            }
        })?;
        atomic_json(&prepared.path, &value)?;
    }
    Ok(prepared.result)
}

pub(crate) struct PreparedResourceFinalization {
    pub path: PathBuf,
    pub value: Option<serde_json::Value>,
    pub result: serde_json::Value,
}

pub(crate) fn prepare_resource_finalization(
    root: &Path,
    work_item_id: &str,
    input_value: &serde_json::Value,
    receipt_path: &Path,
    runtime: &RuntimeContext,
) -> Result<PreparedResourceFinalization, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let close_present = fs::symlink_metadata(&close_path).is_ok();
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    let manifest = read_json(&manifest_path)?;
    verify_archive_manifest(&root, work_item_id, &manifest)?;
    let (contract, contract_digest) = archived_contract_digest(&root, work_item_id)?;
    let expected_resource_context = effective_resource_context(&root, work_item_id, &contract)?;
    let transition = input_value
        .get("receipt")
        .map(|_| {
            serde_json::from_value::<ResourceFinalizationTransitionReceipt>(input_value.clone())
                .map_err(|error| ObserverError::State {
                    path: receipt_path.into(),
                    message: error.to_string(),
                })
        })
        .transpose()?;
    let receipt = if let Some(transition) = &transition {
        transition.receipt.clone()
    } else {
        serde_json::from_value::<ResourceFinalizationReceipt>(input_value.clone()).map_err(
            |error| ObserverError::State {
                path: receipt_path.into(),
                message: error.to_string(),
            },
        )?
    };
    if close_present && transition.is_none() {
        return Err(ObserverError::State {
            path: close_path.clone(),
            message: "resource finalization reconciliation after close requires an append-only transition".into(),
        });
    }
    if transition.is_none() {
        validate_resource_finalization_receipt_for(
            &receipt,
            &contract.repository_id,
            work_item_id,
            Some(&contract_digest),
            expected_resource_context.as_ref(),
        )
        .map_err(|error| ObserverError::State {
            path: receipt_path.into(),
            message: error.to_string(),
        })?;
    }
    validate_historical_finalization(&root, &receipt, receipt_path)?;
    if let Some(sync) = receipt.post_merge_sync.as_ref() {
        require_configured_post_merge_target(
            &root,
            &receipt,
            sync,
            expected_resource_context.as_ref(),
        )?;
    }
    validate_post_merge_sync_repository_evidence(&root, &receipt)?;
    ensure_resource_finalization_base_binding(&receipt, &contract, receipt_path)?;
    if receipt.provider == "unknown"
        || receipt
            .resource_context
            .as_ref()
            .is_some_and(|context| context.provider == "unknown")
    {
        return Err(ObserverError::State {
            path: receipt_path.into(),
            message: "resource finalization requires an identified external provider".into(),
        });
    }
    if !(close_present && transition.is_some()) {
        ensure_resource_runtime_identity(&receipt, runtime, receipt_path)?;
    }
    if matches!(
        receipt.result.disposition,
        ResourceFinalizationDisposition::Deleted | ResourceFinalizationDisposition::Abandoned
    ) && !local_resources_deleted(&root, &receipt)?
    {
        return Err(ObserverError::State {
            path: receipt_path.into(),
            message:
                "finalization receipt does not match local branch/worktree cleanup postconditions"
                    .into(),
        });
    }
    let decision_path = resource_finalization_decision_path(&root, work_item_id);
    if decision_path.exists() {
        let (existing, head_path, _head_digest, sequence) =
            resolve_resource_finalization_head(&root, work_item_id)?;
        if let Some(transition) = transition.as_ref() {
            if close_present {
                validate_post_close_finalization_reconciliation(
                    &root,
                    work_item_id,
                    &close_path,
                    &existing,
                    &head_path,
                    sequence,
                    transition,
                )?;
            }
            validate_resource_finalization_transition(&existing, transition, sequence + 1)
                .map_err(|error| ObserverError::State {
                    path: receipt_path.into(),
                    message: error.to_string(),
                })?;
            validate_governance_append_revision(
                &root,
                work_item_id,
                &existing,
                transition,
                receipt_path,
            )?;
            let value = serde_json::to_value(transition).map_err(|error| ObserverError::State {
                path: receipt_path.into(),
                message: error.to_string(),
            })?;
            let transition_digest =
                cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                    path: receipt_path.into(),
                    message: error.to_string(),
                })?;
            let suffix = transition_digest.to_string();
            let appended_path = root.join(".ai/decisions").join(format!(
                "{work_item_id}.finalize.{}.json",
                suffix.strip_prefix("sha256:").unwrap_or(&suffix)
            ));
            if appended_path.exists() {
                let existing_value = read_json(&appended_path)?;
                if existing_value == value {
                    return Ok(PreparedResourceFinalization {
                        path: appended_path.clone(),
                        value: None,
                        result: serde_json::json!({"workItemId": work_item_id, "state": "idempotent", "disposition": receipt.result.disposition, "path": repository_relative_path(&root, &appended_path)}),
                    });
                }
                return Err(ObserverError::State {
                    path: appended_path,
                    message: "resource finalization transition digest collision".into(),
                });
            }
            return Ok(PreparedResourceFinalization {
                path: appended_path.clone(),
                value: Some(value),
                result: serde_json::json!({
                    "workItemId": work_item_id,
                    "state": "appended",
                    "sequence": transition.sequence,
                    "disposition": receipt.result.disposition,
                    "predecessorPath": repository_relative_path(&root, &head_path),
                    "path": repository_relative_path(&root, &appended_path)
                }),
            });
        }
        validate_resource_finalization_replay(&existing, &receipt).map_err(|error| {
            ObserverError::State {
                path: head_path.to_owned(),
                message: error.to_string(),
            }
        })?;
        return Ok(PreparedResourceFinalization {
            path: head_path.clone(),
            value: None,
            result: serde_json::json!({
                "workItemId": work_item_id,
                "state": "idempotent",
                "disposition": existing.result.disposition,
                "path": repository_relative_path(&root, &head_path)
            }),
        });
    }
    if transition.is_some() {
        return Err(ObserverError::State {
            path: receipt_path.into(),
            message: "an append-only finalization transition requires an existing immutable predecessor receipt".into(),
        });
    }
    if receipt.is_post_merge_sync()
        && receipt.result.disposition != ResourceFinalizationDisposition::Retained
    {
        return Err(ObserverError::State {
            path: receipt_path.into(),
            message: "a schema-v2 post-merge sync root must retain the verified clean resources; Deleted requires an append-only transition from that root".into(),
        });
    }
    let value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: decision_path.clone(),
        message: error.to_string(),
    })?;
    Ok(PreparedResourceFinalization {
        path: decision_path.clone(),
        value: Some(value),
        result: serde_json::json!({
            "workItemId": work_item_id,
            "state": "recorded",
            "disposition": receipt.result.disposition,
            "path": repository_relative_path(&root, &decision_path)
        }),
    })
}

fn validate_post_close_finalization_reconciliation(
    root: &Path,
    work_item_id: &str,
    close_path: &Path,
    previous: &ResourceFinalizationReceipt,
    previous_path: &Path,
    previous_sequence: u64,
    transition: &ResourceFinalizationTransitionReceipt,
) -> Result<(), ObserverError> {
    let close_metadata =
        fs::symlink_metadata(close_path).map_err(|source| ObserverError::Read {
            path: close_path.into(),
            source,
        })?;
    if !close_metadata.is_file() || close_metadata.file_type().is_symlink() {
        return Err(ObserverError::State {
            path: close_path.into(),
            message: "post-close finalization reconciliation requires a regular close receipt"
                .into(),
        });
    }
    let close = read_json(close_path)?;
    if close["state"] != serde_json::json!("closed")
        || close["workItemId"] != serde_json::json!(work_item_id)
        || close["repositoryId"] != serde_json::json!(repository_id(root).to_string())
        || close["decisionState"] != serde_json::json!("confirmed")
        || close["humanDecision"] != serde_json::json!("approved")
        || close["resourceFinalizationSequence"] != serde_json::json!(previous_sequence)
        || close["resourceFinalizationHeadPath"]
            != serde_json::json!(repository_relative_path(root, previous_path))
    {
        return Err(ObserverError::State {
            path: close_path.into(),
            message: "post-close finalization reconciliation is not bound to the closed head"
                .into(),
        });
    }
    let previous_value = serde_json::to_value(previous).map_err(|error| ObserverError::State {
        path: previous_path.into(),
        message: error.to_string(),
    })?;
    let previous_digest =
        cockpit_protocol::digest_json(&previous_value).map_err(|error| ObserverError::State {
            path: previous_path.into(),
            message: error.to_string(),
        })?;
    if transition.receipt.runtime_version != previous.runtime_version
        || transition.receipt.runtime_digest != previous.runtime_digest
    {
        return Err(ObserverError::State {
            path: close_path.into(),
            message:
                "post-close reconciliation Runtime identity must match the historical predecessor"
                    .into(),
        });
    }
    if close["resourceFinalizationHeadDigest"] != serde_json::json!(previous_digest.to_string())
        || transition.sequence != previous_sequence + 1
        || !matches!(
            transition.receipt.result.disposition,
            ResourceFinalizationDisposition::Deleted
        )
    {
        return Err(ObserverError::State {
            path: close_path.into(),
            message: "post-close reconciliation must append the next deleted finalization head"
                .into(),
        });
    }
    Ok(())
}

fn local_resources_deleted(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
) -> Result<bool, ObserverError> {
    let branches = git_text(root, &["branch", "--format=%(refname:short)"]).ok_or_else(|| {
        ObserverError::State {
            path: root.to_path_buf(),
            message: "cannot determine local branch state".into(),
        }
    })?;
    if branches
        .lines()
        .any(|branch| branch.trim() == receipt.branch.name)
    {
        return Ok(false);
    }
    let worktrees = git_text(root, &["worktree", "list", "--porcelain"]).ok_or_else(|| {
        ObserverError::State {
            path: root.to_path_buf(),
            message: "cannot determine local worktree state".into(),
        }
    })?;
    let receipt_worktree = Path::new(&receipt.worktree.path)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(&receipt.worktree.path));
    if worktrees.lines().any(|line| {
        line.strip_prefix("worktree ").is_some_and(|path| {
            let actual_worktree = Path::new(path);
            actual_worktree
                .canonicalize()
                .map(|canonical| canonical == receipt_worktree)
                .unwrap_or_else(|_| actual_worktree == receipt_worktree)
        })
    }) {
        return Ok(false);
    }
    if receipt.is_post_merge_sync() {
        let sync = receipt
            .post_merge_sync
            .as_ref()
            .ok_or_else(|| ObserverError::State {
                path: root.to_path_buf(),
                message: "schema-v2 finalization is missing postMergeSync evidence".into(),
            })?;
        let branch_ref = format!("refs/heads/{}", receipt.branch.name);
        let local_refs = git_text(root, &["for-each-ref", "--format=%(refname)", "refs/heads"])
            .ok_or_else(|| ObserverError::State {
                path: root.to_path_buf(),
                message: "cannot prove local branch state for schema-v2 finalization".into(),
            })?;
        if local_refs.lines().any(|reference| reference == branch_ref) {
            return Ok(false);
        }
        let target_path = Path::new(&receipt.worktree.path);
        match fs::symlink_metadata(target_path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => return Ok(false),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: target_path.into(),
                    source,
                });
            }
        }
        let expected_git_dir = Path::new(&sync.worktree_git_dir);
        match fs::symlink_metadata(expected_git_dir) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Ok(_) => return Ok(false),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: expected_git_dir.into(),
                    source,
                });
            }
        }
        let records = git_worktree_records(root)?;
        if records.iter().any(|record| {
            record
                .path
                .as_deref()
                .is_some_and(|path| worktree_paths_identical(path, target_path))
                || record.path.as_deref().is_some_and(|path| {
                    worktree_git_dir_reference(path)
                        .is_some_and(|git_dir| git_dir_paths_identical(&git_dir, expected_git_dir))
                })
        }) {
            return Ok(false);
        }
        if git_common_dir(root)? != canonical_expected_path(&sync.git_common_dir)? {
            return Ok(false);
        }
        if canonical_path(root)? == canonical_expected_path(&receipt.worktree.path)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn verify_resource_finalization(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    verify_resource_finalization_with_caller(root, work_item_id, runtime, None)
}

pub fn verify_resource_finalization_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _guard = acquire_lifecycle_lock(&root, work_item_id)?;
    require_resource_task_caller(
        &root,
        work_item_id,
        "finalize_verify",
        runtime,
        caller,
        None,
    )?;
    verify_resource_finalization_internal(&root, work_item_id, Some(runtime))
}

pub(crate) fn verify_resource_finalization_internal(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
) -> Result<serde_json::Value, ObserverError> {
    verify_resource_finalization_with_hint(root, work_item_id, runtime, None)
}

pub(crate) struct RetainedFinalizationHint {
    pub(crate) receipt: ResourceFinalizationReceipt,
    pub(crate) head_path: String,
    pub(crate) head_digest: Digest,
}

pub(crate) fn inspect_resource_finalization(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
) -> (
    Result<serde_json::Value, ObserverError>,
    Option<RetainedFinalizationHint>,
) {
    let mut retained = None;
    let verified =
        verify_resource_finalization_with_hint(root, work_item_id, runtime, Some(&mut retained));
    (verified, retained)
}

fn verify_resource_finalization_with_hint(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    retained_hint: Option<&mut Option<RetainedFinalizationHint>>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let (receipt, path, receipt_digest, sequence) =
        resolve_resource_finalization_head(&root, work_item_id).map_err(|error| {
            finalization_observation_error(
                resource_finalization_decision_path(&root, work_item_id),
                FinalizationErrorCode::RecordCorrupt,
                error,
            )
        })?;
    let (contract, finalization_contract_digest) = archived_contract_digest(&root, work_item_id)
        .map_err(|error| {
            finalization_observation_error(
                root.join(".ai/work-items/archive")
                    .join(format!("{work_item_id}.contract.json")),
                FinalizationErrorCode::RecordCorrupt,
                error,
            )
        })?;
    let expected_resource_context = effective_resource_context(&root, work_item_id, &contract)
        .map_err(|error| {
            finalization_observation_error(
                root.join(".ai/decisions")
                    .join(format!("{work_item_id}.resource-context.json")),
                FinalizationErrorCode::RecordCorrupt,
                error,
            )
        })?;
    let current_contract_canonical_digest = contract_digest(
        &root
            .join(".ai/work-items/archive")
            .join(format!("{work_item_id}.contract.json")),
    )?;
    let contract_amendment_revalidation = runtime
        .and_then(|_| {
            load_recovery_decision(&root, work_item_id, None)
                .ok()
                .flatten()
        })
        .filter(|decision| {
            decision.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
                && decision.current_contract_digest.as_ref()
                    == Some(&current_contract_canonical_digest)
                && decision.current_contract_digest.as_ref()
                    != Some(&decision.predecessor_contract_digest)
                && receipt.contract_digest.as_ref()
                    == Some(
                        decision
                            .predecessor_finalization_contract_digest
                            .as_ref()
                            .unwrap_or(&decision.predecessor_contract_digest),
                    )
        })
        .is_some();
    let contract_amendment_revalidation_resolved = contract_amendment_revalidation
        && recovery_successor_resolves_pending_close(&root, work_item_id, &contract.repository_id);
    let mut receipt_for_context_validation = receipt.clone();
    if sequence > 0
        && matches!(
            receipt.result.disposition,
            ResourceFinalizationDisposition::Retained
        )
        && matches!(
            receipt.before.pull_request,
            cockpit_protocol::ResourceFinalizationPullRequestState::Unmerged
        )
        && matches!(
            receipt.after.pull_request,
            cockpit_protocol::ResourceFinalizationPullRequestState::Merged
        )
        && receipt.before.branch == receipt.after.branch
        && receipt.before.worktree == receipt.after.worktree
    {
        receipt_for_context_validation.before.pull_request =
            cockpit_protocol::ResourceFinalizationPullRequestState::Merged;
    }
    validate_resource_finalization_receipt_for(
        &receipt_for_context_validation,
        &contract.repository_id,
        work_item_id,
        (!contract_amendment_revalidation).then_some(&finalization_contract_digest),
        expected_resource_context.as_ref(),
    )
    .map_err(|error| {
        finalization_observation_error(path.clone(), error.finalization_error_code(), error)
    })?;
    if receipt.is_post_merge_sync()
        && (sequence != 1 || receipt.result.disposition != ResourceFinalizationDisposition::Deleted)
    {
        ensure_resource_finalization_base_binding(&receipt, &contract, &path).map_err(|error| {
            finalization_observation_error(path.clone(), FinalizationErrorCode::BaseMismatch, error)
        })?;
        validate_post_merge_sync_repository_records(&root, &receipt)
            .map_err(|error| post_merge_finalization_observation_error(&path, error))?;
        if let Some(hint) = retained_hint
            && sequence == 0
            && receipt.result.disposition == ResourceFinalizationDisposition::Retained
            && receipt.historical.is_none()
            && runtime.is_some_and(|runtime| {
                receipt.runtime_version == runtime.runtime_version
                    && receipt.runtime_digest == runtime.runtime_digest
            })
        {
            *hint = Some(RetainedFinalizationHint {
                receipt: receipt.clone(),
                head_path: repository_relative_path(&root, &path),
                head_digest: receipt_digest.clone(),
            });
        }
        return Err(finalization_observation_error(
            path.clone(),
            FinalizationErrorCode::CleanupPending,
            ObserverError::State {
                path: path.clone(),
                message: "schema-v2 finalization verification requires the sequence-1 Deleted transition after its Retained root".into(),
            },
        ));
    }
    validate_post_merge_sync_repository_evidence(&root, &receipt)
        .map_err(|error| post_merge_finalization_observation_error(&path, error))?;
    validate_historical_finalization(&root, &receipt, &path).map_err(|error| {
        finalization_observation_error(path.clone(), FinalizationErrorCode::RecordCorrupt, error)
    })?;
    ensure_resource_finalization_base_binding(&receipt, &contract, &path).map_err(|error| {
        finalization_observation_error(path.clone(), FinalizationErrorCode::BaseMismatch, error)
    })?;
    let inferred_legacy_shared_worktree =
        infer_legacy_shared_worktree_retained(&root, &receipt, &contract);
    let historical_recovery = if let Some(runtime) = runtime {
        load_historical_finalization_recovery(&root, work_item_id, &receipt, &contract, runtime)
            .map_err(|error| {
                finalization_observation_error(
                    historical_finalization_recovery_path(&root, work_item_id),
                    FinalizationErrorCode::HistoricalRecoveryRequired,
                    error,
                )
            })?
    } else {
        None
    };
    let historical_runtime_projection = if let Some(runtime) = runtime {
        if historical_recovery.is_none()
            && (receipt.runtime_version != runtime.runtime_version
                || receipt.runtime_digest != runtime.runtime_digest)
        {
            let kind = closed_finalization_projection_kind(
                &root,
                work_item_id,
                &receipt,
                &path,
                &receipt_digest,
                sequence,
                &contract.repository_id,
            )
            .or_else(|| {
                if fs::symlink_metadata(
                    root.join(".ai/decisions")
                        .join(format!("{work_item_id}.close.json")),
                )
                .is_ok()
                {
                    None
                } else {
                    contract_amendment_revalidation_resolved
                        .then_some("contract_amendment_revalidation")
                }
            })
            .or_else(|| inferred_legacy_shared_worktree.then_some("shared_worktree_retained"));
            if kind.is_none()
                && let Err(error) = ensure_resource_runtime_identity(&receipt, runtime, &path)
            {
                return Err(finalization_observation_error(
                    path.clone(),
                    FinalizationErrorCode::RuntimeMismatch,
                    format!(
                        "{error}; inspect with `ai-cockpit work-item finalize-recovery-plan --repo <repository> --id {work_item_id}` before recording historical recovery"
                    ),
                ));
            }
            kind
        } else {
            None
        }
    } else {
        None
    };
    let resources_deleted = local_resources_deleted(&root, &receipt).map_err(|error| {
        finalization_observation_error(
            path.clone(),
            FinalizationErrorCode::ObservationUnavailable,
            error,
        )
    })?;
    if matches!(
        receipt.result.disposition,
        ResourceFinalizationDisposition::Deleted | ResourceFinalizationDisposition::Abandoned
    ) && !resources_deleted
    {
        return Err(finalization_observation_error(
            path,
            FinalizationErrorCode::CleanupPending,
            "resource finalization cleanup postconditions are not satisfied",
        ));
    }
    let mut result = serde_json::json!({
        "workItemId": work_item_id,
        "state": if historical_runtime_projection.is_some() {
            "historical_verified"
        } else {
            "verified"
        },
        "disposition": receipt.result.disposition,
        "sequence": sequence,
        "headPath": repository_relative_path(&root, &path),
        "headDigest": receipt_digest,
        "receipt": receipt
    });
    if let Some(recovery) = historical_recovery {
        result["historical"] = serde_json::json!(true);
        result["historicalKind"] =
            serde_json::to_value(recovery.historical_kind).map_err(|error| {
                ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                }
            })?;
        result["assurance"] = recovery.assurance.into();
        result["recoveryPath"] = repository_relative_path(
            &root,
            &historical_finalization_recovery_path(&root, work_item_id),
        )
        .into();
    } else if let Some(kind) = historical_runtime_projection {
        result["historical"] = serde_json::json!(true);
        result["historicalKind"] = kind.into();
        result["assurance"] = "historical_low".into();
        result["historicalReason"] =
            "closed predecessor receipt was verified under an older Runtime".into();
    } else if inferred_legacy_shared_worktree {
        result["historical"] = serde_json::json!(true);
        result["historicalKind"] = "shared_worktree_retained".into();
        result["assurance"] = "historical_low".into();
        result["historicalReason"] =
            "legacy local shared-worktree receipt was verified from repository-bound facts".into();
    } else if let Some(historical) = receipt.historical.as_ref() {
        result["historical"] = serde_json::json!(true);
        result["historicalKind"] =
            serde_json::to_value(&historical.kind).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
        result["assurance"] = historical.assurance.clone().into();
    }
    Ok(result)
}

#[cfg(test)]
#[path = "resource_lifecycle/tests/post_merge_sync_tests.rs"]
mod post_merge_sync_tests;

#[cfg(test)]
#[path = "resource_lifecycle/tests/legacy_source_lock_tests.rs"]
mod legacy_source_lock_tests;

#[cfg(test)]
mod input_capture_tests;

fn require_resource_task_caller(
    root: &Path,
    work_item_id: &str,
    action: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    proposed: Option<&ResourceFinalizationContext>,
) -> Result<(), ObserverError> {
    if !super::task_authorization::task_policy_configured(root, work_item_id)? {
        return Ok(());
    }
    super::task_authorization::require_task_caller(root, work_item_id, action, runtime, caller)?;
    let active = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    let path = if fs::symlink_metadata(&active).is_ok() {
        active
    } else {
        root.join(format!(
            ".ai/work-items/archive/{work_item_id}.contract.json"
        ))
    };
    let contract = read_contract(&path)?;
    let current = effective_resource_context(root, work_item_id, &contract)?;
    let context = proposed
        .or(current.as_ref())
        .ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "task_authorization_resource_target_missing".into(),
        })?;
    let (_, repository) = cockpit_protocol::superseded_review::HostedReview::parse(
        &context.provider,
        &context.pull_request,
    )
    .ok_or_else(|| ObserverError::State {
        path: path.clone(),
        message: "task_authorization_resource_target_unsupported".into(),
    })?
    .authorization_destination();
    let request = cockpit_protocol::TaskAuthorizationRequest {
        schema_version: 1,
        caller: caller.cloned().ok_or_else(|| ObserverError::State {
            path: path.clone(),
            message: "task_authorization_caller_required".into(),
        })?,
        action: action.into(),
        paths: vec![],
        public_target: Some(cockpit_protocol::TaskAuthorizationTarget {
            provider: context.provider.clone(),
            repository,
            base_branch: context.base_branch.clone(),
        }),
    };
    super::task_authorization::check_request_intent(root, work_item_id, &request)
}

mod hosted_head;
pub(crate) use hosted_head::{
    archived_contract_digest, read_resource_finalization_head, resolve_resource_finalization_head,
    resolve_resource_finalization_head_with_index,
};
use hosted_head::{ensure_resource_runtime_identity, validate_governance_append_revision};

mod historical_recovery;
pub(crate) use historical_recovery::{
    closed_finalization_projection_kind, ensure_resource_finalization_base_binding,
    historical_finalization_recovery_at_close, historical_revalidation_close_matches,
    validate_historical_finalization,
};
use historical_recovery::{
    historical_finalization_recovery_path, load_historical_finalization_recovery,
};
pub use historical_recovery::{
    historical_finalization_recovery_plan, record_historical_finalization_recovery,
    record_historical_finalization_recovery_with_caller,
};

mod git_history;
use git_history::{
    canonical_expected_path, canonical_path, commit_tree_and_parents, git_blob_bytes,
    git_common_dir, git_dir_paths_identical, git_json, is_ancestor, materialize_git_revision,
    post_merge_sync_error, require_exact_parent_chain, worktree_git_dir_reference,
    worktree_paths_identical,
};

#[cfg(all(test, windows))]
use git_history::windows_metadata_output;

mod finish_verification;
use finish_verification::{
    FinishAttemptBindings, finish_attempt_bindings, finish_attempt_matches,
    finish_checkpoint_matches, finish_checkpoint_matches_kind,
    finish_has_policy_bound_task_outcome_projection, local_archive_regular_json,
    validate_finish_attempt_history, validate_finish_checkpoint_parent,
};

mod archive_projection;
pub use archive_projection::{
    ReleaseArchiveProviderEvidence, validate_local_archive_transition,
    validate_release_archive_git_binding, validate_release_archive_transition,
};
use archive_projection::{
    archive_stage_path_changes, require_same_git_blob, validate_archive_stage_bytes,
    validate_current_archive_matches_revision, validate_documentation_projection,
    validate_post_merge_sync_commit_stages, validate_stage_changes,
};

mod delegated_observation;
use delegated_observation::{
    SelectedDelegatedEvidence, delegated_raw_json, validate_post_merge_sync_delegated_evidence,
    validate_post_merge_sync_local_state,
};

mod signed_layout;
pub(crate) use signed_layout::validate_post_merge_sync_repository_records;
use signed_layout::{
    require_configured_post_merge_target, single_parent,
    validate_post_merge_layout_stages_for_schema, validate_post_merge_sync_repository_evidence,
};
#[cfg(test)]
use signed_layout::{validate_layout_finish_semantics, validate_post_merge_layout_stages};

mod ordinary_cleanup;
pub(crate) use ordinary_cleanup::record_ordinary_cleanup_if_already_absent;
pub use ordinary_cleanup::{
    OrdinaryCleanupContinuation, OrdinaryCleanupInvocation, OrdinaryCleanupObservation,
    OrdinaryCleanupObservationOrigin, OrdinaryCleanupReceipt, OrdinaryCleanupResult,
    ordinary_cleanup_continuation_with_caller, record_ordinary_cleanup_with_caller,
    record_ordinary_cleanup_with_runtime, resume_ordinary_cleanup_with_caller,
};
pub(crate) use ordinary_cleanup::{
    capture_ordinary_cleanup_binding, git_worktree_records, ordinary_cleanup_binding_from_decision,
    ordinary_cleanup_receipt_head, require_ordinary_archive_at_head,
    resource_cleanup_completion_state,
};

#[cfg(test)]
use hosted_head::resolve_resource_finalization_head_from_observed;

#[cfg(all(test, not(windows)))]
use git_history::historical_clone_location;

#[cfg(test)]
use archive_projection::{
    archived_contract_digest_at_revision, validate_commit_path_changes,
    validate_work_item_document_projection,
};

#[cfg(test)]
use delegated_observation::github_repository_from_pull_request_url;

#[cfg(test)]
use signed_layout::{
    analysis_recipe_source_matches, git_path_exists, prove_clean_merge,
    reconcile_finish_process_cleanup, signed_layout_blob_oid, signed_layout_json,
    signed_terminal_matches_dispatch, single_signed_dispatch_path, validate_absent_projection,
    validate_layout_archive_manifest, validate_layout_attempt_history,
};

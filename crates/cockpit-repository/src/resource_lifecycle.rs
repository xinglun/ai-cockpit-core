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
        summary["state"].as_str(),
        Some("implementation_active" | "checkpointed")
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
    if summary["state"] == serde_json::json!("finish_ready")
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
    if (summary["state"] == "checkpointed"
        && (checkpoint_count != 1 || (!has_before_edit && !has_legacy_checkpoint)))
        || (summary["state"] == "implementation_active"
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PostFinalizeQualityRoutePathDecision {
    path: String,
    profile: String,
    reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PostFinalizeQualityRouteReceipt {
    schema_version: u32,
    kind: String,
    automatic_profile: String,
    base_revision: String,
    changed_paths: Vec<String>,
    contract_digest: Digest,
    contract_path: String,
    head_revision: String,
    manifest_digest: Digest,
    path_decisions: Vec<PostFinalizeQualityRoutePathDecision>,
    reasons: Vec<String>,
    receipt_digest: Digest,
    requested_profile: Option<String>,
    requested_risk: String,
    required_gate_ids: Vec<String>,
    risk: String,
    selected_profile: String,
    stage: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PostFinalizeRepositoryGate {
    id: String,
    category: String,
    command: Vec<String>,
    #[serde(default)]
    covers: Vec<String>,
    state: String,
    exit_code: i32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PostFinalizeRepositoryGateRoute {
    manifest_digest: Digest,
    receipt_digest: Digest,
    required_gate_ids: Vec<String>,
    selected_profile: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PostFinalizeRepositoryGatesReceipt {
    schema_version: u32,
    state: String,
    route: PostFinalizeRepositoryGateRoute,
    gates: Vec<PostFinalizeRepositoryGate>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PostFinalizeEvidenceKind {
    QualityRoute,
    RepositoryGates,
}

fn post_finalize_evidence_kind(
    work_item_id: &str,
    candidate: &str,
) -> Option<PostFinalizeEvidenceKind> {
    let prefix = format!(".ai/evidence/{work_item_id}/");
    match candidate.strip_prefix(&prefix)? {
        "quality-route-post-finalize.json" => Some(PostFinalizeEvidenceKind::QualityRoute),
        "repository-gates-post-finalize.json" => Some(PostFinalizeEvidenceKind::RepositoryGates),
        _ => None,
    }
}

fn read_governance_append_blob(
    root: &Path,
    revision: &str,
    candidate: &str,
    path: &Path,
) -> Result<Vec<u8>, ObserverError> {
    let object = format!("{revision}:{candidate}");
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "blob", &object])
        .output()
        .map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?;
    if !output.status.success() {
        return Err(ObserverError::State {
            path: path.into(),
            message: "cannot read governance append evidence blob".into(),
        });
    }
    if output.stdout.len() > MAX_EXTERNAL_EVIDENCE_BYTES {
        return Err(ObserverError::State {
            path: path.into(),
            message: "governance append evidence exceeds the bounded size limit".into(),
        });
    }
    reject_duplicate_json_keys(&output.stdout).map_err(|message| ObserverError::State {
        path: path.into(),
        message: format!("invalid governance append evidence JSON: {message}"),
    })?;
    Ok(output.stdout)
}

fn nonempty(value: &str) -> bool {
    !value.trim().is_empty()
}

fn validate_post_finalize_evidence_bundle(
    root: &Path,
    work_item_id: &str,
    previous: &ResourceFinalizationReceipt,
    append_revision: &str,
    quality_bytes: &[u8],
    gates_bytes: &[u8],
    path: &Path,
) -> Result<(), ObserverError> {
    let quality_value: serde_json::Value =
        serde_json::from_slice(quality_bytes).map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("invalid post-finalize quality route JSON: {error}"),
        })?;
    let quality: PostFinalizeQualityRouteReceipt = serde_json::from_value(quality_value.clone())
        .map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("invalid post-finalize quality route schema: {error}"),
        })?;
    let gates: PostFinalizeRepositoryGatesReceipt =
        serde_json::from_slice(gates_bytes).map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("invalid post-finalize repository gates schema: {error}"),
        })?;

    let expected_contract_path = format!(".ai/work-items/archive/{work_item_id}.contract.json");
    let Some(expected_contract_digest) = previous.contract_digest.as_ref() else {
        return Err(ObserverError::State {
            path: path.into(),
            message: "post-finalize evidence requires a contract-bound predecessor receipt".into(),
        });
    };
    let quality_head_is_bounded = valid_git_object_id(&quality.head_revision)
        && git_text(
            root,
            &[
                "merge-base",
                "--is-ancestor",
                &previous.pull_request.head_revision,
                &quality.head_revision,
            ],
        )
        .is_some()
        && git_text(
            root,
            &[
                "merge-base",
                "--is-ancestor",
                &quality.head_revision,
                append_revision,
            ],
        )
        .is_some();
    let string_lists_are_valid = [
        quality.changed_paths.as_slice(),
        quality.reasons.as_slice(),
        quality.required_gate_ids.as_slice(),
    ]
    .into_iter()
    .all(|values| !values.is_empty() && values.iter().all(|value| nonempty(value)));
    let path_decisions_are_valid = !quality.path_decisions.is_empty()
        && quality.path_decisions.iter().all(|decision| {
            nonempty(&decision.path) && nonempty(&decision.profile) && nonempty(&decision.reason)
        })
        && quality
            .path_decisions
            .iter()
            .map(|decision| decision.path.as_str())
            .eq(quality.changed_paths.iter().map(String::as_str));
    if quality.schema_version != 1
        || quality.kind != "repository_quality_route"
        || quality.stage != "pull_request"
        || quality.contract_path != expected_contract_path
        || &quality.contract_digest != expected_contract_digest
        || quality.base_revision != previous.pull_request.base_revision
        || !quality_head_is_bounded
        || !string_lists_are_valid
        || !path_decisions_are_valid
        || !nonempty(&quality.automatic_profile)
        || !nonempty(&quality.risk)
        || !nonempty(&quality.requested_risk)
        || quality
            .requested_profile
            .as_deref()
            .is_some_and(|value| !nonempty(value))
        || !nonempty(&quality.selected_profile)
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "post-finalize quality route binding is invalid".into(),
        });
    }

    let mut digest_payload = quality_value;
    let Some(payload) = digest_payload.as_object_mut() else {
        return Err(ObserverError::State {
            path: path.into(),
            message: "post-finalize quality route must be a JSON object".into(),
        });
    };
    payload.remove("receiptDigest");
    let computed_receipt_digest =
        cockpit_protocol::digest_json(&digest_payload).map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("cannot digest post-finalize quality route: {error}"),
        })?;
    if quality.receipt_digest != computed_receipt_digest {
        return Err(ObserverError::State {
            path: path.into(),
            message: "post-finalize quality route receipt digest mismatch".into(),
        });
    }

    let route_ids = quality
        .required_gate_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    let gate_ids = gates
        .gates
        .iter()
        .map(|gate| gate.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let gates_are_valid = !gates.gates.is_empty()
        && gate_ids.len() == gates.gates.len()
        && route_ids.len() == quality.required_gate_ids.len()
        && route_ids == gate_ids
        && gates.gates.iter().all(|gate| {
            nonempty(&gate.id)
                && nonempty(&gate.category)
                && !gate.command.is_empty()
                && gate.command.iter().all(|value| nonempty(value))
                && gate.covers.iter().all(|value| nonempty(value))
                && gate.state == "passed"
                && gate.exit_code == 0
        });
    if gates.schema_version != 2
        || gates.state != "passed"
        || gates.route.manifest_digest != quality.manifest_digest
        || gates.route.receipt_digest != quality.receipt_digest
        || gates.route.required_gate_ids != quality.required_gate_ids
        || gates.route.selected_profile != quality.selected_profile
        || !gates_are_valid
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "post-finalize repository gates binding is invalid".into(),
        });
    }
    Ok(())
}

fn validate_governance_append_revision(
    root: &Path,
    work_item_id: &str,
    previous: &ResourceFinalizationReceipt,
    transition: &ResourceFinalizationTransitionReceipt,
    path: &Path,
) -> Result<(), ObserverError> {
    let Some(append_revision) = transition.governance_append_revision.as_deref() else {
        return Ok(());
    };
    let previous_spec = format!("{}^{{commit}}", previous.pull_request.head_revision);
    let append_spec = format!("{append_revision}^{{commit}}");
    let previous_revision = git_text(
        root,
        &["rev-parse", "--verify", "--end-of-options", &previous_spec],
    )
    .ok_or_else(|| ObserverError::State {
        path: path.into(),
        message: "governance append predecessor revision is not a local commit".into(),
    })?;
    let append_revision = git_text(
        root,
        &["rev-parse", "--verify", "--end-of-options", &append_spec],
    )
    .ok_or_else(|| ObserverError::State {
        path: path.into(),
        message: "governance append revision is not a local commit".into(),
    })?;
    if git_text(
        root,
        &[
            "merge-base",
            "--is-ancestor",
            &previous_revision,
            &append_revision,
        ],
    )
    .is_none()
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "governance append revision does not descend from the predecessor head".into(),
        });
    }
    let changes = git_text(
        root,
        &[
            "diff",
            "--name-status",
            &previous_revision,
            &append_revision,
            "--",
        ],
    )
    .ok_or_else(|| ObserverError::State {
        path: path.into(),
        message: "cannot inspect governance append revision changes".into(),
    })?;
    let canonical = format!(".ai/decisions/{work_item_id}.finalize.json");
    let transition_prefix = format!(".ai/decisions/{work_item_id}.finalize.");
    let allowed = |candidate: &str| {
        candidate == canonical
            || candidate
                .strip_prefix(&transition_prefix)
                .and_then(|suffix| suffix.strip_suffix(".json"))
                .is_some_and(|digest| {
                    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
    };
    let mut finalization_count = 0usize;
    let mut quality_route = None;
    let mut repository_gates = None;
    for change in changes.lines() {
        let Some(candidate) = change.strip_prefix("A\t") else {
            return Err(ObserverError::State {
                path: path.into(),
                message: "governance append revision contains a non-append change".into(),
            });
        };
        let evidence_kind = post_finalize_evidence_kind(work_item_id, candidate);
        if !allowed(candidate) && evidence_kind.is_none() {
            return Err(ObserverError::State {
                path: path.into(),
                message: "governance append revision contains a foreign path".into(),
            });
        }
        let tree_entry = git_text(root, &["ls-tree", &append_revision, "--", candidate])
            .ok_or_else(|| ObserverError::State {
                path: path.into(),
                message: "cannot inspect governance append receipt file mode".into(),
            })?;
        if !tree_entry.starts_with("100644 blob ") || !tree_entry.ends_with(candidate) {
            return Err(ObserverError::State {
                path: path.into(),
                message: "governance append receipt is not a regular non-symlink JSON file".into(),
            });
        }
        if allowed(candidate) {
            finalization_count += 1;
        } else if let Some(kind) = evidence_kind {
            let bytes = read_governance_append_blob(root, &append_revision, candidate, path)?;
            match kind {
                PostFinalizeEvidenceKind::QualityRoute => quality_route = Some(bytes),
                PostFinalizeEvidenceKind::RepositoryGates => repository_gates = Some(bytes),
            }
        }
    }
    if finalization_count == 0 {
        return Err(ObserverError::State {
            path: path.into(),
            message: "governance append revision contains no finalization receipt append".into(),
        });
    }
    match (quality_route.as_deref(), repository_gates.as_deref()) {
        (None, None) => {}
        (Some(quality_route), Some(repository_gates)) => validate_post_finalize_evidence_bundle(
            root,
            work_item_id,
            previous,
            &append_revision,
            quality_route,
            repository_gates,
            path,
        )?,
        _ => {
            return Err(ObserverError::State {
                path: path.into(),
                message: "governance append revision must include the complete post-finalize evidence bundle"
                    .into(),
            });
        }
    }
    Ok(())
}

pub(crate) fn resolve_resource_finalization_head(
    root: &Path,
    work_item_id: &str,
) -> Result<(ResourceFinalizationReceipt, PathBuf, Digest, u64), ObserverError> {
    let (receipt, path, digest) = read_resource_finalization_head(root, work_item_id)?;
    let prefix = format!("{work_item_id}.finalize.");
    let canonical_name = format!("{work_item_id}.finalize.json");
    let candidates =
        super::legacy_closeout_source::read_query_directory(root.join(".ai/decisions"))
            .map_err(|source| ObserverError::Read {
                path: root.join(".ai/decisions"),
                source,
            })?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                (name != canonical_name && name.starts_with(&prefix) && name.ends_with(".json"))
                    .then_some((entry.path(), name))
            })
            .map(|(candidate, name)| {
                let value = read_resource_finalization_transition(&candidate)?;
                let encoded =
                    serde_json::to_value(&value).map_err(|error| ObserverError::State {
                        path: candidate.clone(),
                        message: error.to_string(),
                    })?;
                let digest = cockpit_protocol::digest_json(&encoded).map_err(|error| {
                    ObserverError::State {
                        path: candidate.clone(),
                        message: error.to_string(),
                    }
                })?;
                let digest = digest.to_string();
                let expected = format!(
                    "{work_item_id}.finalize.{}.json",
                    digest.strip_prefix("sha256:").unwrap_or(&digest)
                );
                if name != expected {
                    return Err(ObserverError::State {
                        path: candidate,
                        message: "resource finalization transition filename digest mismatch".into(),
                    });
                }
                Ok((candidate, value))
            })
            .collect::<Result<Vec<_>, _>>()?;
    resolve_resource_finalization_head_from_observed(
        root,
        work_item_id,
        receipt,
        path,
        digest,
        candidates,
    )
}

pub(crate) fn resolve_resource_finalization_head_with_index(
    root: &Path,
    work_item_id: &str,
    index: &status_projection::FinalizationTransitionIndex,
) -> Result<(ResourceFinalizationReceipt, PathBuf, Digest, u64), ObserverError> {
    let (receipt, path, digest) = read_resource_finalization_head(root, work_item_id)?;
    let candidates = index
        .candidates(work_item_id)
        .iter()
        .map(|candidate| match candidate {
            status_projection::IndexedFinalizationTransition::Valid {
                path,
                digest,
                value,
            } => {
                let _validated_digest = digest;
                Ok((path.clone(), (**value).clone()))
            }
            status_projection::IndexedFinalizationTransition::Invalid { path, message } => {
                Err(ObserverError::State {
                    path: path.clone(),
                    message: message.clone(),
                })
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    resolve_resource_finalization_head_from_observed(
        root,
        work_item_id,
        receipt,
        path,
        digest,
        candidates,
    )
}

fn read_resource_finalization_head(
    root: &Path,
    work_item_id: &str,
) -> Result<(ResourceFinalizationReceipt, PathBuf, Digest), ObserverError> {
    let canonical = resource_finalization_decision_path(root, work_item_id);
    let receipt = read_resource_finalization_receipt(&canonical)?;
    let digest =
        cockpit_protocol::digest_json(&serde_json::to_value(&receipt).map_err(|error| {
            ObserverError::State {
                path: canonical.clone(),
                message: error.to_string(),
            }
        })?)
        .map_err(|error| ObserverError::State {
            path: canonical.clone(),
            message: error.to_string(),
        })?;
    Ok((receipt, canonical, digest))
}

fn resolve_resource_finalization_head_from_observed(
    root: &Path,
    work_item_id: &str,
    mut receipt: ResourceFinalizationReceipt,
    mut path: PathBuf,
    mut digest: Digest,
    mut candidates: Vec<(PathBuf, ResourceFinalizationTransitionReceipt)>,
) -> Result<(ResourceFinalizationReceipt, PathBuf, Digest, u64), ObserverError> {
    let schema_v2_root = receipt.is_post_merge_sync();
    if schema_v2_root && receipt.result.disposition != ResourceFinalizationDisposition::Retained {
        return Err(ObserverError::State {
            path: path.clone(),
            message: "schema-v2 post-merge sync canonical root must be Retained; Deleted must be an append-only transition".into(),
        });
    }
    let mut sequence = 0;
    loop {
        let matches = candidates
            .iter()
            .enumerate()
            .filter(|(_, (_, value))| value.predecessor_receipt_digest == digest)
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if matches.is_empty() {
            break;
        }
        if matches.len() != 1 {
            return Err(ObserverError::State {
                path: path.clone(),
                message: "resource finalization transition chain is forked".into(),
            });
        }
        let (next_path, transition) = candidates.remove(matches[0]);
        validate_resource_finalization_transition(&receipt, &transition, sequence + 1).map_err(
            |error| ObserverError::State {
                path: next_path.clone(),
                message: error.to_string(),
            },
        )?;
        validate_governance_append_revision(root, work_item_id, &receipt, &transition, &next_path)?;
        sequence += 1;
        receipt = transition.receipt;
        path = next_path;
        digest =
            cockpit_protocol::digest_json(&serde_json::to_value(&receipt).map_err(|error| {
                ObserverError::State {
                    path: path.clone(),
                    message: error.to_string(),
                }
            })?)
            .map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
    }
    if !candidates.is_empty() {
        return Err(ObserverError::State {
            path: candidates[0].0.clone(),
            message: "resource finalization transition has a missing or stale predecessor".into(),
        });
    }
    Ok((receipt, path, digest, sequence))
}

pub(crate) fn archived_contract_digest(
    root: &Path,
    work_item_id: &str,
) -> Result<(Contract, Digest), ObserverError> {
    let path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&path)?;
    let digest = Digest::sha256_bytes(&super::read_governance_bytes(&path).map_err(|source| {
        ObserverError::Read {
            path: path.clone(),
            source,
        }
    })?);
    Ok((contract, digest))
}

fn ensure_resource_runtime_identity(
    receipt: &ResourceFinalizationReceipt,
    runtime: &RuntimeContext,
    path: &Path,
) -> Result<(), ObserverError> {
    if receipt.runtime_version != runtime.runtime_version
        || receipt.runtime_digest != runtime.runtime_digest
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "resource finalization receipt Runtime identity does not match the executing Runtime".into(),
        });
    }
    Ok(())
}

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

fn historical_finalization_recovery_path(root: &Path, work_item_id: &str) -> PathBuf {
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
    let bytes = super::read_governance_bytes(path).map_err(|source| ObserverError::Read {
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

fn load_historical_finalization_recovery(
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
        let input_bytes = super::legacy_closeout_source::read_input_bytes(input_path)?;
        #[cfg(test)]
        input_capture_tests::after_capture();
        if let Ok(candidate) = parse_resource_finalization_receipt(input_path, &input_bytes)
            && matches!(
                candidate.historical.as_ref().map(|value| &value.kind),
                Some(HistoricalFinalizationKind::DirectMergeNoPr)
            )
        {
            #[cfg(test)]
            input_capture_tests::after_classification();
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

fn canonical_path(path: &Path) -> Result<PathBuf, ObserverError> {
    fs::canonicalize(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })
}

fn canonical_expected_path(path: &str) -> Result<PathBuf, ObserverError> {
    let path = Path::new(path);
    path.canonicalize()
        .or_else(|_| {
            if path.is_absolute() {
                Ok(path.to_path_buf())
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "expected path must be absolute",
                ))
            }
        })
        .map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })
}

fn worktree_paths_identical(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn git_dir_paths_identical(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn worktree_git_dir_reference(worktree: &Path) -> Option<PathBuf> {
    let git_file = worktree.join(".git");
    let metadata = fs::symlink_metadata(&git_file).ok()?;
    let value = if metadata.file_type().is_symlink() {
        fs::read_link(&git_file).ok()?
    } else if metadata.is_file() {
        let contents = super::read_governance_text(&git_file).ok()?;
        let target = contents.trim().strip_prefix("gitdir: ")?;
        PathBuf::from(target)
    } else {
        return None;
    };
    if value.is_absolute() {
        Some(value)
    } else {
        Some(worktree.join(value))
    }
}

fn git_common_dir(root: &Path) -> Result<PathBuf, ObserverError> {
    let reported = git_text(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok_or_else(|| ObserverError::State {
        path: root.to_path_buf(),
        message: "cannot determine Git common directory".into(),
    })?;
    canonical_path(Path::new(&reported))
}

fn post_merge_sync_error(root: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: root.join(".ai/decisions"),
        message: message.into(),
    }
}

fn commit_tree_and_parents(
    root: &Path,
    revision: &str,
) -> Result<(String, Vec<String>), ObserverError> {
    let output = git_text(root, &["show", "-s", "--format=%T %P", revision]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("post-merge sync commit is unavailable: {revision}"),
        )
    })?;
    let mut fields = output.split_whitespace();
    let tree = fields.next().unwrap_or_default().to_owned();
    let parents = fields.map(str::to_owned).collect::<Vec<_>>();
    if !valid_git_object_id(&tree) || parents.iter().any(|parent| !valid_git_object_id(parent)) {
        return Err(post_merge_sync_error(
            root,
            format!("post-merge sync commit metadata is invalid: {revision}"),
        ));
    }
    Ok((tree, parents))
}

fn is_ancestor(root: &Path, ancestor: &str, descendant: &str) -> Result<bool, ObserverError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(post_merge_sync_error(
            root,
            format!("cannot determine commit ancestry: {ancestor} -> {descendant}"),
        )),
    }
}

fn require_exact_parent_chain(
    root: &Path,
    revision: &str,
    expected_parents: &[&str],
) -> Result<(), ObserverError> {
    let (_, actual_parents) = commit_tree_and_parents(root, revision)?;
    if actual_parents
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        != expected_parents
    {
        return Err(post_merge_sync_error(
            root,
            format!("unexpected parent list for post-merge sync commit {revision}"),
        ));
    }
    Ok(())
}

fn git_blob_bytes(root: &Path, revision: &str, path: &str) -> Result<Vec<u8>, ObserverError> {
    let spec = format!("{revision}:{path}");
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", &spec])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "required committed blob could not be read: {spec}; Git status={}; stderr={}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(output.stdout)
}

fn git_json(root: &Path, revision: &str, path: &str) -> Result<serde_json::Value, ObserverError> {
    let bytes = git_blob_bytes(root, revision, path)?;
    super::reject_duplicate_json_keys(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("committed JSON has duplicate keys at {path}: {error}"),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("committed JSON is invalid at {path}: {error}"),
        )
    })
}

struct HistoricalGitCheckout {
    _directory: tempfile::TempDir,
    repository: PathBuf,
}

fn historical_clone_location(source: &Path) -> Result<(PathBuf, PathBuf), ObserverError> {
    let cwd = source.to_path_buf();
    #[cfg(windows)]
    let cwd = if cwd.as_os_str().len() > 200 {
        existing_windows_short_clone_source(source)?
    } else {
        cwd
    };
    let argument = PathBuf::from(".");
    let resolved = fs::canonicalize(cwd.join(&argument)).map_err(|source| ObserverError::Read {
        path: cwd.join(&argument),
        source,
    })?;
    if resolved != source {
        return Err(post_merge_sync_error(
            source,
            "local clone source identity changed",
        ));
    }
    Ok((cwd, argument))
}

#[cfg(windows)]
fn existing_windows_short_clone_source(source: &Path) -> Result<PathBuf, ObserverError> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let input: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let required = unsafe { GetShortPathNameW(input.as_ptr(), std::ptr::null_mut(), 0) };
    if required == 0 {
        return Err(ObserverError::Read {
            path: source.to_path_buf(),
            source: std::io::Error::last_os_error(),
        });
    }
    if required > 32768 {
        return Err(post_merge_sync_error(
            source,
            "invalid Windows short-name buffer size",
        ));
    }
    let mut output = vec![0u16; required as usize];
    let written = unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), required) };
    if written == 0 {
        return Err(ObserverError::Read {
            path: source.to_path_buf(),
            source: std::io::Error::last_os_error(),
        });
    }
    if written >= required {
        return Err(post_merge_sync_error(
            source,
            "Windows short-name source changed during lookup",
        ));
    }
    let alias = PathBuf::from(std::ffi::OsString::from_wide(&output[..written as usize]));
    if alias.as_os_str().len() > 200 {
        return Err(post_merge_sync_error(
            source,
            "no existing short source name fits the Windows Git bootstrap limit",
        ));
    }
    Ok(alias)
}

fn materialize_git_revision(
    root: &Path,
    revision: &str,
) -> Result<HistoricalGitCheckout, ObserverError> {
    let source = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    #[cfg(windows)]
    let use_bundle = source.as_os_str().len() > 200;
    #[cfg(not(windows))]
    let use_bundle = false;
    let (clone_cwd, clone_source) = if use_bundle {
        (source.to_path_buf(), PathBuf::new())
    } else {
        historical_clone_location(&source)?
    };
    let temp_root = std::env::temp_dir();
    let directory = tempfile::Builder::new()
        .prefix("cockpit-finalization-history-")
        .tempdir_in(&temp_root)
        .map_err(|source| ObserverError::Read {
            path: temp_root,
            source,
        })?;
    #[cfg(windows)]
    let (clone_cwd, clone_source) = if use_bundle {
        prepare_windows_source_bundle(&source, revision, directory.path())?
    } else {
        (clone_cwd, clone_source)
    };
    let mut checkout = HistoricalGitCheckout {
        repository: directory.path().join("repository"),
        _directory: directory,
    };
    let mut clone_command = Command::new("git");
    clone_command
        .current_dir(&clone_cwd)
        .args(["-c", "core.longpaths=true", "clone", "--quiet"]);
    if !use_bundle {
        clone_command.args(["--shared", "--local"]);
    }
    let clone = clone_command
        .args([
            "--no-checkout",
            "--config",
            "core.autocrlf=false",
            "--config",
            "core.longpaths=true",
        ])
        .arg("--")
        .arg(&clone_source)
        .arg(&checkout.repository)
        .output()
        .map_err(|source| ObserverError::Read {
            path: checkout.repository.clone(),
            source,
        })?;
    if !clone.status.success() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "cannot create an isolated historical checkout: {}",
                String::from_utf8_lossy(&clone.stderr).trim()
            ),
        ));
    }
    let detached = Command::new("git")
        .arg("-C")
        .arg(&checkout.repository)
        .args(["checkout", "--quiet", "--detach"])
        .arg(revision)
        .output()
        .map_err(|source| ObserverError::Read {
            path: checkout.repository.clone(),
            source,
        })?;
    if !detached.status.success() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "cannot materialize archive-stage revision {revision}: {}",
                String::from_utf8_lossy(&detached.stderr).trim()
            ),
        ));
    }
    checkout.repository =
        fs::canonicalize(&checkout.repository).map_err(|source| ObserverError::Read {
            path: checkout.repository.clone(),
            source,
        })?;
    #[cfg(windows)]
    if use_bundle {
        verify_windows_bundle_checkout(&source, revision, &checkout.repository)?;
    }
    Ok(checkout)
}

#[cfg(windows)]
fn windows_dos_metadata_locator(source: &Path) -> Result<PathBuf, ObserverError> {
    use std::os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    };
    for entry in [
        source.join(".git"),
        source.join(".git/HEAD"),
        source.join(".git/objects"),
    ] {
        let metadata = fs::symlink_metadata(&entry).map_err(|source| ObserverError::Read {
            path: entry.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0 {
            return Err(post_merge_sync_error(
                source,
                "Windows bundle source metadata is a reparse point",
            ));
        }
    }
    if !source.join(".git").is_dir() {
        return Err(post_merge_sync_error(
            source,
            "Windows long-source bundle requires an ordinary Git directory",
        ));
    }
    let alias = existing_windows_short_clone_source(source)?.join(".git");
    let mut units: Vec<u16> = alias.as_os_str().encode_wide().collect();
    if units.starts_with(&[92, 92, 63, 92]) && units.get(5) == Some(&58) {
        units.drain(..4);
    }
    for unit in &mut units {
        if *unit == 92 {
            *unit = 47;
        }
    }
    let locator = PathBuf::from(std::ffi::OsString::from_wide(&units));
    let canonical = fs::canonicalize(&locator).map_err(|source| ObserverError::Read {
        path: locator.clone(),
        source,
    })?;
    if canonical != source.join(".git") {
        return Err(post_merge_sync_error(
            source,
            "Windows bundle metadata source identity changed",
        ));
    }
    Ok(locator)
}

#[cfg(windows)]
fn windows_metadata_output(
    source: &Path,
    args: &[&std::ffi::OsStr],
) -> Result<Vec<u8>, ObserverError> {
    let cwd = source
        .ancestors()
        .find(|path| path.as_os_str().len() <= 200)
        .ok_or_else(|| post_merge_sync_error(source, "no short physical metadata cwd"))?;
    let locator = windows_dos_metadata_locator(source)?;
    let output = Command::new("git")
        .current_dir(cwd)
        .args(["-c", "core.longpaths=true", "--git-dir"])
        .arg(locator)
        .args(args)
        .output()
        .map_err(|source| ObserverError::Read {
            path: cwd.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(post_merge_sync_error(
            source,
            format!(
                "Windows metadata transport failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(output.stdout)
}

#[cfg(windows)]
fn prepare_windows_source_bundle(
    source: &Path,
    revision: &str,
    directory: &Path,
) -> Result<(PathBuf, PathBuf), ObserverError> {
    use std::ffi::OsStr;
    let bundle = directory.join("source.bundle");
    windows_metadata_output(
        source,
        &[
            OsStr::new("bundle"),
            OsStr::new("create"),
            bundle.as_os_str(),
            OsStr::new("--all"),
            OsStr::new(revision),
        ],
    )?;
    let cwd = source
        .ancestors()
        .find(|path| path.as_os_str().len() <= 200)
        .ok_or_else(|| post_merge_sync_error(source, "no short physical bundle cwd"))?;
    Ok((cwd.to_path_buf(), bundle))
}

#[cfg(windows)]
fn verify_windows_bundle_checkout(
    source: &Path,
    revision: &str,
    checkout: &Path,
) -> Result<(), ObserverError> {
    use std::ffi::OsStr;
    let requested_tree = format!("{revision}^{{tree}}");
    let expected_tree = windows_metadata_output(
        source,
        &[
            OsStr::new("rev-parse"),
            OsStr::new("--verify"),
            OsStr::new(&requested_tree),
        ],
    )?;
    let output = Command::new("git")
        .arg("-C")
        .arg(checkout)
        .args(["rev-parse", "HEAD", "HEAD^{tree}"])
        .output()
        .map_err(|source| ObserverError::Read {
            path: checkout.to_path_buf(),
            source,
        })?;
    let actual = String::from_utf8_lossy(&output.stdout);
    let mut lines = actual.lines();
    if !output.status.success()
        || lines.next() != Some(revision)
        || lines.next() != Some(String::from_utf8_lossy(&expected_tree).trim())
    {
        return Err(post_merge_sync_error(
            source,
            "Windows bundle checkout HEAD/tree identity mismatch",
        ));
    }
    Ok(())
}

struct FinishAttemptBindings {
    repository_id: String,
    contract_digest: Digest,
    scope_digest: Digest,
    snapshot_digest: Digest,
    runtime_version: String,
    runtime_digest: Digest,
}

fn finish_attempt_bindings(
    root: &Path,
    work_item_id: &str,
    source_head: &str,
    finish_revision: &str,
) -> Result<FinishAttemptBindings, ObserverError> {
    let contract_path = format!(".ai/work-items/active/{work_item_id}.contract.json");
    let contract = git_json(root, source_head, &contract_path)?;
    if contract["workItemId"] != serde_json::json!(work_item_id) {
        return Err(post_merge_sync_error(
            root,
            "source PR Contract does not identify the finish-stage Work Item",
        ));
    }
    let contract_digest = super::canonical_contract_digest(&contract).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("source PR Contract digest is invalid: {error}"),
        )
    })?;
    let scope_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "scope": contract.get("scope").cloned().unwrap_or_else(|| serde_json::json!([])),
    }))
    .map_err(|error| {
        post_merge_sync_error(
            root,
            format!("source PR Contract scope digest is invalid: {error}"),
        )
    })?;
    let verification = git_json(
        root,
        finish_revision,
        &format!(".ai/evidence/{work_item_id}.verification.json"),
    )?;
    let runtime_digest: Digest = serde_json::from_value(verification["runtimeDigest"].clone())
        .map_err(|error| {
            post_merge_sync_error(
                root,
                format!("finish-stage Runtime digest is invalid: {error}"),
            )
        })?;
    let snapshot_digest: Digest = serde_json::from_value(
        verification["repositorySnapshotDigest"].clone(),
    )
    .map_err(|error| {
        post_merge_sync_error(
            root,
            format!("finish-stage repository snapshot digest is invalid: {error}"),
        )
    })?;
    let runtime_version = verification["runtimeVersion"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| post_merge_sync_error(root, "finish-stage Runtime version is missing"))?
        .to_owned();
    if verification["passed"] != serde_json::json!(true)
        || verification["repositoryId"] != serde_json::json!(super::repository_id(root).to_string())
        || verification["contractDigest"] != serde_json::json!(contract_digest.to_string())
        || verification["receipt"]["passed"] != serde_json::json!(true)
        || verification["receipt"]["runtimeVersion"] != serde_json::json!(runtime_version)
        || verification["receipt"]["runtimeDigest"] != serde_json::json!(runtime_digest.to_string())
    {
        return Err(post_merge_sync_error(
            root,
            "finish-stage verification does not bind the source Contract and Runtime identity",
        ));
    }
    Ok(FinishAttemptBindings {
        repository_id: super::repository_id(root).to_string(),
        contract_digest,
        scope_digest,
        snapshot_digest,
        runtime_version,
        runtime_digest,
    })
}

fn finish_checkpoint_matches(
    checkpoint: &serde_json::Value,
    filename_digest: &str,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    const COMMON_FIELDS: &[&str] = &[
        "checkpointId",
        "protocolVersion",
        "schemaVersion",
        "kind",
        "state",
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
        "contractDigest",
        "contractExecutionScopeDigest",
        "repositorySnapshotDigest",
        "postExecutionIdentityValidated",
        "commands",
        "createdAt",
        "passed",
    ];
    let run = checkpoint["kind"] == "verification_run_checkpoint";
    let state = checkpoint["state"].as_str().unwrap_or_default();
    let state_fields: &[&str] = match (run, state) {
        (true, "run_prepared") => &["runId"],
        (true, "run_completed") => &["runId", "parentAttemptId"],
        (true, "interrupted") => &[
            "runId",
            "completedNodes",
            "completedReceipts",
            "unavailableNodes",
            "unstartedNodes",
            "diagnostic",
        ],
        (false, "execution_prepared" | "node_execution_completed") => &[
            "executionId",
            "executionRecords",
            "processesSpawned",
            "receipt",
        ],
        (false, "execution_outcome_unavailable") => &[
            "executionId",
            "executionRecords",
            "processesSpawned",
            "receipt",
            "diagnostic",
        ],
        _ => return false,
    };
    let Some(object) = checkpoint.as_object() else {
        return false;
    };
    let Some(checkpoint_id) = checkpoint["checkpointId"]
        .as_str()
        .and_then(|value| value.parse::<Digest>().ok())
    else {
        return false;
    };
    let mut unsigned = object.clone();
    unsigned.remove("checkpointId");
    if object.len() != COMMON_FIELDS.len() + state_fields.len()
        || object.keys().any(|key| {
            !COMMON_FIELDS.contains(&key.as_str()) && !state_fields.contains(&key.as_str())
        })
        || filename_digest
            != checkpoint_id
                .to_string()
                .strip_prefix("sha256:")
                .unwrap_or_default()
        || cockpit_protocol::digest_json(&serde_json::Value::Object(unsigned)).ok()
            != Some(checkpoint_id)
        || checkpoint["protocolVersion"] != 1
        || checkpoint["schemaVersion"] != 1
        || (!run && checkpoint["kind"] != "verification_execution_checkpoint")
        || checkpoint["workItemId"] != work_item_id
        || checkpoint["repositoryId"] != bindings.repository_id
        || checkpoint["runtimeVersion"] != bindings.runtime_version
        || checkpoint["runtimeDigest"] != bindings.runtime_digest.to_string()
        || checkpoint["contractDigest"] != bindings.contract_digest.to_string()
        || checkpoint["contractExecutionScopeDigest"] != bindings.scope_digest.to_string()
        || checkpoint["repositorySnapshotDigest"] != bindings.snapshot_digest.to_string()
        || checkpoint["passed"] != false
        || checkpoint["postExecutionIdentityValidated"] != false
        || !checkpoint["createdAt"]
            .as_str()
            .is_some_and(|value| chrono::DateTime::parse_from_rfc3339(value).is_ok())
        || !finish_checkpoint_digest(&checkpoint[if run { "runId" } else { "executionId" }])
    {
        return false;
    }
    let Some(commands) = finish_attempt_command_index(checkpoint, bindings)
        .filter(|commands| !commands.is_empty() && (run || commands.len() == 1))
    else {
        return false;
    };
    for command in checkpoint["commands"].as_array().into_iter().flatten() {
        let fields = [
            "nodeId",
            "program",
            "args",
            "scope",
            "stage",
            "runner",
            "runtimeDigest",
            "baseCommit",
            "timeoutSeconds",
            "commandDigest",
        ];
        let Some(object) = command.as_object() else {
            return false;
        };
        if object.len() != fields.len() + usize::from(run)
            || object
                .keys()
                .any(|key| !fields.contains(&key.as_str()) && !(run && key == "plannedNode"))
        {
            return false;
        }
        if run {
            let node = &command["plannedNode"];
            if ["nodeId", "program", "args", "timeoutSeconds"]
                .iter()
                .any(|key| node[*key] != command[*key])
                || node["identityBinding"]["commandDigest"] != command["commandDigest"]
                || node["identityBinding"]["repositoryId"] != checkpoint["repositoryId"]
                || node["identityBinding"]["repositorySnapshotDigest"]
                    != checkpoint["repositorySnapshotDigest"]
                || node["identityBinding"]["runtimeDigest"] != checkpoint["runtimeDigest"]
            {
                return false;
            }
        }
    }
    match state {
        "run_prepared" => true,
        "run_completed" => finish_checkpoint_digest(&checkpoint["parentAttemptId"]),
        "interrupted" => {
            finish_interrupted_checkpoint_matches(checkpoint, &commands, work_item_id, bindings)
        }
        "execution_prepared" => {
            checkpoint["receipt"].is_null()
                && checkpoint["executionRecords"]
                    .as_array()
                    .is_some_and(Vec::is_empty)
                && checkpoint["processesSpawned"].as_u64() == Some(0)
        }
        "node_execution_completed" => {
            finish_checkpoint_receipt_matches(
                &checkpoint["receipt"],
                &commands,
                work_item_id,
                bindings,
            ) && checkpoint["executionRecords"] == checkpoint["receipt"]["executionRecords"]
                && checkpoint["processesSpawned"] == checkpoint["receipt"]["processesSpawned"]
        }
        "execution_outcome_unavailable" => {
            checkpoint["receipt"].is_null()
                && checkpoint["executionRecords"]
                    .as_array()
                    .is_some_and(Vec::is_empty)
                && checkpoint["processesSpawned"].is_null()
                && finish_checkpoint_diagnostic(&checkpoint["diagnostic"], "code")
                && checkpoint["diagnostic"]["code"] == "executor_outcome_unavailable"
        }
        _ => false,
    }
}

fn finish_checkpoint_digest(value: &serde_json::Value) -> bool {
    value
        .as_str()
        .is_some_and(|value| value.parse::<Digest>().is_ok())
}

fn finish_checkpoint_diagnostic(value: &serde_json::Value, discriminator: &str) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == 2
            && value[discriminator]
                .as_str()
                .is_some_and(|value| !value.trim().is_empty())
            && value["message"]
                .as_str()
                .is_some_and(|value| !value.trim().is_empty())
    })
}

fn finish_checkpoint_receipt_matches(
    value: &serde_json::Value,
    commands: &BTreeMap<String, (String, u64)>,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    use cockpit_verification::{PlannedAction, PlannedSatisfaction, PlannedState};
    let Ok(receipt) =
        serde_json::from_value::<cockpit_verification::VerificationReceipt>(value.clone())
    else {
        return false;
    };
    if receipt
        .work_item_id
        .as_deref()
        .is_some_and(|id| id != work_item_id)
        || receipt
            .repository_id
            .as_deref()
            .is_some_and(|id| id != bindings.repository_id)
        || receipt
            .runtime_version
            .as_deref()
            .is_some_and(|version| version != bindings.runtime_version)
        || receipt
            .runtime_digest
            .as_deref()
            .is_some_and(|digest| digest != bindings.runtime_digest.to_string())
        || !finish_attempt_receipt_matches_commands(
            &receipt,
            commands,
            receipt.processes_spawned as u64,
        )
    {
        return false;
    }
    let common_timeout = commands
        .values()
        .next()
        .map(|(_, timeout)| *timeout)
        .filter(|timeout| commands.values().all(|(_, value)| value == timeout));
    let protected_executed = receipt
        .execution_records
        .iter()
        .filter(|record| {
            record.spawned
                && receipt
                    .results
                    .iter()
                    .any(|result| result.node_id == record.node_id && result.protected)
        })
        .count();
    if receipt.timeout_seconds != common_timeout
        || receipt
            .nodes_executed
            .checked_add(receipt.nodes_reused)
            .is_none_or(|count| count > receipt.nodes_planned)
        || receipt.max_concurrent_processes > receipt.nodes_executed
        || (receipt.max_concurrent_processes == 0) != (receipt.nodes_executed == 0)
        || receipt.rerun_stale
            != receipt
                .results
                .iter()
                .filter(|result| {
                    result.action == PlannedAction::Execute && result.state == PlannedState::Stale
                })
                .count()
        || receipt.rerun_unknown
            != receipt
                .results
                .iter()
                .filter(|result| {
                    result.action == PlannedAction::Execute && result.state == PlannedState::Unknown
                })
                .count()
        || receipt.protected_nodes_executed != protected_executed
        || receipt.protected_nodes_skipped
            != receipt
                .results
                .iter()
                .filter(|result| result.protected && result.reused)
                .count()
        || receipt.results.iter().any(|result| {
            result.reused != (result.action == PlannedAction::Reuse)
                || result.reused != (result.satisfied_by == PlannedSatisfaction::ReusedReceipt)
                || (result.reused && (!result.passed || result.timed_out))
                || result
                    .output_digest
                    .as_ref()
                    .is_some_and(|digest| digest.parse::<Digest>().is_err())
        })
    {
        return false;
    }
    receipt.execution_records.iter().all(|record| {
        let result = receipt
            .results
            .iter()
            .find(|result| result.node_id == record.node_id);
        record.deadline_ms > 0
            && (!record.passed || record.termination_signal.is_none())
            && (record.spawned
                || (record.exit_code.is_none()
                    && !record.timed_out
                    && record.termination_signal.is_none()))
            && [&record.stdout_hex, &record.stderr_hex]
                .iter()
                .all(|output| {
                    output.len() % 2 == 0
                        && output
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
            && result.is_some_and(|result| {
                result.output_truncated == (record.stdout_truncated || record.stderr_truncated)
            })
    })
}

fn finish_interrupted_checkpoint_matches(
    checkpoint: &serde_json::Value,
    commands: &BTreeMap<String, (String, u64)>,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    let (Some(completed), Some(receipts), Some(unavailable), Some(unstarted)) = (
        checkpoint["completedNodes"].as_array(),
        checkpoint["completedReceipts"].as_array(),
        checkpoint["unavailableNodes"].as_array(),
        checkpoint["unstartedNodes"].as_array(),
    ) else {
        return false;
    };
    if !finish_checkpoint_diagnostic(&checkpoint["diagnostic"], "phase") {
        return false;
    }
    let mut observed = BTreeSet::new();
    let mut completed_nodes = Vec::new();
    for receipt in receipts {
        let Some(results) = receipt["results"]
            .as_array()
            .filter(|results| !results.is_empty())
        else {
            return false;
        };
        let mut subset = BTreeMap::new();
        for result in results {
            let Some(node) = result["nodeId"].as_str() else {
                return false;
            };
            let Some(command) = commands.get(node) else {
                return false;
            };
            if !observed.insert(node.to_owned()) {
                return false;
            }
            subset.insert(node.to_owned(), command.clone());
            completed_nodes.push(serde_json::json!(node));
        }
        if !finish_checkpoint_receipt_matches(receipt, &subset, work_item_id, bindings) {
            return false;
        }
    }
    if *completed != completed_nodes {
        return false;
    }
    for unavailable in unavailable {
        let Some(node) = unavailable["nodeId"].as_str() else {
            return false;
        };
        if unavailable
            .as_object()
            .is_none_or(|object| object.len() != 3)
            || unavailable["executionState"] != "unknown"
            || !unavailable["diagnostic"].is_string()
            || !commands.contains_key(node)
            || !observed.insert(node.to_owned())
        {
            return false;
        }
    }
    for node in unstarted {
        let Some(node) = node.as_str() else {
            return false;
        };
        if !commands.contains_key(node) || !observed.insert(node.to_owned()) {
            return false;
        }
    }
    observed.len() == commands.len()
}

fn validate_finish_checkpoint_parent(
    root: &Path,
    revision: &str,
    preserved_revision: &str,
    checkpoint: &serde_json::Value,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> Result<(), ObserverError> {
    if checkpoint["kind"] != "verification_run_checkpoint" || checkpoint["state"] != "run_completed"
    {
        return Ok(());
    }
    let suffix = checkpoint["parentAttemptId"]
        .as_str()
        .and_then(|id| id.strip_prefix("sha256:"))
        .unwrap_or_default();
    let path = format!(".ai/evidence/{work_item_id}.verification-attempt.{suffix}.json");
    let parent = git_json(root, revision, &path)?;
    let mut commands = checkpoint["commands"].clone();
    for command in commands.as_array_mut().into_iter().flatten() {
        if let Some(command) = command.as_object_mut() {
            command.remove("plannedNode");
        }
    }
    if parent["kind"] != "verification_attempt"
        || parent["state"] != "execution_completed"
        || parent["passed"] != true
        || parent["runId"] != checkpoint["runId"]
        || parent["commands"] != commands
        || !finish_attempt_matches(&parent, suffix, work_item_id, bindings)
    {
        return Err(post_merge_sync_error(
            root,
            "run checkpoint does not link an actual successful attempt",
        ));
    }
    require_same_git_blob(root, revision, preserved_revision, &path)?;
    Ok(())
}

fn finish_attempt_matches(
    attempt: &serde_json::Value,
    filename_digest: &str,
    work_item_id: &str,
    bindings: &FinishAttemptBindings,
) -> bool {
    if matches!(
        attempt["kind"].as_str(),
        Some("verification_run_checkpoint" | "verification_execution_checkpoint")
    ) {
        return finish_checkpoint_matches(attempt, filename_digest, work_item_id, bindings);
    }
    let Some(attempt_id) = attempt
        .get("attemptId")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| value.parse::<Digest>().ok())
    else {
        return false;
    };
    let mut unsigned = attempt.clone();
    let Some(unsigned_object) = unsigned.as_object_mut() else {
        return false;
    };
    unsigned_object.remove("attemptId");
    let Ok(content_digest) = cockpit_protocol::digest_json(&unsigned) else {
        return false;
    };
    let state = attempt["state"].as_str().unwrap_or_default();
    let passed = attempt["passed"].as_bool();
    let process_count = attempt["processesSpawned"].as_u64();
    let records = attempt
        .get("executionRecords")
        .and_then(serde_json::Value::as_array);
    if filename_digest
        != attempt_id
            .to_string()
            .strip_prefix("sha256:")
            .unwrap_or_default()
        || content_digest != attempt_id
        || attempt["protocolVersion"] != serde_json::json!(1)
        || attempt["schemaVersion"] != serde_json::json!(1)
        || attempt["kind"] != serde_json::json!("verification_attempt")
        || attempt["workItemId"] != serde_json::json!(work_item_id)
        || attempt["repositoryId"] != serde_json::json!(bindings.repository_id)
        || attempt["contractDigest"] != serde_json::json!(bindings.contract_digest.to_string())
        || attempt["contractExecutionScopeDigest"]
            != serde_json::json!(bindings.scope_digest.to_string())
        || attempt["repositorySnapshotDigest"]
            != serde_json::json!(bindings.snapshot_digest.to_string())
        || attempt["runtimeVersion"] != serde_json::json!(bindings.runtime_version)
        || attempt["runtimeDigest"] != serde_json::json!(bindings.runtime_digest.to_string())
        || !attempt["createdAt"]
            .as_str()
            .is_some_and(|value| chrono::DateTime::parse_from_rfc3339(value).is_ok())
        || passed.is_none()
        || process_count.is_none()
        || records.is_none()
    {
        return false;
    }

    let Some(commands) = finish_attempt_command_index(attempt, bindings) else {
        return false;
    };

    match state {
        "precondition_rejected" => {
            passed == Some(false)
                && process_count == Some(0)
                && records.is_some_and(Vec::is_empty)
                && attempt["receipt"].is_null()
        }
        "execution_failed" | "execution_completed" | "formal_receipt_rejected" => {
            let Some(receipt_value) = attempt.get("receipt").filter(|value| !value.is_null())
            else {
                return false;
            };
            let Ok(receipt) = serde_json::from_value::<cockpit_verification::VerificationReceipt>(
                receipt_value.clone(),
            ) else {
                return false;
            };
            let expected_passed = state != "execution_failed";
            let receipt_records =
                serde_json::to_value(&receipt.execution_records).unwrap_or_default();
            let state_consistent = match state {
                "execution_failed" => passed == Some(false),
                "execution_completed" => passed == Some(true),
                "formal_receipt_rejected" => {
                    passed == Some(true)
                        && attempt["diagnostic"]["code"]
                            .as_str()
                            .is_some_and(|value| !value.is_empty())
                        && attempt["diagnostic"]["message"]
                            .as_str()
                            .is_some_and(|value| !value.is_empty())
                }
                _ => false,
            };
            receipt.work_item_id.as_deref() == Some(work_item_id)
                && receipt.repository_id.as_deref() == Some(bindings.repository_id.as_str())
                && receipt.runtime_version.as_deref() == Some(bindings.runtime_version.as_str())
                && receipt.runtime_digest.as_deref()
                    == Some(bindings.runtime_digest.to_string().as_str())
                && receipt.passed == expected_passed
                && attempt["executionRecords"] == receipt_records
                && attempt["processesSpawned"].as_u64() == Some(receipt.processes_spawned as u64)
                && state_consistent
                && finish_attempt_receipt_matches_commands(
                    &receipt,
                    &commands,
                    process_count.unwrap_or_default(),
                )
        }
        _ => false,
    }
}

fn finish_attempt_command_index(
    attempt: &serde_json::Value,
    bindings: &FinishAttemptBindings,
) -> Option<BTreeMap<String, (String, u64)>> {
    let commands = attempt.get("commands")?.as_array()?;
    let mut index = BTreeMap::new();
    for command in commands {
        let node_id = command
            .get("nodeId")
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())?;
        let command_digest = command
            .get("commandDigest")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<Digest>().ok())?
            .to_string();
        let runtime_digest = command
            .get("runtimeDigest")
            .and_then(serde_json::Value::as_str)
            .and_then(|value| value.parse::<Digest>().ok())?;
        let timeout_seconds = command
            .get("timeoutSeconds")
            .and_then(serde_json::Value::as_u64)
            .filter(|value| *value > 0)?;
        if command
            .get("program")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|value| value.trim().is_empty())
            || !command
                .get("args")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|values| values.iter().all(serde_json::Value::is_string))
            || !command
                .get("scope")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|values| values.iter().all(serde_json::Value::is_string))
            || command
                .get("stage")
                .and_then(serde_json::Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
            || command
                .get("runner")
                .and_then(serde_json::Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
            || command.get("baseCommit").is_none_or(|value| {
                !value.is_null() && !value.as_str().is_some_and(valid_git_object_id)
            })
            || runtime_digest != bindings.runtime_digest
            || index
                .insert(node_id.to_owned(), (command_digest, timeout_seconds))
                .is_some()
        {
            return None;
        }
    }
    Some(index)
}

fn finish_attempt_receipt_matches_commands(
    receipt: &cockpit_verification::VerificationReceipt,
    commands: &BTreeMap<String, (String, u64)>,
    attempt_processes_spawned: u64,
) -> bool {
    if commands.is_empty()
        || receipt.nodes_planned != commands.len()
        || receipt.results.len() != commands.len()
        || receipt.nodes_executed != receipt.execution_records.len()
    {
        return false;
    }

    let mut results_by_node = BTreeMap::new();
    for result in &receipt.results {
        if !commands.contains_key(&result.node_id)
            || results_by_node
                .insert(result.node_id.as_str(), result)
                .is_some()
        {
            return false;
        }
    }
    if results_by_node.len() != commands.len()
        || receipt.nodes_reused
            != receipt
                .results
                .iter()
                .filter(|result| result.reused)
                .count()
        || receipt.passed != receipt.results.iter().all(|result| result.passed)
    {
        return false;
    }

    let mut record_ids = BTreeSet::new();
    let mut processes_spawned = 0_u64;
    let mut process_spawn_failures = 0_u64;
    for record in &receipt.execution_records {
        let Some((command_digest, timeout_seconds)) = commands.get(&record.node_id) else {
            return false;
        };
        if !record_ids.insert(record.node_id.as_str())
            || record.command_digest != *command_digest
            || record.timeout_seconds != *timeout_seconds
        {
            return false;
        }
        let Some(result) = results_by_node.get(record.node_id.as_str()) else {
            return false;
        };
        if result.reused || result.passed != record.passed || result.timed_out != record.timed_out {
            return false;
        }
        if record.passed && (!record.spawned || record.exit_code != Some(0) || record.timed_out) {
            return false;
        }
        if record.spawned {
            processes_spawned = processes_spawned.saturating_add(1);
        } else {
            process_spawn_failures = process_spawn_failures.saturating_add(1);
        }
    }

    let passed_non_reused_results_have_records = receipt
        .results
        .iter()
        .filter(|result| result.passed && !result.reused)
        .all(|result| record_ids.contains(result.node_id.as_str()));

    passed_non_reused_results_have_records
        && attempt_processes_spawned == processes_spawned
        && receipt.processes_spawned as u64 == processes_spawned
        && receipt.process_spawn_failures as u64 == process_spawn_failures
}

fn validate_finish_attempt_history(
    root: &Path,
    work_item_id: &str,
    source_head: &str,
    finish_revision: &str,
    sync_merge: &str,
) -> Result<(), ObserverError> {
    let range = format!("{source_head}..{finish_revision}");
    let commits =
        git_text(root, &["rev-list", "--first-parent", "--reverse", &range]).ok_or_else(|| {
            post_merge_sync_error(root, "cannot enumerate finish-stage first-parent history")
        })?;
    let commits = commits
        .lines()
        .filter(|commit| !commit.is_empty())
        .collect::<Vec<_>>();
    if commits.last().copied() != Some(finish_revision) {
        return Err(post_merge_sync_error(
            root,
            "finish revision is not on the exact first-parent chain from the source PR head",
        ));
    }
    let bindings = finish_attempt_bindings(root, work_item_id, source_head, finish_revision)?;
    let mut predecessor = source_head;
    for commit in commits.iter().take(commits.len().saturating_sub(1)) {
        require_exact_parent_chain(root, commit, &[predecessor])?;
        let changes = git_text(
            root,
            &[
                "diff-tree",
                "--raw",
                "--no-commit-id",
                "-r",
                "--no-renames",
                predecessor,
                commit,
            ],
        )
        .ok_or_else(|| post_merge_sync_error(root, "cannot inspect pre-finish commit"))?;
        let prefix = format!(".ai/evidence/{work_item_id}.verification-attempt.");
        let (metadata, path) = changes.trim_end().split_once('\t').ok_or_else(|| {
            post_merge_sync_error(root, "pre-finish commit must append one attempt artifact")
        })?;
        let fields = metadata.split_whitespace().collect::<Vec<_>>();
        if changes.lines().count() != 1
            || fields.len() != 5
            || fields[0] != ":000000"
            || fields[1] != "100644"
            || fields[4] != "A"
            || !path.starts_with(&prefix)
            || !path.ends_with(".json")
        {
            return Err(post_merge_sync_error(
                root,
                format!(
                    "pre-finish commit contains a change other than one immutable verification attempt: {commit}"
                ),
            ));
        }
        let suffix = path
            .strip_prefix(&prefix)
            .and_then(|value| value.strip_suffix(".json"))
            .ok_or_else(|| {
                post_merge_sync_error(root, "verification attempt artifact path is malformed")
            })?;
        if suffix.len() != 64 || !suffix.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(post_merge_sync_error(
                root,
                "verification attempt filename digest is malformed",
            ));
        }
        let attempt = git_json(root, commit, path)?;
        if !finish_attempt_matches(&attempt, suffix, work_item_id, &bindings) {
            return Err(post_merge_sync_error(
                root,
                "verification attempt content, Runtime receipt, or Contract/snapshot identity binding is invalid",
            ));
        }
        validate_finish_checkpoint_parent(
            root,
            finish_revision,
            sync_merge,
            &attempt,
            work_item_id,
            &bindings,
        )?;
        require_same_git_blob(root, commit, sync_merge, path)?;
        predecessor = commit;
    }
    require_exact_parent_chain(root, finish_revision, &[predecessor])?;
    Ok(())
}

fn local_archive_regular_json(
    root: &Path,
    revision: &str,
    path: &str,
) -> Result<serde_json::Value, ObserverError> {
    if !git_text(root, &["ls-tree", revision, "--", path])
        .is_some_and(|entry| entry.starts_with("100644 blob "))
    {
        return Err(post_merge_sync_error(
            root,
            format!("archive transition requires a regular committed record: {path}"),
        ));
    }
    git_json(root, revision, path)
}

fn local_finish_retry_is_bound(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    predecessor: &serde_json::Value,
    finish: &serde_json::Value,
) -> Result<bool, ObserverError> {
    let Some(path) = predecessor["recoveryRetryDecisionPath"].as_str() else {
        return Ok(false);
    };
    let Some(digest) = predecessor["recoveryRetryDecisionDigest"].as_str() else {
        return Ok(false);
    };
    let prefix = format!(".ai/decisions/{work_item_id}.recovery");
    let versioned = path
        .strip_prefix(&format!("{prefix}."))
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|name| {
            name.len() == 64
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        });
    if predecessor["recoveryRetryPending"] != true
        || predecessor["state"] != "checkpointed"
        || (path != format!("{prefix}.json") && !versioned)
        || finish["recoveryRetryConsumed"]["decisionPath"] != path
        || finish["recoveryRetryConsumed"]["decisionDigest"] != digest
        || !finish["taskOutcomeProjectionPolicy"].is_object()
        || !finish["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_object()
    {
        return Ok(false);
    }
    let decision = local_archive_regular_json(root, finish_revision, path)?;
    let actual = cockpit_protocol::digest_json(&decision)
        .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
    Ok(actual.to_string() == digest
        && decision["decision"] == "retry"
        && decision["workItemId"] == work_item_id
        && decision["predecessorWorkItemId"] == work_item_id)
}

fn finish_has_policy_bound_task_outcome_projection(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    allow_local_retry: bool,
) -> Result<bool, ObserverError> {
    use cockpit_protocol::{
        TASK_OUTCOME_JSON_FORMAT, TASK_OUTCOME_JSON_SCHEMA_VERSION, TASK_OUTCOME_MARKDOWN_RENDERER,
        TASK_OUTCOME_MARKDOWN_RENDERER_VERSION, TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION,
        TaskOutcomeProjectionFinishBinding, TaskOutcomeProjectionPolicy,
    };

    let active = format!(".ai/work-items/active/{work_item_id}");
    let parent = single_parent(root, finish_revision)?;
    let predecessor = git_json(root, &parent, &format!("{active}.summary.json"))?;
    let finish = git_json(root, finish_revision, &format!("{active}.summary.json"))?;
    let retry = allow_local_retry
        && local_finish_retry_is_bound(root, work_item_id, finish_revision, &predecessor, &finish)?;
    let predecessor_policy = if retry || predecessor["taskOutcomeProjectionPolicy"].is_null() {
        None
    } else {
        Some(
            serde_json::from_value::<TaskOutcomeProjectionPolicy>(
                predecessor["taskOutcomeProjectionPolicy"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("pre-finish projection policy is invalid: {error}"),
                )
            })?,
        )
    };
    if !retry && !predecessor["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null() {
        return Err(post_merge_sync_error(
            root,
            "pre-finish Summary already contains a Task Outcome finish binding",
        ));
    }
    let finish_policy = if finish["taskOutcomeProjectionPolicy"].is_null() {
        None
    } else {
        Some(
            serde_json::from_value::<TaskOutcomeProjectionPolicy>(
                finish["taskOutcomeProjectionPolicy"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("finish projection policy is invalid: {error}"),
                )
            })?,
        )
    };
    let finish_binding = if finish["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null()
    {
        None
    } else {
        Some(
            serde_json::from_value::<TaskOutcomeProjectionFinishBinding>(
                finish["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("finish projection binding is invalid: {error}"),
                )
            })?,
        )
    };
    match (finish_policy, finish_binding) {
        (None, None) if predecessor_policy.is_none() => Ok(false),
        (Some(policy), Some(binding)) => {
            let policy_digest = cockpit_protocol::digest_json(&policy)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
            if predecessor_policy
                .as_ref()
                .is_some_and(|predecessor| predecessor != &policy)
                || policy.schema_version != TASK_OUTCOME_PROJECTION_POLICY_SCHEMA_VERSION
                || policy.json_format != TASK_OUTCOME_JSON_FORMAT
                || policy.json_schema_version != TASK_OUTCOME_JSON_SCHEMA_VERSION
                || policy.markdown_renderer != TASK_OUTCOME_MARKDOWN_RENDERER
                || policy.markdown_renderer_version != TASK_OUTCOME_MARKDOWN_RENDERER_VERSION
                || policy.work_item_id != work_item_id
                || policy.repository_id.trim().is_empty()
                || policy.producer_runtime_version.trim().is_empty()
                || binding.schema_version != 1
                || binding.projection_policy_digest != policy_digest
            {
                return Err(post_merge_sync_error(
                    root,
                    "fixed finish Task Outcome policy or binding is unsupported or inconsistent",
                ));
            }
            let report =
                git_blob_bytes(root, finish_revision, &format!("{active}.task-report.json"))?;
            let markdown =
                git_blob_bytes(root, finish_revision, &format!("{active}.task-report.md"))?;
            if binding.task_report_json_digest != Digest::sha256_bytes(&report)
                || binding.task_report_markdown_digest != Digest::sha256_bytes(&markdown)
            {
                return Err(post_merge_sync_error(
                    root,
                    "fixed finish Task Outcome binding does not match report bytes",
                ));
            }
            Ok(true)
        }
        _ => Err(post_merge_sync_error(
            root,
            "Task Outcome projection policy was removed, introduced, or left unbound at finish",
        )),
    }
}

fn validate_archive_stage_bytes(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    archive_revision: &str,
) -> Result<(), ObserverError> {
    validate_archive_stage_bytes_with_retry(
        root,
        work_item_id,
        finish_revision,
        archive_revision,
        false,
    )
}

fn validate_archive_stage_bytes_with_retry(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    archive_revision: &str,
    allow_local_retry: bool,
) -> Result<(), ObserverError> {
    let active = format!(".ai/work-items/active/{work_item_id}");
    let archive = format!(".ai/work-items/archive/{work_item_id}");
    let policy_bound_projection = finish_has_policy_bound_task_outcome_projection(
        root,
        work_item_id,
        finish_revision,
        allow_local_retry,
    )?;
    let source_report =
        git_blob_bytes(root, finish_revision, &format!("{active}.task-report.json"))?;
    let report_value: serde_json::Value =
        serde_json::from_slice(&source_report).map_err(|error| {
            post_merge_sync_error(
                root,
                format!("finish-stage Task Outcome report is invalid: {error}"),
            )
        })?;
    let cutoff_bound_report = report_value
        .get("usage")
        .is_some_and(|usage| !usage.is_null());
    let mut expected_artifacts = Vec::new();
    for suffix in [
        "contract.json",
        "summary.json",
        "task-report.json",
        "task-report.md",
        "events.jsonl",
    ] {
        let source = git_blob_bytes(root, finish_revision, &format!("{active}.{suffix}"))?;
        let expected =
            if cutoff_bound_report && matches!(suffix, "task-report.json" | "task-report.md") {
                source
            } else {
                super::normalized_archive_artifact_bytes(suffix, &source, work_item_id)?
            };
        expected_artifacts.push((suffix, expected));
    }
    let finish_outcome = git_blob_bytes(root, finish_revision, &format!("{active}.outcome.json"))?;
    let mut outcome =
        super::normalized_archive_artifact_bytes("outcome.json", &finish_outcome, work_item_id)?;
    let task_report_digest = expected_artifacts
        .iter()
        .find(|(suffix, _)| *suffix == "task-report.json")
        .map(|(_, bytes)| Digest::sha256_bytes(bytes).to_string());
    let task_report_markdown_digest = expected_artifacts
        .iter()
        .find(|(suffix, _)| *suffix == "task-report.md")
        .map(|(_, bytes)| Digest::sha256_bytes(bytes).to_string());
    let mut outcome_value: serde_json::Value =
        serde_json::from_slice(&outcome).map_err(|error| {
            post_merge_sync_error(
                root,
                format!("normalized archive Outcome is invalid: {error}"),
            )
        })?;
    if policy_bound_projection {
        let finish_outcome_value: serde_json::Value = serde_json::from_slice(&finish_outcome)
            .map_err(|error| {
                post_merge_sync_error(root, format!("finish-stage Outcome is invalid: {error}"))
            })?;
        if let Some(report) = finish_outcome_value.get("taskOutcomeReport") {
            outcome_value["taskOutcomeReport"] = report.clone();
        }
    }
    if let Some(digest) = task_report_digest {
        outcome_value["taskReportDigest"] = serde_json::json!(digest);
    }
    if let Some(digest) = task_report_markdown_digest {
        outcome_value["taskReportMarkdownDigest"] = serde_json::json!(digest);
    }
    outcome = serde_json::to_vec_pretty(&outcome_value).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("normalized archive Outcome cannot be encoded: {error}"),
        )
    })?;
    expected_artifacts.push(("outcome.json", outcome));
    for (suffix, expected) in expected_artifacts {
        let actual = git_blob_bytes(root, archive_revision, &format!("{archive}.{suffix}"))?;
        if actual != expected {
            return Err(post_merge_sync_error(
                root,
                format!(
                    "archive-stage {suffix} bytes are not the exact normalized finish-stage artifact"
                ),
            ));
        }
    }
    Ok(())
}

fn validate_current_archive_matches_revision(
    root: &Path,
    work_item_id: &str,
    archive_revision: &str,
) -> Result<(), ObserverError> {
    let prefix = format!(".ai/work-items/archive/{work_item_id}");
    for suffix in [
        "contract.json",
        "summary.json",
        "outcome.json",
        "task-report.json",
        "task-report.md",
        "events.jsonl",
        "archive.json",
    ] {
        let relative = format!("{prefix}.{suffix}");
        let path = root.join(&relative);
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(post_merge_sync_error(
                root,
                format!("current archive artifact is not a regular file: {relative}"),
            ));
        }
        let current =
            super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
        let committed = git_blob_bytes(root, archive_revision, &relative)?;
        if current != committed {
            return Err(post_merge_sync_error(
                root,
                format!(
                    "current archive artifact differs from the selected immutable archive commit: {relative}"
                ),
            ));
        }
    }
    Ok(())
}

fn archived_contract_digest_at_revision(
    root: &Path,
    work_item_id: &str,
    archive_revision: &str,
) -> Result<Digest, ObserverError> {
    let path = format!(".ai/work-items/archive/{work_item_id}.contract.json");
    let contract = git_json(root, archive_revision, &path)?;
    if contract["workItemId"] != serde_json::json!(work_item_id) {
        return Err(post_merge_sync_error(
            root,
            "selected archive Contract identifies a different Work Item",
        ));
    }
    super::canonical_contract_digest(&contract).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("selected archive Contract is invalid: {error}"),
        )
    })
}

fn validate_documentation_projection(
    root: &Path,
    work_item_id: &str,
    archive_revision: &str,
    docs_revision: &str,
) -> Result<(), ObserverError> {
    let archive_digest =
        archived_contract_digest_at_revision(root, work_item_id, archive_revision)?;
    let short_id = work_item_id
        .split('-')
        .take(2)
        .collect::<Vec<_>>()
        .join("-");
    for suffix in ["", ".zh-CN", ".ja"] {
        let parity_path = format!("docs/reference/reference-parity{suffix}.md");
        let before = String::from_utf8(git_blob_bytes(root, archive_revision, &parity_path)?)
            .map_err(|error| {
                post_merge_sync_error(root, format!("parity source is not UTF-8: {error}"))
            })?;
        let after = String::from_utf8(git_blob_bytes(root, docs_revision, &parity_path)?).map_err(
            |error| post_merge_sync_error(root, format!("parity projection is not UTF-8: {error}")),
        )?;
        let (before_lines, before_row) = parity_row(root, work_item_id, &short_id, &before)?;
        let (after_lines, after_row) = parity_row(root, work_item_id, &short_id, &after)?;
        if before_lines != after_lines {
            return Err(post_merge_sync_error(
                root,
                "parity projection changed rows outside the target Work Item",
            ));
        }
        let old_cells = parity_cells(before_row);
        let new_cells = parity_cells(after_row);
        if old_cells.len() != 3
            || new_cells.len() != 3
            || old_cells[0] != new_cells[0]
            || old_cells[1] != new_cells[1]
            || !pending_status_projection(new_cells[1])
        {
            return Err(post_merge_sync_error(
                root,
                "parity projection must preserve the target Work Item's pending status",
            ));
        }
        let page_suffix = if suffix.is_empty() { "" } else { suffix };
        let source_evidence = old_cells[2];
        let evidence = new_cells[2];
        for required in [
            format!("[Work Item](../work-items/{work_item_id}{page_suffix}.md)"),
            format!(".ai/work-items/archive/{work_item_id}.contract.json"),
            format!(".ai/evidence/{work_item_id}.verification.json"),
            format!(".ai/work-items/archive/{work_item_id}.archive.json"),
            format!(".ai/decisions/{work_item_id}.close.json"),
            archive_digest.to_string(),
        ] {
            if !evidence.contains(&required) {
                return Err(post_merge_sync_error(
                    root,
                    format!("parity evidence cell is missing {required}"),
                ));
            }
        }
        if !evidence.contains(&format!(".ai/decisions/{work_item_id}.finalize")) {
            return Err(post_merge_sync_error(
                root,
                "parity evidence cell is missing the finalization receipt reference",
            ));
        }
        if !source_evidence.contains(&format!(
            ".ai/work-items/active/{work_item_id}.contract.json"
        )) || !source_evidence.contains(&format!(".ai/decisions/{work_item_id}.finalize"))
            || !source_evidence.contains(&format!(".ai/decisions/{work_item_id}.close.json"))
        {
            return Err(post_merge_sync_error(
                root,
                "parity source row does not describe the active-to-archive pending lifecycle",
            ));
        }
        if !pending_archive_evidence(evidence, work_item_id, suffix)
            || evidence.to_ascii_lowercase().contains("terminal")
            || evidence.to_ascii_lowercase().contains("implemented")
        {
            return Err(post_merge_sync_error(
                root,
                "parity evidence must record verification/archive and leave finalization/close pending",
            ));
        }

        let document_path = format!("docs/work-items/{work_item_id}{suffix}.md");
        let before = String::from_utf8(git_blob_bytes(root, archive_revision, &document_path)?)
            .map_err(|error| {
                post_merge_sync_error(root, format!("Work Item document is not UTF-8: {error}"))
            })?;
        let after = String::from_utf8(git_blob_bytes(root, docs_revision, &document_path)?)
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("projected Work Item document is not UTF-8: {error}"),
                )
            })?;
        validate_work_item_document_projection(
            root,
            work_item_id,
            suffix,
            &archive_digest,
            &before,
            &after,
        )?;
    }
    Ok(())
}

fn pending_status_projection(status: &str) -> bool {
    let status = status.to_lowercase();
    status.contains("in progress") || status.contains("进行中") || status.contains("進行中")
}

fn pending_archive_evidence(evidence: &str, work_item_id: &str, suffix: &str) -> bool {
    let finalization = format!(".ai/decisions/{work_item_id}.finalize");
    let close = format!(".ai/decisions/{work_item_id}.close.json");
    let Some(finalization_at) = evidence.find(&finalization) else {
        return false;
    };
    let Some(close_at) = evidence.find(&close) else {
        return false;
    };
    if finalization_at >= close_at {
        return false;
    }
    let after_close = &evidence[close_at + close.len()..];
    if suffix == ".zh-CN" {
        evidence.contains("已通过")
            && evidence.contains("已记录")
            && after_close.contains("仍待完成")
    } else if suffix == ".ja" {
        evidence.contains("検証済み")
            && evidence.contains("記録済み")
            && after_close.contains("未完了")
    } else {
        let lower = evidence.to_ascii_lowercase();
        (lower.contains("is verified") || lower.contains("is passed"))
            && lower.contains("is recorded")
            && after_close.to_ascii_lowercase().contains("remain pending")
    }
}

fn parity_row<'a>(
    root: &Path,
    work_item_id: &str,
    short_id: &str,
    text: &'a str,
) -> Result<(Vec<&'a str>, &'a str), ObserverError> {
    let lines = text.split_inclusive('\n').collect::<Vec<_>>();
    let matches = |candidate: &str| {
        let cells = candidate
            .trim_end_matches('\n')
            .split('|')
            .collect::<Vec<_>>();
        let first = cells.get(1).map(|value| value.trim()).unwrap_or_default();
        first == work_item_id
            || first.starts_with(&format!("{work_item_id} "))
            || first.starts_with(&format!("{work_item_id}—"))
    };
    let mut target = lines
        .iter()
        .copied()
        .filter(|line| matches(line))
        .collect::<Vec<_>>();
    if target.is_empty() {
        target = lines
            .iter()
            .copied()
            .filter(|line| {
                let first = line
                    .trim_end_matches('\n')
                    .split('|')
                    .nth(1)
                    .unwrap_or_default()
                    .trim();
                first == short_id
                    || first.starts_with(&format!("{short_id} "))
                    || first.starts_with(&format!("{short_id}—"))
            })
            .collect();
    }
    if target.len() != 1 {
        return Err(post_merge_sync_error(
            root,
            "parity projection requires exactly one target row",
        ));
    }
    let row = target[0];
    Ok((lines.into_iter().filter(|line| *line != row).collect(), row))
}

fn parity_cells(row: &str) -> Vec<&str> {
    let raw = row.trim_end_matches('\n').split('|').collect::<Vec<_>>();
    raw.iter()
        .skip(1)
        .take(raw.len().saturating_sub(2))
        .map(|cell| cell.trim())
        .collect()
}

fn validate_work_item_document_projection(
    root: &Path,
    work_item_id: &str,
    suffix: &str,
    archive_digest: &Digest,
    before: &str,
    after: &str,
) -> Result<(), ObserverError> {
    let (before_header, before_body) = markdown_frontmatter(before).ok_or_else(|| {
        post_merge_sync_error(root, "archived Work Item page has invalid frontmatter")
    })?;
    let (after_header, after_body) = markdown_frontmatter(after).ok_or_else(|| {
        post_merge_sync_error(root, "promoted Work Item page has invalid frontmatter")
    })?;
    if unprojected_frontmatter_lines(before_header) != unprojected_frontmatter_lines(after_header) {
        return Err(post_merge_sync_error(
            root,
            "Work Item promotion changed unrelated frontmatter",
        ));
    }
    let has_terminal_field = |header: &str| {
        header.lines().any(|line| {
            line.split_once(": ")
                .is_some_and(|(key, _)| key.starts_with("terminal"))
        })
    };
    let old_digest = unique_frontmatter_field(before_header, "contractDigest");
    let new_digest = unique_frontmatter_field(after_header, "contractDigest");
    if unique_frontmatter_field(before_header, "status") != Some("in_progress")
        || unique_frontmatter_field(after_header, "status") != Some("in_progress")
        || unique_frontmatter_field(before_header, "workItemId") != Some(work_item_id)
        || unique_frontmatter_field(after_header, "workItemId") != Some(work_item_id)
        || old_digest
            .and_then(|value| value.parse::<Digest>().ok())
            .is_none()
        || new_digest != Some(archive_digest.to_string().as_str())
        || has_terminal_field(before_header)
        || has_terminal_field(after_header)
    {
        return Err(post_merge_sync_error(
            root,
            "Work Item document must remain pending and bind the archived Contract digest without terminal fields",
        ));
    }
    let old_digest = old_digest.expect("the Contract digest was validated above");
    let old_target = format!("../../.ai/work-items/active/{work_item_id}.contract.json");
    let new_target = format!("../../.ai/work-items/archive/{work_item_id}.contract.json");
    if before_body.matches(&old_target).count() != 1 {
        return Err(post_merge_sync_error(
            root,
            "archived Work Item page must contain exactly one active Contract link before projection",
        ));
    }
    let mut expected_body = before_body.replace(&old_target, &new_target);
    let (old_label, new_label) = match suffix {
        ".zh-CN" => ("当前 [", "已归档的 ["),
        ".ja" => (" active な [", "アーカイブ済みの ["),
        _ => ("active [", "archived ["),
    };
    if expected_body.matches(old_label).count() != 1 {
        return Err(post_merge_sync_error(
            root,
            "Work Item page Contract link label is not the expected active projection",
        ));
    }
    expected_body = expected_body.replacen(old_label, new_label, 1);
    expected_body = expected_body.replace(old_digest, &archive_digest.to_string());
    if expected_body != after_body {
        return Err(post_merge_sync_error(
            root,
            "Work Item page body changed beyond the Contract path and digest projection",
        ));
    }
    Ok(())
}

fn unique_frontmatter_field<'a>(header: &'a str, key: &str) -> Option<&'a str> {
    let mut matches = header
        .lines()
        .filter_map(|line| line.split_once(": "))
        .filter(|(candidate, _)| *candidate == key)
        .map(|(_, value)| value);
    let value = matches.next()?;
    matches.next().is_none().then_some(value)
}

fn markdown_frontmatter(text: &str) -> Option<(&str, &str)> {
    if !text.starts_with("---\n") {
        return None;
    }
    let end = text[4..].find("\n---\n")? + 4;
    Some((&text[4..end], &text[end..]))
}

fn unprojected_frontmatter_lines(header: &str) -> Vec<String> {
    let projected = ["contractDigest"];
    header
        .lines()
        .filter(|line| {
            !projected.iter().any(|key| {
                line.strip_prefix(key)
                    .is_some_and(|tail| tail.starts_with(':'))
            })
        })
        .map(str::to_owned)
        .collect()
}

fn validate_post_merge_sync_commit_stages(
    root: &Path,
    work_item_id: &str,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    let source = &sync.source_pull_request;
    let followup = &sync.sync_pull_request;
    let source_merge = source
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "source PR merge commit is missing"))?;
    let sync_merge = followup
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "sync PR merge commit is missing"))?;
    require_exact_parent_chain(
        root,
        source_merge,
        &[&source.base_revision, &source.head_revision],
    )?;
    require_exact_parent_chain(root, sync_merge, &[source_merge, &followup.head_revision])?;
    let (source_merge_tree, _) = commit_tree_and_parents(root, source_merge)?;
    let (source_head_tree, _) = commit_tree_and_parents(root, &source.head_revision)?;
    let (sync_merge_tree, _) = commit_tree_and_parents(root, sync_merge)?;
    let (sync_head_tree, _) = commit_tree_and_parents(root, &followup.head_revision)?;
    if source_merge_tree != source_head_tree || sync_merge_tree != sync_head_tree {
        return Err(post_merge_sync_error(
            root,
            "the reviewed merge trees differ from their exact PR head trees",
        ));
    }
    let common = git_text(root, &["merge-base", source_merge, &followup.head_revision])
        .ok_or_else(|| post_merge_sync_error(root, "cannot determine source/sync merge base"))?;
    if common != source.head_revision || is_ancestor(root, source_merge, &followup.head_revision)? {
        return Err(post_merge_sync_error(
            root,
            "source merge must remain separate from the sync PR head, with the source PR head as their merge base",
        ));
    }
    if !is_ancestor(root, &source.head_revision, &sync.finish_revision)?
        || !is_ancestor(root, &sync.finish_revision, &sync.archive_revision)?
        || !is_ancestor(root, &sync.archive_revision, &sync.docs_revision)?
        || !is_ancestor(root, &sync.docs_revision, sync_merge)?
    {
        return Err(post_merge_sync_error(
            root,
            "finish, archive, docs, and sync merge do not form the required ancestry",
        ));
    }
    require_exact_parent_chain(root, &sync.archive_revision, &[&sync.finish_revision])?;
    require_exact_parent_chain(root, &sync.docs_revision, &[&sync.archive_revision])?;
    validate_finish_attempt_history(
        root,
        work_item_id,
        &source.head_revision,
        &sync.finish_revision,
        sync_merge,
    )?;

    let active_prefix = format!(".ai/work-items/active/{work_item_id}");
    let archive_prefix = format!(".ai/work-items/archive/{work_item_id}");
    let (_, finish_parents) = commit_tree_and_parents(root, &sync.finish_revision)?;
    let finish_parent = finish_parents
        .first()
        .ok_or_else(|| post_merge_sync_error(root, "finish stage has no first-parent revision"))?;
    let finish_operation = |path: &str| {
        let spec = format!("{finish_parent}:{path}");
        let operation = if git_text(root, &["rev-parse", "--verify", &spec]).is_some() {
            "M"
        } else {
            "A"
        };
        format!("{operation}:{path}")
    };
    let expected_finish = [
        finish_operation(&format!(".ai/evidence/{work_item_id}.verification.json")),
        finish_operation(&format!("{active_prefix}.events.jsonl")),
        finish_operation(&format!("{active_prefix}.outcome.json")),
        format!("M:{active_prefix}.summary.json"),
        finish_operation(&format!("{active_prefix}.task-report.json")),
        finish_operation(&format!("{active_prefix}.task-report.md")),
    ];
    let expected_archive = archive_stage_path_changes(&active_prefix, &archive_prefix);
    let expected_docs = [
        "M:docs/reference/reference-parity.ja.md".to_owned(),
        "M:docs/reference/reference-parity.md".to_owned(),
        "M:docs/reference/reference-parity.zh-CN.md".to_owned(),
        format!("M:docs/work-items/{work_item_id}.ja.md"),
        format!("M:docs/work-items/{work_item_id}.md"),
        format!("M:docs/work-items/{work_item_id}.zh-CN.md"),
    ];
    validate_stage_changes(root, &sync.finish_revision, &expected_finish)?;
    validate_stage_changes(root, &sync.archive_revision, &expected_archive)?;
    validate_stage_changes(root, &sync.docs_revision, &expected_docs)?;
    validate_archive_stage_bytes(
        root,
        work_item_id,
        &sync.finish_revision,
        &sync.archive_revision,
    )?;
    validate_current_archive_matches_revision(root, work_item_id, &sync.archive_revision)?;
    validate_documentation_projection(
        root,
        work_item_id,
        &sync.archive_revision,
        &sync.docs_revision,
    )?;

    let verification_path = format!(".ai/evidence/{work_item_id}.verification.json");
    require_same_git_blob(root, &sync.finish_revision, sync_merge, &verification_path)?;
    let verification = git_json(root, &sync.finish_revision, &verification_path)?;
    if verification["passed"] != serde_json::json!(true) {
        return Err(post_merge_sync_error(
            root,
            "the immutable finish-stage verification evidence is not passed",
        ));
    }
    let archived_runtime_digest: Digest = serde_json::from_value(
        verification["receipt"]["runtimeDigest"].clone(),
    )
    .map_err(|error| {
        post_merge_sync_error(
            root,
            format!("finish-stage verification Runtime digest is invalid: {error}"),
        )
    })?;
    let archived_runtime_version = verification["receipt"]["runtimeVersion"]
        .as_str()
        .ok_or_else(|| post_merge_sync_error(root, "finish-stage Runtime version is missing"))?;
    let archive_manifest_path = format!("{archive_prefix}.archive.json");
    require_same_git_blob(
        root,
        &sync.archive_revision,
        sync_merge,
        &archive_manifest_path,
    )?;
    let archive_manifest = git_json(root, &sync.archive_revision, &archive_manifest_path)?;
    let manifest_runtime_digest: Digest =
        serde_json::from_value(archive_manifest["runtimeDigest"].clone()).map_err(|error| {
            post_merge_sync_error(
                root,
                format!("archive manifest Runtime digest is invalid: {error}"),
            )
        })?;
    if manifest_runtime_digest != archived_runtime_digest
        || archive_manifest["runtimeVersion"].as_str() != Some(archived_runtime_version)
    {
        return Err(post_merge_sync_error(
            root,
            "archive manifest does not preserve the finish-stage Runtime identity",
        ));
    }
    let historical_checkout = materialize_git_revision(root, &sync.archive_revision)?;
    super::verify_archive_manifest(
        &historical_checkout.repository,
        work_item_id,
        &archive_manifest,
    )?;
    for name in [
        "contract.json",
        "events.jsonl",
        "outcome.json",
        "summary.json",
        "task-report.json",
        "task-report.md",
    ] {
        let path = format!("{archive_prefix}.{name}");
        require_same_git_blob(root, &sync.archive_revision, sync_merge, &path)?;
    }
    let main_ref = format!(
        "refs/remotes/{}/{}",
        followup.base_remote, followup.base_branch
    );
    let remote_main = git_text(root, &["rev-parse", "--verify", &main_ref]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("cannot resolve synced default branch {main_ref}"),
        )
    })?;
    if !is_ancestor(root, &sync.current_main_revision, &remote_main)? {
        return Err(post_merge_sync_error(
            root,
            "the remote-tracking default branch no longer contains the reviewed sync merge",
        ));
    }
    let common_dir = git_common_dir(root)?;
    if common_dir != canonical_expected_path(&sync.git_common_dir)? {
        return Err(post_merge_sync_error(
            root,
            "post-merge sync evidence is bound to a different Git common directory",
        ));
    }
    Ok(())
}

fn archive_stage_path_changes(active: &str, archive: &str) -> Vec<String> {
    let mut changes = vec![format!("A:{archive}.archive.json")];
    for suffix in [
        "contract.json",
        "summary.json",
        "events.jsonl",
        "outcome.json",
        "task-report.json",
        "task-report.md",
    ] {
        changes.push(format!("D:{active}.{suffix}"));
        changes.push(format!("A:{archive}.{suffix}"));
    }
    changes
}

pub fn validate_release_archive_git_binding(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive: &str,
    finish_parent: &str,
) -> Result<(), ObserverError> {
    if !work_item_id.strip_prefix("WI-").is_some_and(|suffix| {
        suffix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    }) {
        return Err(post_merge_sync_error(
            root,
            "invalid archive Work Item identity",
        ));
    }
    if !root.is_absolute()
        || ![finish, archive, finish_parent]
            .into_iter()
            .all(valid_git_object_id)
    {
        return Err(post_merge_sync_error(
            root,
            "archive Git binding requires an absolute repository path and full commit IDs",
        ));
    }
    if git_text(root, &["rev-parse", "HEAD"]).as_deref() != Some(archive) {
        return Err(post_merge_sync_error(
            root,
            "checkout does not match the archive commit",
        ));
    }
    if git_text(
        root,
        &["rev-parse", "--verify", &format!("{finish}^{{commit}}")],
    )
    .as_deref()
        != Some(finish)
    {
        return Err(post_merge_sync_error(
            root,
            "finish revision is not a local commit",
        ));
    }
    require_exact_parent_chain(root, finish, &[finish_parent])?;
    if !is_ancestor(root, finish, archive)? {
        return Err(post_merge_sync_error(
            root,
            "archive does not descend from the finish commit",
        ));
    }
    let expected = archive_stage_path_changes(
        &format!(".ai/work-items/active/{work_item_id}"),
        &format!(".ai/work-items/archive/{work_item_id}"),
    );
    validate_commit_path_changes(root, finish, archive, &expected)
}

pub fn validate_local_archive_transition(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive_revision: &str,
) -> Result<(), ObserverError> {
    super::validate_work_item_id(work_item_id)?;
    validate_archive_transition(root, work_item_id, finish, archive_revision, None)
}

pub struct ReleaseArchiveProviderEvidence<'a> {
    pub repository: &'a str,
    pub pull_request_json: &'a [u8],
    pub default_head: &'a str,
}

pub fn validate_release_archive_transition(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive_revision: &str,
    provider: Option<ReleaseArchiveProviderEvidence<'_>>,
) -> Result<(), ObserverError> {
    let valid_id = work_item_id.strip_prefix("WI-").is_some_and(|suffix| {
        suffix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    });
    if !valid_id {
        return Err(post_merge_sync_error(root, "invalid work item identity"));
    }
    if [finish, archive_revision]
        .into_iter()
        .any(|revision| revision.len() != 40 || !valid_git_object_id(revision))
    {
        return Err(post_merge_sync_error(
            root,
            "revisions must be full commit identities",
        ));
    }
    validate_archive_transition(root, work_item_id, finish, archive_revision, provider)
}

fn validate_archive_provider_evidence(
    root: &Path,
    finish: &str,
    archive_revision: &str,
    contract: &serde_json::Value,
    provider: ReleaseArchiveProviderEvidence<'_>,
) -> Result<(), ObserverError> {
    let valid_component = |value: &str| {
        !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    };
    if !provider
        .repository
        .split_once('/')
        .is_some_and(|(owner, repository)| valid_component(owner) && valid_component(repository))
    {
        return Err(post_merge_sync_error(root, "invalid provider repository"));
    }
    if provider.default_head.len() != 40 || !valid_git_object_id(provider.default_head) {
        return Err(post_merge_sync_error(
            root,
            "invalid provider default branch head",
        ));
    }
    super::reject_duplicate_json_keys(provider.pull_request_json).map_err(|error| {
        post_merge_sync_error(root, format!("invalid provider PR response: {error}"))
    })?;
    let pr: serde_json::Value =
        serde_json::from_slice(provider.pull_request_json).map_err(|error| {
            post_merge_sync_error(root, format!("invalid provider PR response: {error}"))
        })?;
    let identity_error = || post_merge_sync_error(root, "provider identity mismatch");
    let number = pr["number"]
        .as_u64()
        .filter(|number| *number > 0)
        .ok_or_else(identity_error)?;
    let expected_url = format!("https://github.com/{}/pull/{number}", provider.repository);
    let context = &contract["resourceContext"];
    let head = &pr["head"];
    let base = &pr["base"];
    let pr_head = head["sha"]
        .as_str()
        .filter(|revision| revision.len() == 40 && valid_git_object_id(revision))
        .ok_or_else(identity_error)?;
    if pr["html_url"] != expected_url
        || context["pullRequest"] != expected_url
        || context["provider"] != "github"
        || context["baseBranch"] != "main"
        || context["branch"] != head["ref"]
        || pr["state"] != "closed"
        || pr["merged"] != true
        || pr["merge_commit_sha"] != archive_revision
        || base["ref"] != "main"
        || base["repo"]["full_name"] != provider.repository
        || head["repo"]["full_name"] != provider.repository
    {
        return Err(identity_error());
    }
    if !is_ancestor(root, finish, pr_head)?
        || !is_ancestor(root, pr_head, archive_revision)?
        || commit_tree_and_parents(root, pr_head)?.0
            != commit_tree_and_parents(root, archive_revision)?.0
        || !is_ancestor(root, archive_revision, provider.default_head)?
    {
        return Err(post_merge_sync_error(
            root,
            "provider PR and default branch do not bind the source and archived merge tree",
        ));
    }
    Ok(())
}

fn validate_archive_transition(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive_revision: &str,
    provider: Option<ReleaseArchiveProviderEvidence<'_>>,
) -> Result<(), ObserverError> {
    for revision in [finish, archive_revision] {
        if !valid_git_object_id(revision)
            || git_text(
                root,
                &["rev-parse", "--verify", &format!("{revision}^{{commit}}")],
            )
            .as_deref()
                != Some(revision)
        {
            return Err(post_merge_sync_error(
                root,
                "archive transition requires full local commit IDs",
            ));
        }
    }
    single_parent(root, finish)?;
    if !is_ancestor(root, finish, archive_revision)? {
        return Err(post_merge_sync_error(
            root,
            "archive does not descend from the finish commit",
        ));
    }

    let active = format!(".ai/work-items/active/{work_item_id}");
    let archive = format!(".ai/work-items/archive/{work_item_id}");
    validate_commit_path_changes(
        root,
        finish,
        archive_revision,
        &archive_stage_path_changes(&active, &archive),
    )?;
    let contract = git_json(root, finish, &format!("{active}.contract.json"))?;
    let repository = local_archive_regular_json(root, finish, ".ai/agent-interface.json")?;
    let repository_id = repository["repositoryId"]
        .as_str()
        .filter(|id| !id.is_empty());
    if repository_id.is_none()
        || contract["repositoryId"].as_str() != repository_id
        || contract["workItemId"] != work_item_id
        || contract["state"] != "implementation_active"
    {
        return Err(post_merge_sync_error(
            root,
            "source Contract identity or state mismatch",
        ));
    }
    if let Some(provider) = provider {
        validate_archive_provider_evidence(root, finish, archive_revision, &contract, provider)?;
    }
    let manifest = git_json(root, archive_revision, &format!("{archive}.archive.json"))?;
    if manifest["state"] != "archived" || manifest["workItemId"] != work_item_id {
        return Err(post_merge_sync_error(root, "archive identity mismatch"));
    }
    for (field, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("events", "events.jsonl"),
        ("outcome", "outcome.json"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        let path = format!("{archive}.{suffix}");
        let bytes = git_blob_bytes(root, archive_revision, &path)?;
        if manifest["files"][format!("{field}Path")] != path
            || manifest["files"][format!("{field}Digest")]
                != Digest::sha256_bytes(&bytes).to_string()
        {
            return Err(post_merge_sync_error(
                root,
                format!("archive artifact binding mismatch: {path}"),
            ));
        }
    }
    let summary = git_json(root, finish, &format!("{active}.summary.json"))?;
    let outcome = git_json(root, finish, &format!("{active}.outcome.json"))?;
    if summary["taskOutcomeProjectionPolicy"].is_object()
        || summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_object()
        || outcome.get("taskOutcomeReport").is_some()
    {
        let report = git_json(root, finish, &format!("{active}.task-report.json"))?;
        if outcome["taskOutcomeReport"] != report
            || summary["taskOutcomeProjectionPolicy"]["repositoryId"].as_str() != repository_id
        {
            return Err(post_merge_sync_error(
                root,
                "source Outcome projection policy is not bound",
            ));
        }
    }
    validate_archive_stage_bytes_with_retry(root, work_item_id, finish, archive_revision, true)
}

fn validate_stage_changes(
    root: &Path,
    revision: &str,
    expected: &[String],
) -> Result<(), ObserverError> {
    let (_, parents) = commit_tree_and_parents(root, revision)?;
    if parents.len() != 1 {
        return Err(post_merge_sync_error(
            root,
            format!("stage commit must have exactly one parent: {revision}"),
        ));
    }
    validate_commit_path_changes(root, &parents[0], revision, expected)
}

fn validate_commit_path_changes(
    root: &Path,
    base_revision: &str,
    revision: &str,
    expected: &[String],
) -> Result<(), ObserverError> {
    let changes = git_text(
        root,
        &[
            "diff-tree",
            "--raw",
            "--no-commit-id",
            "-r",
            "--no-renames",
            base_revision,
            revision,
        ],
    )
    .ok_or_else(|| {
        post_merge_sync_error(root, format!("cannot inspect stage commit {revision}"))
    })?;
    let mut actual = Vec::new();
    for line in changes.lines() {
        let (metadata, paths) = line.split_once('\t').ok_or_else(|| {
            post_merge_sync_error(root, format!("malformed Git diff record for {revision}"))
        })?;
        let fields = metadata.split_whitespace().collect::<Vec<_>>();
        if fields.len() != 5 || !fields[0].starts_with(':') {
            return Err(post_merge_sync_error(
                root,
                format!("malformed Git diff metadata for {revision}"),
            ));
        }
        let old_mode = fields[0].trim_start_matches(':');
        let new_mode = fields[1];
        let status = fields[4];
        if !matches!(old_mode, "000000" | "100644") || !matches!(new_mode, "000000" | "100644") {
            return Err(post_merge_sync_error(
                root,
                format!("stage commit changes an unexpected file mode: {revision}"),
            ));
        }
        let operation = match status.as_bytes().first().copied() {
            Some(b'M') if old_mode == "100644" && new_mode == "100644" => {
                format!("M:{paths}")
            }
            Some(b'A') if old_mode == "000000" && new_mode == "100644" => {
                format!("A:{paths}")
            }
            Some(b'D') if old_mode == "100644" && new_mode == "000000" => {
                format!("D:{paths}")
            }
            _ => {
                return Err(post_merge_sync_error(
                    root,
                    format!("stage commit contains an unapproved path operation: {revision}"),
                ));
            }
        };
        actual.push(operation);
    }
    actual.sort();
    let mut expected = expected.to_vec();
    expected.sort();
    if actual != expected {
        return Err(post_merge_sync_error(
            root,
            format!("stage commit changed paths outside its exact approved set: {revision}"),
        ));
    }
    Ok(())
}

fn require_same_git_blob(
    root: &Path,
    left_revision: &str,
    right_revision: &str,
    path: &str,
) -> Result<(), ObserverError> {
    let left_spec = format!("{left_revision}:{path}");
    let right_spec = format!("{right_revision}:{path}");
    let left = git_text(root, &["rev-parse", "--verify", &left_spec]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("required historical blob is missing: {left_spec}"),
        )
    })?;
    let right = git_text(root, &["rev-parse", "--verify", &right_spec]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("required final blob is missing: {right_spec}"),
        )
    })?;
    if left != right {
        return Err(post_merge_sync_error(
            root,
            format!("immutable historical blob changed after its stage: {path}"),
        ));
    }
    Ok(())
}

fn github_repository_from_pull_request_url(url: &str) -> Option<(String, u64)> {
    let path = url.strip_prefix("https://github.com/")?;
    let parts = path.split('/').collect::<Vec<_>>();
    if parts.len() != 4 || parts[2] != "pull" || parts[0].is_empty() || parts[1].is_empty() {
        return None;
    }
    let number = parts[3].parse::<u64>().ok()?;
    (number > 0).then(|| (format!("{}/{}", parts[0], parts[1]), number))
}

fn delegated_raw_json(
    root: &Path,
    evidence: &cockpit_protocol::DelegatedEvidence,
) -> Result<serde_json::Value, ObserverError> {
    let path = super::external_evidence_file(root, &evidence.raw_evidence_ref)?;
    let bytes = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    if Digest::sha256_bytes(&bytes) != evidence.digest {
        return Err(post_merge_sync_error(
            root,
            "delegated raw provider response digest differs from its imported evidence receipt",
        ));
    }
    super::reject_duplicate_json_keys(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("delegated provider response is ambiguous JSON: {error}"),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("delegated provider response is not JSON: {error}"),
        )
    })
}

fn validate_github_pull_request_observation(
    root: &Path,
    evidence: &cockpit_protocol::DelegatedEvidence,
    identity: &cockpit_protocol::ResourceFinalizationPullRequestIdentity,
    repository: &str,
    expected_head_ref: Option<&str>,
) -> Result<(), ObserverError> {
    let (observed_repository, observed_number) =
        github_repository_from_pull_request_url(&identity.url).ok_or_else(|| {
            post_merge_sync_error(root, "bound pull request URL is not an exact GitHub PR URL")
        })?;
    let expected_origin =
        format!("https://api.github.com/repos/{observed_repository}/pulls/{observed_number}");
    if observed_repository != repository
        || observed_number != identity.number
        || evidence.provider != "github"
        || evidence.subject != identity.url
        || evidence.origin != expected_origin
    {
        return Err(post_merge_sync_error(
            root,
            "delegated pull request evidence origin or identity does not match the bound GitHub PR",
        ));
    }
    let value = delegated_raw_json(root, evidence)?;
    let head_ref = value["head"]["ref"].as_str().unwrap_or_default();
    let merged = value["merged"].as_bool() == Some(true);
    if value["number"].as_u64() != Some(identity.number)
        || value["html_url"].as_str() != Some(identity.url.as_str())
        || value["state"].as_str() != Some("closed")
        || !merged
        || value["merge_commit_sha"].as_str() != identity.merge_commit.as_deref()
        || value["head"]["sha"].as_str() != Some(identity.head_revision.as_str())
        || head_ref.is_empty()
        || expected_head_ref.is_some_and(|expected| expected != head_ref)
        || value["head"]["repo"]["full_name"].as_str() != Some(repository)
        || value["base"]["ref"].as_str() != Some(identity.base_branch.as_str())
        || value["base"]["sha"].as_str() != Some(identity.base_revision.as_str())
        || value["base"]["repo"]["full_name"].as_str() != Some(repository)
    {
        return Err(post_merge_sync_error(
            root,
            "delegated GitHub PR response does not prove the exact merged PR, head, base, and merge commit",
        ));
    }
    Ok(())
}

fn validate_github_remote_ref_observation(
    root: &Path,
    evidence: &cockpit_protocol::DelegatedEvidence,
    sync: &PostMergeSyncEvidence,
    repository: &str,
    retained_root_timestamp: Option<&str>,
    evidence_bound_at: &str,
    finalization_timestamp: &str,
) -> Result<(), ObserverError> {
    let branch = sync
        .remote_branch_ref
        .strip_prefix("refs/heads/")
        .filter(|branch| !branch.is_empty())
        .ok_or_else(|| post_merge_sync_error(root, "remote branch ref is not a branch ref"))?;
    let expected_origin =
        format!("https://api.github.com/repos/{repository}/git/ref/heads/{branch}");
    if evidence.provider != "github"
        || evidence.subject != sync.remote_branch_ref
        || evidence.origin != expected_origin
    {
        return Err(post_merge_sync_error(
            root,
            "delegated remote ref origin or subject does not match the bound GitHub branch",
        ));
    }
    let value = delegated_raw_json(root, evidence)?;
    match sync.remote_branch_state {
        PostMergeSyncRemoteBranchState::Present => {
            if value["ref"].as_str() != Some(sync.remote_branch_ref.as_str())
                || value["object"]["type"].as_str() != Some("commit")
                || value["object"]["sha"].as_str()
                    != Some(sync.sync_pull_request.head_revision.as_str())
            {
                return Err(post_merge_sync_error(
                    root,
                    "delegated GitHub ref response does not prove the exact present branch commit",
                ));
            }
        }
        PostMergeSyncRemoteBranchState::Deleted => {
            let access_url = format!(
                "https://api.github.com/repos/{repository}/git/matching-refs/heads/{branch}"
            );
            let query_url =
                format!("https://api.github.com/repos/{repository}/git/ref/heads/{branch}");
            let Some(observation_id) = value["observationId"]
                .as_str()
                .filter(|value| !value.is_empty())
            else {
                return Err(post_merge_sync_error(
                    root,
                    "deleted ref observation has no stable observation id",
                ));
            };
            let Some(principal) = value["principal"]
                .as_str()
                .filter(|value| !value.is_empty())
            else {
                return Err(post_merge_sync_error(
                    root,
                    "deleted ref observation has no provider principal",
                ));
            };
            let Some(observed_at) = value["observedAt"]
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
            else {
                return Err(post_merge_sync_error(
                    root,
                    "deleted ref observation time is invalid",
                ));
            };
            let refs = value["accessCheck"]["refs"].as_array();
            let access = &value["accessCheck"];
            let query = &value["refQuery"];
            let access_identity_matches = access["observationId"] == observation_id
                && access["principal"] == principal
                && access["repository"] == repository
                && access["ref"] == sync.remote_branch_ref
                && access["method"] == "GET"
                && access["url"] == access_url
                && access["httpStatus"] == 200
                && access["nextPageUrl"].is_null()
                && refs.is_some_and(|refs| {
                    refs.iter().all(|item| {
                        item["ref"].as_str().is_some_and(|name| {
                            name.starts_with(&sync.remote_branch_ref)
                                && name != sync.remote_branch_ref
                        })
                    })
                });
            let query_identity_matches = query["observationId"] == observation_id
                && query["principal"] == principal
                && query["repository"] == repository
                && query["ref"] == sync.remote_branch_ref
                && query["method"] == "GET"
                && query["url"] == query_url
                && query["httpStatus"] == 404
                && query["body"]["message"] == "Not Found"
                && query["body"]["status"] == "404"
                && query["body"].get("ref").is_none()
                && query["body"].get("object").is_none();
            let fresh_after_retained_root = retained_root_timestamp
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                .is_some_and(|retained_at| observed_at > retained_at);
            let collected_at = chrono::DateTime::parse_from_rfc3339(&evidence.collected_at).ok();
            let bound_at = chrono::DateTime::parse_from_rfc3339(evidence_bound_at).ok();
            let operation_at = chrono::DateTime::parse_from_rfc3339(finalization_timestamp).ok();
            let timely_for_operation = matches!(
                (collected_at, bound_at, operation_at),
                (Some(collected), Some(bound), Some(operation))
                    if collected == observed_at
                        && observed_at <= bound
                        && bound <= operation
                        && bound - observed_at <= chrono::Duration::minutes(5)
                        && observed_at <= operation
                        && operation - observed_at <= chrono::Duration::minutes(5)
            );
            if value["schemaVersion"] != 1
                || value["repository"] != repository
                || value["ref"] != sync.remote_branch_ref
                || !access_identity_matches
                || !query_identity_matches
                || !fresh_after_retained_root
                || !timely_for_operation
            {
                return Err(post_merge_sync_error(
                    root,
                    "deleted remote branch requires a fresh exact-ref 404 plus a successful accessible ref-list observation after the Retained root",
                ));
            }
        }
        PostMergeSyncRemoteBranchState::Unknown
        | PostMergeSyncRemoteBranchState::ObservedAbsent => {
            return Err(post_merge_sync_error(
                root,
                "unknown remote branch observation cannot finalize resources",
            ));
        }
    }
    Ok(())
}

enum SelectedDelegatedEvidence {
    Legacy(DelegatedEvidenceReceipt),
    Observation(cockpit_protocol::DelegatedEvidenceObservation),
}

impl SelectedDelegatedEvidence {
    fn evidence(&self) -> &cockpit_protocol::DelegatedEvidence {
        match self {
            Self::Legacy(receipt) => &receipt.evidence,
            Self::Observation(observation) => &observation.receipt.evidence,
        }
    }

    fn bound_at(&self) -> &str {
        match self {
            Self::Legacy(receipt) => &receipt.bound_at,
            Self::Observation(observation) => &observation.receipt.bound_at,
        }
    }
}

fn validate_post_merge_sync_delegated_evidence(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    let (source, synchronization, remote) = if receipt.schema_version
        == cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
    {
        let selectors = sync.observation_selectors.as_ref().ok_or_else(|| {
            post_merge_sync_error(
                root,
                "schema-v4 finalization is missing observation selectors",
            )
        })?;
        let observations =
            super::list_delegated_evidence_observations(root, &receipt.work_item_id)?;
        let select = |role: &str,
                      selector: &cockpit_protocol::DelegatedEvidenceObservationSelector|
         -> Result<SelectedDelegatedEvidence, ObserverError> {
            cockpit_protocol::validate_delegated_evidence_observation_selector(selector).map_err(
                |message| post_merge_sync_error(root, format!("{role} selector: {message}")),
            )?;
            let matches = observations
                .iter()
                .filter(|observation| observation.selector == *selector)
                .collect::<Vec<_>>();
            if matches.len() != 1 {
                return Err(post_merge_sync_error(
                    root,
                    format!("{role} observation selector must resolve exactly once"),
                ));
            }
            Ok(SelectedDelegatedEvidence::Observation(
                (*matches[0]).clone(),
            ))
        };
        (
            select("source", &selectors.source)?,
            select("sync", &selectors.sync)?,
            select("remote", &selectors.remote)?,
        )
    } else {
        let receipts = super::list_delegated_evidence(root, &receipt.work_item_id)?;
        let select = |digest: &Digest| -> Result<SelectedDelegatedEvidence, ObserverError> {
            let matches = receipts
                .iter()
                .filter(|candidate| &candidate.evidence.digest == digest)
                .collect::<Vec<_>>();
            if matches.len() != 1 {
                return Err(post_merge_sync_error(
                    root,
                    format!("delegated evidence digest must resolve exactly once: {digest}"),
                ));
            }
            Ok(SelectedDelegatedEvidence::Legacy((*matches[0]).clone()))
        };
        (
            select(&sync.source_evidence_digest)?,
            select(&sync.sync_evidence_digest)?,
            select(&sync.remote_evidence_digest)?,
        )
    };
    let timestamp = chrono::DateTime::parse_from_rfc3339(&receipt.timestamp).map_err(|error| {
        post_merge_sync_error(root, format!("finalization timestamp is invalid: {error}"))
    })?;
    let retained_root_timestamp =
        if receipt.result.disposition == ResourceFinalizationDisposition::Deleted {
            let root_receipt = super::read_resource_finalization_receipt(
                &super::resource_finalization_decision_path(root, &receipt.work_item_id),
            )?;
            if root_receipt.work_item_id != receipt.work_item_id
                || root_receipt.repository_id != receipt.repository_id
                || root_receipt.result.disposition != ResourceFinalizationDisposition::Retained
            {
                return Err(post_merge_sync_error(
                    root,
                    "Deleted remote-ref evidence must follow the exact Retained finalization root",
                ));
            }
            if receipt.schema_version
                == cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
            {
                if root_receipt.schema_version != receipt.schema_version {
                    return Err(post_merge_sync_error(
                        root,
                        "schema-v4 Deleted evidence requires a schema-v4 Retained root",
                    ));
                }
                let root_sync = root_receipt.post_merge_sync.as_ref().ok_or_else(|| {
                    post_merge_sync_error(root, "Retained root is missing post-merge evidence")
                })?;
                validate_post_merge_sync_delegated_evidence(root, &root_receipt, root_sync)?;
            }
            Some(root_receipt.timestamp)
        } else {
            None
        };
    let bindings = [
        (
            &source,
            &sync.source_evidence_digest,
            sync.source_pull_request.url.as_str(),
        ),
        (
            &synchronization,
            &sync.sync_evidence_digest,
            sync.sync_pull_request.url.as_str(),
        ),
        (
            &remote,
            &sync.remote_evidence_digest,
            sync.remote_branch_ref.as_str(),
        ),
    ];
    for (selected, digest, subject) in bindings {
        let evidence = selected.evidence();
        if &evidence.digest != digest
            || evidence.provider != receipt.provider
            || evidence.subject != subject
            || evidence.validity != EvidenceValidity::Valid
            || evidence.assurance.rank() < EvidenceAssurance::ProviderVerified.rank()
        {
            return Err(post_merge_sync_error(
                root,
                format!("delegated evidence binding is insufficient for {subject}"),
            ));
        }
        let collected_at =
            chrono::DateTime::parse_from_rfc3339(&evidence.collected_at).map_err(|error| {
                post_merge_sync_error(root, format!("delegated evidence time is invalid: {error}"))
            })?;
        let bound_at =
            chrono::DateTime::parse_from_rfc3339(selected.bound_at()).map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("delegated evidence binding time is invalid: {error}"),
                )
            })?;
        if collected_at > bound_at || bound_at > timestamp {
            return Err(post_merge_sync_error(
                root,
                "delegated evidence collection and binding times must precede the finalization receipt",
            ));
        }
    }
    if receipt.provider == cockpit_protocol::gitlab_finalization::PROVIDER {
        return gitlab_finalization::validate_persisted(
            root,
            receipt,
            sync,
            [&source, &synchronization, &remote],
            retained_root_timestamp.as_deref(),
        );
    }
    let source_repository = github_repository_from_pull_request_url(&sync.source_pull_request.url)
        .map(|(repository, _)| repository)
        .ok_or_else(|| post_merge_sync_error(root, "source PR URL is not a GitHub PR URL"))?;
    validate_github_pull_request_observation(
        root,
        source.evidence(),
        &sync.source_pull_request,
        &source_repository,
        None,
    )?;
    validate_github_pull_request_observation(
        root,
        synchronization.evidence(),
        &sync.sync_pull_request,
        &source_repository,
        Some(&receipt.branch.name),
    )?;
    validate_github_remote_ref_observation(
        root,
        remote.evidence(),
        sync,
        &source_repository,
        retained_root_timestamp.as_deref(),
        remote.bound_at(),
        &receipt.timestamp,
    )?;
    Ok(())
}

fn validate_post_merge_sync_local_state(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    let expected_remote_state = match receipt.result.disposition {
        ResourceFinalizationDisposition::Retained => PostMergeSyncRemoteBranchState::Present,
        ResourceFinalizationDisposition::Deleted
            if receipt.provider == cockpit_protocol::gitlab_finalization::PROVIDER =>
        {
            PostMergeSyncRemoteBranchState::ObservedAbsent
        }
        ResourceFinalizationDisposition::Deleted => PostMergeSyncRemoteBranchState::Deleted,
        _ => {
            return Err(post_merge_sync_error(
                root,
                "post-merge sync supports only retained roots and deleted transitions",
            ));
        }
    };
    if sync.remote_branch_state != expected_remote_state {
        return Err(post_merge_sync_error(
            root,
            "delegated remote branch state does not match the finalization disposition",
        ));
    }
    if canonical_path(root)? == canonical_expected_path(&receipt.worktree.path)? {
        return Err(post_merge_sync_error(
            root,
            "post-merge sync proof must be inspected from a surviving control checkout",
        ));
    }
    let target = Path::new(&receipt.worktree.path);
    let expected_git_dir_path = Path::new(&sync.worktree_git_dir);
    let expected_git_dir = canonical_expected_path(&sync.worktree_git_dir)?;
    let records = git_worktree_records(root)?;
    let matching = records
        .iter()
        .filter(|record| {
            record
                .path
                .as_deref()
                .is_some_and(|path| worktree_paths_identical(path, target))
        })
        .collect::<Vec<_>>();
    if receipt.result.disposition == ResourceFinalizationDisposition::Retained {
        let git_dir_metadata =
            fs::symlink_metadata(expected_git_dir_path).map_err(|source| ObserverError::Read {
                path: expected_git_dir_path.to_path_buf(),
                source,
            })?;
        if git_dir_metadata.file_type().is_symlink() || !git_dir_metadata.is_dir() {
            return Err(post_merge_sync_error(
                root,
                "retained worktree Git directory is not a real directory",
            ));
        }
        let branch_ref = format!("refs/heads/{}", receipt.branch.name);
        let ref_state = git_text(
            root,
            &[
                "for-each-ref",
                "--format=%(objectname) %(refname)",
                &branch_ref,
            ],
        )
        .ok_or_else(|| post_merge_sync_error(root, "cannot determine retained local branch"))?;
        if ref_state != format!("{} {branch_ref}", receipt.branch.head_revision)
            || matching.len() != 1
            || matching[0].head.as_deref() != Some(receipt.worktree.head_revision.as_str())
            || matching[0].branch_ref.as_deref() != Some(branch_ref.as_str())
        {
            return Err(post_merge_sync_error(
                root,
                "retained branch/worktree does not match the exact local Git registration",
            ));
        }
        let actual_branch = git_text(target, &["branch", "--show-current"])
            .ok_or_else(|| post_merge_sync_error(root, "cannot read retained worktree branch"))?;
        let actual_head = git_text(target, &["rev-parse", "--verify", "HEAD"])
            .ok_or_else(|| post_merge_sync_error(root, "cannot read retained worktree HEAD"))?;
        let actual_status = git_text(target, &["status", "--porcelain", "--untracked-files=all"])
            .ok_or_else(|| {
            post_merge_sync_error(root, "cannot read retained worktree status")
        })?;
        if actual_branch != receipt.branch.name
            || actual_head != receipt.worktree.head_revision
            || !actual_status.is_empty()
        {
            return Err(post_merge_sync_error(
                root,
                "retained worktree branch, HEAD, or clean state differs from the receipt",
            ));
        }
        let target_metadata =
            fs::symlink_metadata(target).map_err(|source| ObserverError::Read {
                path: target.to_path_buf(),
                source,
            })?;
        if target_metadata.file_type().is_symlink() || !target_metadata.is_dir() {
            return Err(post_merge_sync_error(
                root,
                "retained worktree path is not a real directory",
            ));
        }
        let git_file = target.join(".git");
        let git_file_metadata =
            fs::symlink_metadata(&git_file).map_err(|source| ObserverError::Read {
                path: git_file.clone(),
                source,
            })?;
        if git_file_metadata.file_type().is_symlink() || !git_file_metadata.is_file() {
            return Err(post_merge_sync_error(
                root,
                "retained worktree has no regular .git file",
            ));
        }
        let git_file_contents =
            super::read_governance_text(&git_file).map_err(|source| ObserverError::Read {
                path: git_file.clone(),
                source,
            })?;
        let git_dir_line = git_file_contents
            .trim()
            .strip_prefix("gitdir: ")
            .ok_or_else(|| {
                post_merge_sync_error(root, "retained worktree .git file is malformed")
            })?;
        let reported_git_dir = Path::new(git_dir_line);
        let reported_git_dir = if reported_git_dir.is_absolute() {
            reported_git_dir.to_path_buf()
        } else {
            git_file
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(reported_git_dir)
        };
        if canonical_path(&reported_git_dir)? != expected_git_dir {
            return Err(post_merge_sync_error(
                root,
                "retained worktree .git identity differs",
            ));
        }
    } else if receipt.result.disposition == ResourceFinalizationDisposition::Deleted
        && !local_resources_deleted(root, receipt)?
    {
        return Err(post_merge_sync_error(
            root,
            "deleted finalization still has a local branch or registered/recreated worktree",
        ));
    }
    if git_common_dir(root)? != canonical_expected_path(&sync.git_common_dir)? {
        return Err(post_merge_sync_error(
            root,
            "control checkout Git common directory differs",
        ));
    }
    Ok(())
}

fn validate_post_merge_layout_stages(
    root: &Path,
    id: &str,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    use cockpit_protocol::{PostMergeDocumentation as Docs, PostMergeLifecycleLayout as Layout};
    let source = &sync.source_pull_request;
    let followup = &sync.sync_pull_request;
    let m0 = source
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "missing source merge"))?;
    let m1 = followup
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "missing sync merge"))?;
    prove_clean_merge(root, &source.base_revision, &source.head_revision, m0)?;
    if !is_ancestor(root, m0, &followup.base_revision)? {
        return Err(post_merge_sync_error(
            root,
            "actual sync base does not contain the source merge",
        ));
    }
    let (_, m1_parents) = commit_tree_and_parents(root, m1)?;
    if m1_parents.len() != 2 {
        return Err(post_merge_sync_error(
            root,
            "sync merge commit must have exactly two parents",
        ));
    }
    let actual_base = &m1_parents[0];
    if m1_parents[1] != followup.head_revision {
        return Err(post_merge_sync_error(
            root,
            "actual sync merge second parent does not match the reviewed PR head",
        ));
    }
    if !is_ancestor(root, &followup.base_revision, actual_base)? {
        return Err(post_merge_sync_error(
            root,
            "provider-reported sync base is not an ancestor of the actual merge first parent",
        ));
    }
    if git_text(root, &["merge-base", actual_base, &followup.head_revision]).as_deref()
        != Some(source.head_revision.as_str())
    {
        return Err(post_merge_sync_error(
            root,
            "actual sync base must preserve the original source-head fork",
        ));
    }
    prove_clean_merge(root, actual_base, &followup.head_revision, m1)?;
    if git_text(
        root,
        &[
            "merge-base",
            &followup.base_revision,
            &followup.head_revision,
        ],
    )
    .as_deref()
        != Some(source.head_revision.as_str())
        || is_ancestor(root, m0, &followup.head_revision)?
    {
        return Err(post_merge_sync_error(
            root,
            "sync branch must preserve the original source-head fork",
        ));
    }
    let combined = sync.lifecycle_layout == Some(Layout::Combined);
    let finish_parent = single_parent(root, &sync.finish_revision)?;
    validate_layout_attempt_history(
        root,
        id,
        &source.head_revision,
        &finish_parent,
        &sync.finish_revision,
        m1,
    )?;
    let active = format!(".ai/work-items/active/{id}");
    let archive = format!(".ai/work-items/archive/{id}");
    require_same_git_blob_at(
        root,
        &source.head_revision,
        &format!("{active}.contract.json"),
        &sync.archive_revision,
        &format!("{archive}.contract.json"),
    )?;
    let artifacts = [
        "contract.json",
        "summary.json",
        "outcome.json",
        "events.jsonl",
        "task-report.json",
        "task-report.md",
    ];
    let final_prefix = if combined { &archive } else { &active };
    let mut lifecycle_changes = Vec::new();
    for suffix in artifacts {
        let old = format!("{active}.{suffix}");
        let new = format!("{final_prefix}.{suffix}");
        if combined {
            if git_path_exists(root, &finish_parent, &format!("{archive}.{suffix}")) {
                return Err(post_merge_sync_error(
                    root,
                    "combined lifecycle cannot overwrite an existing archive",
                ));
            }
            if git_path_exists(root, &finish_parent, &old) {
                lifecycle_changes.push(format!("D:{old}"));
            }
            lifecycle_changes.push(format!("A:{new}"));
        } else if suffix != "contract.json" {
            lifecycle_changes.push(format!(
                "{}:{new}",
                if git_path_exists(root, &finish_parent, &old) {
                    "M"
                } else {
                    "A"
                }
            ));
        }
    }
    if combined {
        let path = format!("{archive}.archive.json");
        if git_path_exists(root, &finish_parent, &path) {
            return Err(post_merge_sync_error(
                root,
                "archive manifest already exists",
            ));
        }
        lifecycle_changes.push(format!("A:{path}"));
    }
    let verification_path = format!(".ai/evidence/{id}.verification.json");
    if git_blob_bytes(root, &finish_parent, &verification_path).ok()
        != git_blob_bytes(root, &sync.finish_revision, &verification_path).ok()
    {
        lifecycle_changes.push(format!(
            "{}:{verification_path}",
            if git_path_exists(root, &finish_parent, &verification_path) {
                "M"
            } else {
                "A"
            }
        ));
    }
    for path in layout_new_attempt_paths(root, id, &source.head_revision, &sync.finish_revision)? {
        if !git_path_exists(root, &finish_parent, &path) {
            lifecycle_changes.push(format!("A:{path}"));
        }
    }
    validate_stage_changes(root, &sync.finish_revision, &lifecycle_changes)?;
    validate_layout_finish_semantics(
        root,
        id,
        &finish_parent,
        &sync.finish_revision,
        &sync.archive_revision,
        combined,
    )?;
    if !combined {
        require_exact_parent_chain(root, &sync.archive_revision, &[&sync.finish_revision])?;
        let archive_changes = archive_stage_path_changes(&active, &archive);
        validate_stage_changes(root, &sync.archive_revision, &archive_changes)?;
        validate_archive_stage_bytes(root, id, &sync.finish_revision, &sync.archive_revision)?;
    }
    match sync.documentation {
        Some(Docs::Projected) => {
            require_exact_parent_chain(root, &sync.docs_revision, &[&sync.archive_revision])?;
            let expected = [
                "M:docs/reference/reference-parity.md".to_owned(),
                "M:docs/reference/reference-parity.zh-CN.md".to_owned(),
                "M:docs/reference/reference-parity.ja.md".to_owned(),
                format!("M:docs/work-items/{id}.md"),
                format!("M:docs/work-items/{id}.zh-CN.md"),
                format!("M:docs/work-items/{id}.ja.md"),
            ];
            validate_stage_changes(root, &sync.docs_revision, &expected)?;
            validate_documentation_projection(
                root,
                id,
                &sync.archive_revision,
                &sync.docs_revision,
            )?;
            for path in expected.iter().map(|entry| &entry[2..]) {
                require_same_git_blob(root, &sync.docs_revision, m1, path)?;
            }
        }
        Some(Docs::Absent) => {
            let contract = git_json(
                root,
                &source.head_revision,
                &format!("{active}.contract.json"),
            )?;
            if !contract["documentationImpact"].is_null()
                || contract["scope"].as_array().is_some_and(|paths| {
                    paths.iter().any(|p| {
                        p.as_str().is_some_and(|p| {
                            p.starts_with("docs/work-items/") || p.contains("reference-parity")
                        })
                    })
                })
            {
                return Err(post_merge_sync_error(
                    root,
                    "Contract declares documentation obligations incompatible with absent projection",
                ));
            }
            for rev in [
                &source.head_revision,
                &finish_parent,
                &sync.archive_revision,
                &followup.base_revision,
                &followup.head_revision,
                actual_base,
                &m1.to_owned(),
            ] {
                validate_absent_projection(root, id, rev)?;
            }
        }
        None => {
            return Err(post_merge_sync_error(
                root,
                "documentation mode is required",
            ));
        }
    }
    if sync.docs_revision != followup.head_revision {
        return Err(post_merge_sync_error(
            root,
            "sync head differs from the final lifecycle/documentation revision",
        ));
    }
    validate_current_archive_matches_revision(root, id, &sync.archive_revision)?;
    let archive_checkout = materialize_git_revision(root, &sync.archive_revision)?;
    let manifest = git_json(
        root,
        &sync.archive_revision,
        &format!("{archive}.archive.json"),
    )?;
    super::verify_archive_manifest(&archive_checkout.repository, id, &manifest)?;
    for suffix in artifacts.into_iter().chain(["archive.json"]) {
        require_same_git_blob(
            root,
            &sync.archive_revision,
            m1,
            &format!("{archive}.{suffix}"),
        )?;
    }
    require_same_git_blob(root, &sync.finish_revision, m1, &verification_path)?;
    let main_ref = format!(
        "refs/remotes/{}/{}",
        followup.base_remote, followup.base_branch
    );
    let current = git_text(root, &["rev-parse", "--verify", &main_ref])
        .ok_or_else(|| post_merge_sync_error(root, "cannot resolve current main"))?;
    if !is_ancestor(root, m1, &current)? {
        return Err(post_merge_sync_error(
            root,
            "current main does not contain the reviewed sync merge",
        ));
    }
    Ok(())
}

fn git_path_exists(root: &Path, rev: &str, path: &str) -> bool {
    git_text(root, &["rev-parse", "--verify", &format!("{rev}:{path}")]).is_some()
}

fn single_parent(root: &Path, rev: &str) -> Result<String, ObserverError> {
    let (_, parents) = commit_tree_and_parents(root, rev)?;
    if parents.len() != 1 {
        return Err(post_merge_sync_error(
            root,
            "lifecycle revision must have exactly one parent",
        ));
    }
    Ok(parents[0].clone())
}

fn require_same_git_blob_at(
    root: &Path,
    a: &str,
    ap: &str,
    b: &str,
    bp: &str,
) -> Result<(), ObserverError> {
    if git_blob_bytes(root, a, ap)? != git_blob_bytes(root, b, bp)? {
        return Err(post_merge_sync_error(
            root,
            format!("immutable artifact changed: {ap} -> {bp}"),
        ));
    }
    Ok(())
}

fn prove_clean_merge(
    root: &Path,
    base: &str,
    head: &str,
    merge: &str,
) -> Result<(), ObserverError> {
    require_exact_parent_chain(root, merge, &[base, head])?;
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-tree", "--write-tree", base, head])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(post_merge_sync_error(
            root,
            "merge result is conflicted or cannot be proven",
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let expected = stdout.lines().next().unwrap_or_default();
    if !valid_git_object_id(expected) || commit_tree_and_parents(root, merge)?.0 != expected {
        return Err(post_merge_sync_error(
            root,
            "actual merge tree contains unproven content",
        ));
    }
    Ok(())
}

fn validate_absent_projection(root: &Path, id: &str, rev: &str) -> Result<(), ObserverError> {
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", rev])
        .ok_or_else(|| post_merge_sync_error(root, "cannot inventory documentation"))?;
    let short = id.split('-').take(2).collect::<Vec<_>>().join("-");
    if paths.lines().any(|path| {
        path.starts_with(&format!("docs/work-items/{id}."))
            || path.starts_with(&format!("docs/work-items/{short}."))
            || path.starts_with(&format!("docs/work-items/{short}-"))
    }) {
        return Err(post_merge_sync_error(
            root,
            "absent projection has an existing Work Item page",
        ));
    }
    let grep = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "color.grep=false",
            "grep",
            "-I",
            "-n",
            "-F",
            "-e",
            id,
            "-e",
            &short,
            rev,
            "--",
            "docs/",
            "agents/",
        ])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
    match grep.status.code() {
        Some(1) => return Ok(()),
        Some(0) => {}
        _ => {
            return Err(post_merge_sync_error(
                root,
                "cannot inspect documentation references",
            ));
        }
    }
    for line in String::from_utf8_lossy(&grep.stdout).lines() {
        let fields = line.splitn(4, ':').collect::<Vec<_>>();
        if fields.len() != 4 {
            return Err(post_merge_sync_error(
                root,
                "documentation observation is malformed",
            ));
        }
        let path = fields[1];
        let text = fields[3];
        if (path.contains("reference-parity")
            && text
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .any(|token| token == short || token == id))
            || text.contains(&format!(".ai/work-items/active/{id}"))
        {
            return Err(post_merge_sync_error(
                root,
                "absent projection has a parity entry or active document reference",
            ));
        }
    }
    Ok(())
}

fn validate_layout_attempt_history(
    root: &Path,
    id: &str,
    source: &str,
    finish_parent: &str,
    finish: &str,
    merge: &str,
) -> Result<(), ObserverError> {
    let bindings = finish_attempt_bindings(root, id, source, finish)?;
    let prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let range = format!("{source}..{finish_parent}");
    let commits = git_text(root, &["rev-list", "--first-parent", "--reverse", &range])
        .ok_or_else(|| post_merge_sync_error(root, "cannot enumerate lifecycle history"))?;
    let mut previous = source.to_owned();
    for commit in commits.lines() {
        require_exact_parent_chain(root, commit, &[&previous])?;
        let changes = git_text(
            root,
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-status",
                "--no-renames",
                "-r",
                &previous,
                commit,
            ],
        )
        .ok_or_else(|| post_merge_sync_error(root, "cannot inspect lifecycle history"))?;
        if changes.is_empty()
            || changes
                .lines()
                .any(|line| !line.starts_with(&format!("A\t{prefix}")))
        {
            return Err(post_merge_sync_error(
                root,
                "pre-lifecycle history may only append immutable attempts",
            ));
        }
        let expected = changes
            .lines()
            .map(|line| format!("A:{}", line.split_once('\t').unwrap().1))
            .collect::<Vec<_>>();
        validate_stage_changes(root, commit, &expected)?;
        previous = commit.to_owned();
    }
    if previous != finish_parent {
        return Err(post_merge_sync_error(
            root,
            "lifecycle parent is not the declared source chain",
        ));
    }
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", finish_parent])
        .ok_or_else(|| post_merge_sync_error(root, "cannot inventory immutable attempts"))?;
    for path in paths.lines().filter(|p| p.starts_with(&prefix)) {
        require_same_git_blob(root, finish_parent, finish, path)?;
        require_same_git_blob(root, finish_parent, merge, path)?;
    }
    let verification_path = format!(".ai/evidence/{id}.verification.json");
    let verification = git_json(root, finish, &verification_path)?;
    let changed_verification = git_blob_bytes(root, source, &verification_path).ok()
        != git_blob_bytes(root, finish, &verification_path).ok();
    let signed_attempt =
        if changed_verification && verification.get("verificationAdmission").is_some() {
            Some(super::verification_admission::attested_attempt_path(
                root,
                id,
                &verification,
            )?)
        } else {
            None
        };
    let mut successful_attempt_binds_receipt = false;
    for path in layout_new_attempt_paths(root, id, source, finish)? {
        let suffix = path
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(".json"))
            .unwrap_or_default();
        let attempt = git_json(root, finish, &path)?;
        if !finish_attempt_matches(&attempt, suffix, id, &bindings) {
            return Err(post_merge_sync_error(
                root,
                "new attempt has invalid identity or execution binding",
            ));
        }
        validate_finish_checkpoint_parent(root, finish, merge, &attempt, id, &bindings)?;
        require_same_git_blob(root, finish, merge, &path)?;
        if attempt["passed"] == true
            && attempt["state"] == "execution_completed"
            && attempt["receipt"] == verification["receipt"]
            && signed_attempt
                .as_deref()
                .is_none_or(|signed| signed == path)
        {
            successful_attempt_binds_receipt = true;
        }
    }
    if changed_verification && !successful_attempt_binds_receipt {
        return Err(post_merge_sync_error(
            root,
            "changed verification requires a new successful immutable attempt with the exact receipt",
        ));
    }
    Ok(())
}

fn layout_new_attempt_paths(
    root: &Path,
    id: &str,
    source: &str,
    finish: &str,
) -> Result<Vec<String>, ObserverError> {
    let prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", finish])
        .ok_or_else(|| post_merge_sync_error(root, "cannot inventory new attempts"))?;
    Ok(paths
        .lines()
        .filter(|p| p.starts_with(&prefix) && !git_path_exists(root, source, p))
        .map(str::to_owned)
        .collect())
}

fn analysis_recipe_source_matches(historical: &[u8], compiled: &[u8]) -> bool {
    let normalized = |bytes: &[u8]| {
        bytes
            .iter()
            .enumerate()
            .filter_map(|(i, b)| (!(*b == b'\r' && bytes.get(i + 1) == Some(&b'\n'))).then_some(*b))
            .collect::<Vec<_>>()
    };
    let historical = normalized(historical);
    let compiled = normalized(compiled);
    if historical == compiled {
        return true;
    }
    if historical.contains(&b'\r') || compiled.contains(&b'\r') {
        return false;
    }
    let (Some(historical_v1), Some(compiled_v1)) = (
        historical_analysis_recipe_projection(&historical),
        historical_analysis_recipe_projection(&compiled),
    ) else {
        return false;
    };
    if historical_v1 == compiled_v1 {
        return true;
    }
    let historical_v1_digest = Digest::sha256_bytes(historical_v1.as_bytes()).to_string();
    let compiled_v1_digest = Digest::sha256_bytes(compiled_v1.as_bytes()).to_string();
    const SUPPORTED_V1_TRANSITIONS: &[(&str, &str)] = &[(
        "sha256:4edadbd1f9a576490bcaf37f3276a1c4df60a2af8272d087dcb194f4ccc1bf40",
        "sha256:2c9adc8252be3327fe7c3d228248284041fd60fbe0572bdc504695afe5f73e2b",
    )];
    if SUPPORTED_V1_TRANSITIONS.iter().any(|(previous, current)| {
        *previous == historical_v1_digest && *current == compiled_v1_digest
    }) {
        return true;
    }

    let (Some(historical_v2), Some(compiled_v2)) = (
        production_analysis_recipe_projection_v2(&historical),
        production_analysis_recipe_projection_v2(&compiled),
    ) else {
        return false;
    };
    if historical_v2 == compiled_v2 {
        return true;
    }
    let historical_v2_digest = Digest::sha256_bytes(historical_v2.as_bytes()).to_string();
    let compiled_v2_digest = Digest::sha256_bytes(compiled_v2.as_bytes()).to_string();
    const SUPPORTED_V2_TRANSITIONS: &[(&str, &str)] = &[
        (
            "sha256:74b36a4062476f015ffeb4e77176b18c6d9c3f75804f8f5524fbab742613f11b",
            "sha256:681a972d5228b8ff5a6adc9120a4e728f3c625f1e36ff1da4bdeb57abdf9548e",
        ),
        (
            "sha256:74b36a4062476f015ffeb4e77176b18c6d9c3f75804f8f5524fbab742613f11b",
            "sha256:83ce73337cd744c5febbd9f084226f37bb15a7d805eaab3e1d831cd50459de68",
        ),
        (
            "sha256:681a972d5228b8ff5a6adc9120a4e728f3c625f1e36ff1da4bdeb57abdf9548e",
            "sha256:83ce73337cd744c5febbd9f084226f37bb15a7d805eaab3e1d831cd50459de68",
        ),
    ];
    SUPPORTED_V2_TRANSITIONS.iter().any(|(previous, current)| {
        *previous == historical_v2_digest && *current == compiled_v2_digest
    })
}

fn historical_analysis_recipe_projection(source: &[u8]) -> Option<String> {
    analysis_recipe_projection(source, false)
}

fn production_analysis_recipe_projection_v2(source: &[u8]) -> Option<String> {
    analysis_recipe_projection(source, true)
}

fn analysis_recipe_projection(source: &[u8], omit_test_only_items: bool) -> Option<String> {
    use syn::spanned::Spanned;

    let source = std::str::from_utf8(source).ok()?;
    let module = syn::parse_file(source).ok()?;
    let mut omitted = Vec::new();
    let mut writer_count = 0;
    let mut caller_writer_count = 0;
    let mut digest_count = 0;
    let mut implementation_count = 0;
    let mut obsolete_import_count = 0;
    for item in &module.items {
        if omit_test_only_items && exact_top_level_cfg_test_item(item)? {
            omitted.push(item.span().byte_range());
            continue;
        }
        if let syn::Item::Fn(function) = item {
            match function.sig.ident.to_string().as_str() {
                "record_work_item_material_review" => {
                    if !historical_writer_has_only_local_effects(function) {
                        return None;
                    }
                    writer_count += 1;
                    omitted.push(item.span().byte_range());
                }
                "record_work_item_material_review_with_caller" => {
                    if !historical_writer_has_only_local_effects(function) {
                        return None;
                    }
                    caller_writer_count += 1;
                    omitted.push(item.span().byte_range());
                }
                "implementation_digest_from_sources" => digest_count += 1,
                "analysis_implementation_digest" => implementation_count += 1,
                _ => {}
            }
        }
        if let syn::Item::Use(import) = item
            && import.attrs.is_empty()
            && matches!(import.vis, syn::Visibility::Inherited)
            && import.leading_colon.is_none()
            && let syn::UseTree::Path(path) = &import.tree
            && path.ident == "super"
            && let syn::UseTree::Group(group) = path.tree.as_ref()
        {
            for pair in group.items.pairs() {
                if let syn::UseTree::Name(name) = pair.value()
                    && name.ident == "require_current_action_admission"
                {
                    obsolete_import_count += 1;
                    let comma = pair.punct()?;
                    omitted.push(name.span().byte_range().start..comma.span().byte_range().end);
                }
            }
        }
    }
    if writer_count != 1
        || caller_writer_count > 1
        || digest_count != 1
        || implementation_count != 1
        || obsolete_import_count > 1
    {
        return None;
    }
    omitted.sort_unstable_by_key(|range| range.start);
    if omitted.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return None;
    }
    let mut projection = source.to_owned();
    for range in omitted.into_iter().rev() {
        if range.start > range.end
            || range.end > projection.len()
            || !projection.is_char_boundary(range.start)
            || !projection.is_char_boundary(range.end)
        {
            return None;
        }
        projection.replace_range(range, "");
    }
    projection
        .parse::<proc_macro2::TokenStream>()
        .ok()
        .map(|tokens| tokens.to_string())
}

fn exact_top_level_cfg_test_item(item: &syn::Item) -> Option<bool> {
    let attrs = match item {
        syn::Item::Const(value) => &value.attrs,
        syn::Item::Enum(value) => &value.attrs,
        syn::Item::ExternCrate(value) => &value.attrs,
        syn::Item::Fn(value) => &value.attrs,
        syn::Item::ForeignMod(value) => &value.attrs,
        syn::Item::Impl(value) => &value.attrs,
        syn::Item::Macro(value) => &value.attrs,
        syn::Item::Mod(value) => &value.attrs,
        syn::Item::Static(value) => &value.attrs,
        syn::Item::Struct(value) => &value.attrs,
        syn::Item::Trait(value) => &value.attrs,
        syn::Item::TraitAlias(value) => &value.attrs,
        syn::Item::Type(value) => &value.attrs,
        syn::Item::Union(value) => &value.attrs,
        syn::Item::Use(value) => &value.attrs,
        syn::Item::Verbatim(_) => return None,
        _ => return None,
    };
    if attrs.len() != 1 {
        return Some(false);
    }
    let syn::Meta::List(meta) = &attrs[0].meta else {
        return Some(false);
    };
    if !meta.path.is_ident("cfg") {
        return Some(false);
    }
    Some(matches!(
        meta.parse_args::<syn::Meta>(),
        Ok(syn::Meta::Path(path)) if path.is_ident("test")
    ))
}

fn historical_writer_has_only_local_effects(function: &syn::ItemFn) -> bool {
    struct LocalWriter(bool);
    fn opaque_value_tokens_are_local(tokens: proc_macro2::TokenStream) -> bool {
        tokens.into_iter().all(|token| match token {
            proc_macro2::TokenTree::Group(group) => opaque_value_tokens_are_local(group.stream()),
            proc_macro2::TokenTree::Punct(punct) => !matches!(punct.as_char(), '#' | '!'),
            proc_macro2::TokenTree::Ident(ident) => ident != "macro_rules" && ident != "macro",
            proc_macro2::TokenTree::Literal(_) => true,
        })
    }
    impl<'ast> syn::visit::Visit<'ast> for LocalWriter {
        fn visit_item(&mut self, _: &'ast syn::Item) {
            self.0 = false;
        }
        fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
            self.0 &= attribute.path().is_ident("doc");
        }
        fn visit_macro(&mut self, value: &'ast syn::Macro) {
            let names = value
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>();
            self.0 &= value.path.leading_colon.is_none()
                && (names == ["format"] || names == ["serde_json", "json"])
                && value
                    .path
                    .segments
                    .iter()
                    .all(|segment| matches!(segment.arguments, syn::PathArguments::None))
                && opaque_value_tokens_are_local(value.tokens.clone());
        }
    }
    let mut visitor = LocalWriter(true);
    syn::visit::visit_item_fn(&mut visitor, function);
    visitor.0
}

fn apply_historical_material_projection(
    root: &Path,
    contract: &Contract,
    summary_path: &Path,
    decision: &mut cockpit_core::GovernanceDecision,
) -> Result<(), ObserverError> {
    use cockpit_protocol::{
        MaterialInspectionReviewDecisionInput, MaterialInspectionReviewDecisionReceipt,
    };
    let mut projection =
        super::material_review::material_review_gate_projection(root, contract, summary_path)?;
    if projection
        .effective_unknowns
        .iter()
        .any(|s| s == "material_review_receipt_stale")
    {
        let summary: serde_json::Value = read_json(summary_path)?;
        let pointer = &summary["materialReviewReceipt"];
        let path = pointer["path"].as_str().ok_or_else(|| {
            post_merge_sync_error(root, "historical material receipt path missing")
        })?;
        if !path.starts_with(&format!(
            ".ai/evidence/material-inspection-review/{}/",
            contract.work_item_id
        )) || path.contains("..")
        {
            return Err(post_merge_sync_error(
                root,
                "historical material receipt path is foreign",
            ));
        }
        let bytes = super::read_governance_bytes(root.join(path)).map_err(|source| {
            ObserverError::Read {
                path: root.join(path),
                source,
            }
        })?;
        if pointer["digest"] != Digest::sha256_bytes(&bytes).to_string() {
            return Err(post_merge_sync_error(
                root,
                "historical material receipt byte binding is invalid",
            ));
        }
        super::reject_duplicate_json_keys(&bytes).map_err(|e| post_merge_sync_error(root, e))?;
        let receipt: MaterialInspectionReviewDecisionReceipt = serde_json::from_slice(&bytes)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        receipt
            .validate_integrity()
            .map_err(|e| post_merge_sync_error(root, e))?;
        let mut request = super::material_review::material_review_request(root, contract)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        let reviewed = receipt.reviewed_source_head.as_deref().ok_or_else(|| {
            post_merge_sync_error(root, "historical reviewed source head missing")
        })?;
        if !is_ancestor(root, reviewed, &request.reviewed_source_head)? {
            return Err(post_merge_sync_error(
                root,
                "historical review source is not an ancestor",
            ));
        }
        let recipe_source = git_blob_bytes(
            root,
            reviewed,
            "crates/cockpit-repository/src/material_review.rs",
        )?;
        if !analysis_recipe_source_matches(&recipe_source, include_bytes!("material_review.rs")) {
            return Err(post_merge_sync_error(
                root,
                "historical material digest recipe is unsupported",
            ));
        }
        use sha2::{Digest as _, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(b"ai-cockpit:material-analysis-implementation:v1\0");
        for path in [
            "Cargo.lock",
            "crates/cockpit-core/src/lib.rs",
            "crates/cockpit-git/src/lib.rs",
            "crates/cockpit-protocol/src/lib.rs",
            "crates/cockpit-protocol/src/contract_amendment.rs",
            "crates/cockpit-repository/Cargo.toml",
            "crates/cockpit-repository/src/governance_controls.rs",
            "crates/cockpit-repository/src/lib.rs",
            "crates/cockpit-repository/src/material_review.rs",
            "crates/cockpit-repository/src/rust_material.rs",
            "crates/cockpit-repository/src/status_projection.rs",
        ] {
            require_same_git_blob(root, reviewed, &request.reviewed_source_head, path)?;
            let bytes = git_blob_bytes(root, reviewed, path)?;
            hasher.update((path.len() as u64).to_le_bytes());
            hasher.update(path.as_bytes());
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
        }
        let typed_contract_digest = request.contract_digest.clone();
        request.contract_digest = super::contract_digest(&root.join(format!(
            ".ai/work-items/active/{}.contract.json",
            contract.work_item_id
        )))?;
        request.analysis_implementation_digest = Digest::sha256_bytes(&hasher.finalize());
        request.reviewed_source_head = reviewed.into();
        let mut value = serde_json::to_value(&request)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        for key in ["requestDigest", "reviewedSourceHead", "reviewDiagnostic"] {
            value.as_object_mut().unwrap().remove(key);
        }
        request.request_digest = cockpit_protocol::digest_json(&serde_json::json!([
            "ai-cockpit:material-review-request:v1",
            value
        ]))
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        let input = MaterialInspectionReviewDecisionInput {
            schema_version: receipt.schema_version,
            decision: receipt.decision,
            request_digest: receipt.request_digest.clone(),
            reviewer_actor: receipt.reviewer_actor.clone(),
            authority_source: receipt.authority_source.clone(),
            assurance: receipt.assurance,
            evidence_refs: receipt.evidence_refs.clone(),
            rationale: receipt.rationale.clone(),
            residual_risk: receipt.residual_risk.clone(),
        };
        if request.request_digest != receipt.request_digest
            || request.contract_digest != receipt.contract_digest
        {
            return Err(post_merge_sync_error(
                root,
                "historical review does not bind the original canonical Contract/request",
            ));
        }
        let original_contract_digest = request.contract_digest.clone();
        let original_request_digest = request.request_digest.clone();
        request.contract_digest = typed_contract_digest;
        let mut typed_value = serde_json::to_value(&request)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        for key in ["requestDigest", "reviewedSourceHead", "reviewDiagnostic"] {
            typed_value.as_object_mut().unwrap().remove(key);
        }
        request.request_digest = cockpit_protocol::digest_json(&serde_json::json!([
            "ai-cockpit:material-review-request:v1",
            typed_value
        ]))
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        let mut typed_input = input;
        typed_input.request_digest = request.request_digest.clone();
        let mut validated = super::material_review::validate_material_review_decision(
            contract,
            &request,
            &typed_input,
            &receipt.recorded_by,
            &receipt.recorded_at,
        )
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        validated.contract_digest = original_contract_digest;
        validated.request_digest = original_request_digest;
        validated.receipt_digest = validated
            .canonical_digest()
            .map_err(|e| post_merge_sync_error(root, e))?;
        if validated != receipt
            || pointer["receiptDigest"] != receipt.receipt_digest.to_string()
            || pointer["requestDigest"] != receipt.request_digest.to_string()
        {
            return Err(post_merge_sync_error(
                root,
                "historical material receipt does not bind its original request",
            ));
        }
        projection.effective_unknowns.retain(|s| {
            s != "material_review_receipt_stale"
                && s != "repository_material_inspection_unavailable"
        });
        projection.discharged_unknowns = vec!["repository_material_inspection_unavailable".into()];
        projection.review_receipt_digest = Some(receipt.receipt_digest);
        projection.review_assurance = Some(receipt.assurance);
    }
    let projection =
        super::material_review::apply_material_review_projection_to_decision(projection, decision);
    if projection.blocked_by_finding
        || projection.projection_unavailable
        || !decision.unknowns.is_empty()
        || !decision.blockers.is_empty()
    {
        return Err(post_merge_sync_error(
            root,
            format!(
                "historical material projection remains blocked or unknown: blockers={:?}, unknowns={:?}, findings={:?}, unavailable={}, blocked={}",
                decision.blockers,
                decision.unknowns,
                projection.finding_codes,
                projection.projection_unavailable,
                projection.blocked_by_finding
            ),
        ));
    }
    Ok(())
}

fn validate_layout_archive_manifest(
    root: &Path,
    id: &str,
    revision: &str,
    manifest: &serde_json::Value,
) -> Result<(), ObserverError> {
    let keys = [
        "actorProvenance",
        "closeRequired",
        "createdAt",
        "files",
        "historicalArtifacts",
        "occurredAt",
        "protocolVersion",
        "recordedAt",
        "repositoryId",
        "runtimeDigest",
        "runtimeVersion",
        "state",
        "workItemId",
    ];
    if manifest.as_object().is_none_or(|object| {
        object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key))
    }) || manifest["protocolVersion"] != 1
        || manifest["workItemId"] != id
        || manifest["repositoryId"] != repository_id(root).to_string()
        || manifest["state"] != "archived"
        || manifest["closeRequired"] != true
        || manifest["actorProvenance"] != "unknown"
        || manifest["historicalArtifacts"] != serde_json::json!([])
        || manifest["recordedAt"] != manifest["occurredAt"]
    {
        return Err(post_merge_sync_error(
            root,
            "ordinary archive lifecycle metadata is invalid or would weaken the real human close boundary",
        ));
    }
    let created_text = manifest["createdAt"].as_str().unwrap_or_default();
    let occurred_text = manifest["occurredAt"].as_str().unwrap_or_default();
    let created = chrono::DateTime::parse_from_rfc3339(created_text)
        .map_err(|_| post_merge_sync_error(root, "ordinary archive creation time is invalid"))?;
    let occurred = chrono::DateTime::parse_from_rfc3339(occurred_text)
        .map_err(|_| post_merge_sync_error(root, "ordinary archive occurrence time is invalid"))?;
    if !created_text.ends_with('Z')
        || !occurred_text.ends_with('Z')
        || created > occurred
        || created_text != created.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    {
        return Err(post_merge_sync_error(
            root,
            "ordinary archive actor/time binding is invalid",
        ));
    }
    let mut files = serde_json::Map::new();
    for (name, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
        ("events", "events.jsonl"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        let path = format!(".ai/work-items/archive/{id}.{suffix}");
        files.insert(format!("{name}Path"), path.clone().into());
        files.insert(
            format!("{name}Digest"),
            Digest::sha256_bytes(&git_blob_bytes(root, revision, &path)?)
                .to_string()
                .into(),
        );
    }
    if manifest["files"] != serde_json::Value::Object(files) {
        return Err(post_merge_sync_error(
            root,
            "ordinary archive artifact map is not the exact canonical set of paths and byte digests",
        ));
    }
    Ok(())
}

fn validate_layout_finish_semantics(
    root: &Path,
    id: &str,
    parent: &str,
    finish: &str,
    archive: &str,
    combined: bool,
) -> Result<(), ObserverError> {
    use cockpit_core::DecisionState;
    use cockpit_protocol::{HumanBenefitReport, OutcomeState, OutcomeV2};
    let active = format!(".ai/work-items/active/{id}");
    let target = format!(
        ".ai/work-items/{}/{id}",
        if combined { "archive" } else { "active" }
    );
    let mut summary = git_json(root, parent, &format!("{active}.summary.json"))?;
    let observed = git_json(root, finish, &format!("{target}.summary.json"))?;
    let historical_projection_policy_absent = observed["taskOutcomeProjectionPolicy"].is_null()
        && observed["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null();
    let observed_projection_policy_absent = observed["taskOutcomeProjectionPolicy"].is_null();
    if !summary["taskOutcomeProjectionPolicy"].is_null() && observed_projection_policy_absent {
        return Err(post_merge_sync_error(
            root,
            "finish Task Outcome policy was removed from a fixed pre-finish Summary",
        ));
    }
    let evidence_path = format!(".ai/evidence/{id}.verification.json");
    let evidence = git_json(root, finish, &evidence_path)?;
    let manifest = git_json(
        root,
        archive,
        &format!(".ai/work-items/archive/{id}.archive.json"),
    )?;
    validate_layout_archive_manifest(root, id, archive, &manifest)?;
    let checkout = materialize_git_revision(root, parent)?;
    let isolated = &checkout.repository;
    let contract_path = isolated.join(format!("{active}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let snapshot = cockpit_git::GitRepository::discover(isolated)
        .and_then(|g| g.snapshot())
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    let verification_bytes = git_blob_bytes(root, finish, &evidence_path)?;
    let original_admission = if evidence.get("verificationAdmission").is_some() {
        let attempt_path =
            super::verification_admission::attested_attempt_path(root, id, &evidence)?;
        let attempt = git_json(root, finish, &attempt_path)?;
        let attempt_id = super::verification_admission::exact_attempt(root, &evidence, &attempt)?;
        Some(super::verification_admission::historical_admission(
            root, &evidence, attempt_id,
        )?)
    } else {
        None
    };
    if git_blob_bytes(root, parent, &evidence_path).ok().as_ref() != Some(&verification_bytes) {
        let runtime = RuntimeContext {
            runtime_version: evidence["runtimeVersion"]
                .as_str()
                .ok_or_else(|| post_merge_sync_error(root, "verification Runtime version missing"))?
                .into(),
            runtime_digest: serde_json::from_value(evidence["runtimeDigest"].clone())
                .map_err(|e| post_merge_sync_error(root, e.to_string()))?,
            protocol_version: 1,
        };
        super::record_verification_with_caller(
            isolated,
            id,
            &evidence["receipt"],
            &runtime,
            &snapshot,
            original_admission.as_ref().map(|proof| &proof.caller),
        )?;
        summary = read_json(&isolated.join(format!("{active}.summary.json")))?;
        if let Some(proof) = original_admission {
            summary["changedPaths"] = serde_json::json!(proof.binding.observed_changed_paths);
        }
        if historical_projection_policy_absent && let Some(summary) = summary.as_object_mut() {
            summary.remove("taskOutcomeProjectionPolicy");
        }
        let refresh = observed["preflightAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let created = evidence["createdAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let completed = observed["updatedAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        if !matches!((refresh, created, completed), (Some(r), Some(c), Some(f)) if c <= r && r <= f)
        {
            return Err(post_merge_sync_error(
                root,
                "verification refresh time is outside captured lifecycle bounds",
            ));
        }
        summary["preflightAt"] = observed["preflightAt"].clone();
    }
    fs::write(isolated.join(&evidence_path), &verification_bytes).map_err(|source| {
        ObserverError::Read {
            path: isolated.join(&evidence_path),
            source,
        }
    })?;

    let runtime = RuntimeContext {
        runtime_version: evidence["runtimeVersion"]
            .as_str()
            .ok_or_else(|| post_merge_sync_error(root, "verification Runtime version missing"))?
            .into(),
        runtime_digest: serde_json::from_value(evidence["runtimeDigest"].clone())
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?,
        protocol_version: 1,
    };
    let mut raw = super::governance_decision_for_pre_execution_boundary(
        isolated,
        &contract,
        &snapshot,
        Some(&runtime),
        None,
    )?;
    apply_historical_material_projection(
        isolated,
        &contract,
        &isolated.join(format!("{active}.summary.json")),
        &mut raw,
    )?;
    let decision = super::apply_preflight_review_evidence(isolated, &contract, raw.clone(), false)?;
    if decision.state != DecisionState::Green {
        return Err(post_merge_sync_error(
            root,
            "captured preflight refresh does not admit finish",
        ));
    }
    let controls =
        super::validate_work_item_governance_controls_with_runtime(isolated, id, &runtime)?;
    let gaps = super::governance_controls::governance_controls_gaps_for_finish(&controls);
    if !gaps.is_empty() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "historical finish governance controls do not admit finish: {}",
                gaps.join(", ")
            ),
        ));
    }
    if summary["preflightDecisionDigest"] != observed["preflightDecisionDigest"]
        || summary["preflightState"] != observed["preflightState"]
    {
        summary["preflightState"] = "green".into();
        summary["preflightDecisionDigest"] = cockpit_protocol::digest_json(
            &serde_json::to_value(raw).map_err(|e| post_merge_sync_error(root, e.to_string()))?,
        )
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?
        .to_string()
        .into();
        summary["preflightContractDigest"] =
            super::contract_digest(&contract_path)?.to_string().into();
        summary["preflightRepositorySnapshotDigest"] =
            super::snapshot_digest(&snapshot)?.to_string().into();
        let refresh = observed["preflightAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let created = evidence["createdAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let completed = observed["updatedAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        if !matches!((refresh, created, completed), (Some(r), Some(c), Some(f)) if c <= r && r <= f)
        {
            return Err(post_merge_sync_error(
                root,
                "preflight refresh time is outside captured verification/finish bounds",
            ));
        }
        summary["preflightAt"] = observed["preflightAt"].clone();
    }
    let fact = &observed["lifecycleFacts"]["finish"];
    let time = fact["occurredAt"]
        .as_str()
        .ok_or_else(|| post_merge_sync_error(root, "finish time is missing"))?;
    let parsed_time = chrono::DateTime::parse_from_rfc3339(time)
        .map_err(|_| post_merge_sync_error(root, "finish time is invalid"))?;
    let archive_time = manifest["occurredAt"]
        .as_str()
        .or_else(|| manifest["createdAt"].as_str())
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .ok_or_else(|| post_merge_sync_error(root, "archive time is invalid"))?;
    if parsed_time > archive_time
        || manifest["createdAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .is_none_or(|t| t.timestamp() < parsed_time.timestamp())
        || summary["state"] != "checkpointed"
        || summary["checkpointCount"] != 1
        || summary["preflightState"] != "green"
    {
        return Err(post_merge_sync_error(
            root,
            format!(
                "lifecycle state or time order is invalid: state={} checkpoint={} preflight={} finish={} archive={}",
                summary["state"],
                summary["checkpointCount"],
                summary["preflightState"],
                time,
                archive_time
            ),
        ));
    }
    if manifest["runtimeDigest"] != fact["runtimeDigest"]
        || manifest["runtimeVersion"] != fact["runtimeVersion"]
        || fact["runtimeDigest"] != evidence["runtimeDigest"]
        || fact["runtimeVersion"] != evidence["runtimeVersion"]
    {
        return Err(post_merge_sync_error(
            root,
            "finish/archive must preserve verification Runtime identity",
        ));
    }
    let retry = summary["recoveryRetryPending"] == true;
    let replace = retry || summary["verificationRecoveryReconciled"].as_str().is_some();
    for key in [
        "failedGate",
        "recoveryCondition",
        "outcomeState",
        "verificationRecoveryReconciled",
    ] {
        summary.as_object_mut().unwrap().remove(key);
    }
    summary["state"] = "finish_ready".into();
    summary["updatedAt"] = time.into();
    summary["lifecycleFacts"]["finish"] = serde_json::json!({
        "eventType": "work_item_finished", "occurredAt": time, "recordedAt": time,
        "actorProvenance": "unknown", "runtimeDigest": evidence["runtimeDigest"], "runtimeVersion": evidence["runtimeVersion"]
    });
    let report_summary = summary.clone();
    if retry {
        for key in [
            "recoveryRetryPending",
            "recoveryRetryDecisionPath",
            "recoveryRetryDecisionDigest",
            "recoveryRetryContractDigest",
        ] {
            summary.as_object_mut().unwrap().remove(key);
        }
    }
    if super::verification_evidence_state(isolated, &contract, &snapshot, false, None)?
        != super::EvidenceState::Complete
    {
        return Err(post_merge_sync_error(
            root,
            "finish verification is not a complete historical receipt",
        ));
    }
    let report = super::task_outcome_report(super::TaskOutcomeReportInput {
        root: isolated,
        contract_path: &contract_path,
        contract: &contract,
        summary: Some(&report_summary),
        snapshot_digest: Some(super::snapshot_digest(&snapshot)?),
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        summary_text: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.",
        unknowns: &["user_visible_benefit_not_declared".into()],
        evidence_ref: &evidence_path,
        failed_gate_override: None,
        recovery_condition_override: None,
        historical: false,
        usage_cutoff: Some(time),
        closed_usage_validation: None,
    })?;
    let report_bytes = serde_json::to_vec_pretty(
        &serde_json::to_value(&report).map_err(|e| post_merge_sync_error(root, e.to_string()))?,
    )
    .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    let markdown = super::task_outcome_markdown(&report).into_bytes();
    let actual_report_bytes = git_blob_bytes(root, finish, &format!("{target}.task-report.json"))?;
    if actual_report_bytes != report_bytes {
        return Err(super::task_outcome_projection_mismatch(
            &root.join(format!("{target}.task-report.json")),
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            &report_bytes,
            &actual_report_bytes,
        ));
    }
    let actual_markdown = git_blob_bytes(root, finish, &format!("{target}.task-report.md"))?;
    let projection_binding = if observed["taskOutcomeProjectionPolicy"].is_null() {
        if !observed["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null() {
            return Err(post_merge_sync_error(
                root,
                "Task Outcome finish binding exists but its predecessor projection policy is missing or downgraded",
            ));
        }
        None
    } else {
        let policy: cockpit_protocol::TaskOutcomeProjectionPolicy = serde_json::from_value(
            observed["taskOutcomeProjectionPolicy"].clone(),
        )
        .map_err(|error| {
            post_merge_sync_error(
                root,
                format!("Task Outcome projection policy is invalid: {error}"),
            )
        })?;
        let source_digest =
            serde_json::from_value::<Digest>(evidence["repositorySnapshotDigest"].clone())
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
        super::validate_task_outcome_projection_policy(
            &policy,
            &contract.repository_id,
            id,
            &super::contract_digest(&contract_path)?,
            &source_digest,
        )
        .map_err(|message| post_merge_sync_error(root, message))?;
        if policy.producer_runtime_version
            != evidence["runtimeVersion"].as_str().unwrap_or_default()
            || serde_json::from_value::<Digest>(evidence["runtimeDigest"].clone()).ok()
                != Some(policy.producer_runtime_digest.clone())
        {
            return Err(post_merge_sync_error(
                root,
                "Task Outcome projection policy producer Runtime differs from fixed verification evidence",
            ));
        }
        let expected_binding = cockpit_protocol::TaskOutcomeProjectionFinishBinding {
            schema_version: 1,
            projection_policy_digest: cockpit_protocol::digest_json(&policy)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?,
            task_report_json_digest: Digest::sha256_bytes(&report_bytes),
            task_report_markdown_digest: Digest::sha256_bytes(&markdown),
        };
        let observed_binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding =
            serde_json::from_value(
                observed["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("Task Outcome finish binding is missing or invalid: {error}"),
                )
            })?;
        if observed_binding != expected_binding
            || Digest::sha256_bytes(&actual_report_bytes)
                != expected_binding.task_report_json_digest
            || Digest::sha256_bytes(&actual_markdown)
                != expected_binding.task_report_markdown_digest
        {
            return Err(post_merge_sync_error(
                root,
                "Task Outcome policy/finish binding does not match canonical report digests",
            ));
        }
        Some(expected_binding)
    };
    if projection_binding.is_some() {
        if actual_markdown != markdown {
            return Err(super::task_outcome_projection_mismatch(
                &root.join(format!("{target}.task-report.md")),
                "Markdown",
                "ai-cockpit.task-outcome-markdown/v2",
                &markdown,
                &actual_markdown,
            ));
        }
    } else {
        let fixed_runtime_version = evidence["runtimeVersion"].as_str().ok_or_else(|| {
            post_merge_sync_error(
                root,
                "fixed historical verification Runtime version is missing",
            )
        })?;
        let legacy_markdown =
            super::task_outcome_markdown_legacy_for_runtime(&report, fixed_runtime_version)
                .map_err(|message| post_merge_sync_error(root, message))?
                .into_bytes();
        if actual_markdown != legacy_markdown {
            return Err(super::task_outcome_projection_mismatch(
                &root.join(format!("{target}.task-report.md")),
                "Markdown",
                "ai-cockpit.task-outcome-markdown/v1",
                &legacy_markdown,
                &actual_markdown,
            ));
        }
    }
    if let Some(binding) = &projection_binding {
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"] =
            serde_json::to_value(binding)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
    } else if let Some(facts) = summary["lifecycleFacts"].as_object_mut() {
        facts.remove("taskOutcomeProjectionFinishBinding");
    }
    reconcile_finish_process_cleanup(root, id, finish, &mut summary, &observed)?;
    let mut expected_summary = serde_json::to_vec_pretty(&summary)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    if combined {
        expected_summary =
            super::normalized_archive_artifact_bytes("summary.json", &expected_summary, id)?;
    }
    if expected_summary != git_blob_bytes(root, finish, &format!("{target}.summary.json"))? {
        let expected: serde_json::Value = serde_json::from_slice(&expected_summary)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        let differences = expected
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| observed.get(*k) != expected.get(*k))
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        return Err(post_merge_sync_error(
            root,
            format!(
                "Summary contains changes outside the Runtime finish projection: {differences}"
            ),
        ));
    }
    let outcome = OutcomeV2 {
        schema_version: 2, repository_id: contract.repository_id.clone(), work_item_id: id.into(), state: OutcomeState::Verified,
        decision_state: Some(DecisionState::Green), summary: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.".into(),
        acceptance_results: contract.acceptance_criteria.clone(), unknowns: vec!["user_visible_benefit_not_declared".into()], evidence_refs: vec![evidence_path.clone()],
        human_benefit_report: HumanBenefitReport { state: OutcomeState::Unknown, user_visible_changes: vec![], affected_users: vec![], unknowns: vec!["user_visible_benefit_not_declared".into()], evidence_refs: vec![evidence_path.clone()] },
        task_outcome_report: Some(report.clone()), failed_gate: None, recovery_condition: None, recovery_decision: None, historical_status: None, governance_reasons: vec![], finalization: None,
    };
    let mut value =
        serde_json::to_value(outcome).map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    value["protocolVersion"] = 1.into();
    value["state"] = "finish_ready".into();
    value["createdAt"] = time.into();
    value["verification"] =
        serde_json::json!({"status": "verified", "required": true, "evidencePath": evidence_path});
    value["evidenceDigest"] = cockpit_protocol::digest_json(&evidence)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?
        .to_string()
        .into();
    value["taskReportDigest"] = Digest::sha256_bytes(&report_bytes).to_string().into();
    value["taskReportMarkdownDigest"] = projection_binding
        .as_ref()
        .map(|binding| binding.task_report_markdown_digest.clone())
        .unwrap_or_else(|| Digest::sha256_bytes(&actual_markdown))
        .to_string()
        .into();
    let mut outcome_bytes = serde_json::to_vec_pretty(&value)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    if combined {
        outcome_bytes =
            super::normalized_archive_artifact_bytes("outcome.json", &outcome_bytes, id)?;
        if projection_binding.is_some() {
            let mut archived_outcome: serde_json::Value = serde_json::from_slice(&outcome_bytes)
                .map_err(|error| {
                    post_merge_sync_error(
                        root,
                        format!("normalized cutoff-bound Outcome is invalid: {error}"),
                    )
                })?;
            archived_outcome["taskOutcomeReport"] = serde_json::to_value(&report)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
            outcome_bytes = serde_json::to_vec_pretty(&archived_outcome)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
        }
    }
    if outcome_bytes != git_blob_bytes(root, finish, &format!("{target}.outcome.json"))? {
        return Err(post_merge_sync_error(
            root,
            "Outcome differs from the canonical finish/archive projection",
        ));
    }
    let event_path = isolated.join(format!("{active}.events.jsonl"));
    let old_events = super::read_governance_bytes(&event_path).unwrap_or_default();
    let count = old_events
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .count();
    let actual_events = git_blob_bytes(root, finish, &format!("{target}.events.jsonl"))?;
    let first_new = actual_events
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .nth(count)
        .ok_or_else(|| post_merge_sync_error(root, "completion event is missing"))?;
    let first: serde_json::Value = serde_json::from_slice(first_new)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    let event_time = first["timestamp"]
        .as_str()
        .ok_or_else(|| post_merge_sync_error(root, "completion event time is missing"))?;
    let parsed_event = chrono::DateTime::parse_from_rfc3339(event_time)
        .map_err(|_| post_merge_sync_error(root, "completion event time is invalid"))?;
    if parsed_event.timestamp() < parsed_time.timestamp() || parsed_event > archive_time {
        return Err(post_merge_sync_error(
            root,
            "completion event is outside lifecycle time bounds",
        ));
    }
    super::append_task_outcome_events_at_with_binding(
        isolated,
        &contract,
        &report,
        replace,
        event_time,
        projection_binding.clone(),
    )?;
    let mut expected_events =
        super::read_governance_bytes(&event_path).map_err(|source| ObserverError::Read {
            path: event_path,
            source,
        })?;
    if combined {
        expected_events =
            super::normalized_archive_artifact_bytes("events.jsonl", &expected_events, id)?;
    }
    if expected_events != actual_events {
        return Err(post_merge_sync_error(
            root,
            "event stream differs from the canonical finish/archive projection",
        ));
    }
    Ok(())
}

fn reconcile_finish_process_cleanup(
    root: &Path,
    id: &str,
    finish: &str,
    expected: &mut serde_json::Value,
    observed: &serde_json::Value,
) -> Result<(), ObserverError> {
    let old = expected.get("processCleanup");
    let new = observed.get("processCleanup");
    if old == new {
        return Ok(());
    }
    let invalid = || {
        post_merge_sync_error(
            root,
            "finish process Summary is not bound to immutable execution facts",
        )
    };
    let Some(new) = new else {
        return Err(invalid());
    };
    let Some(object) = new.as_object() else {
        return Err(invalid());
    };
    if object.len() != 2 || new["schemaVersion"] != 1 {
        return Err(invalid());
    }
    let Some(entries) = new["entries"].as_array() else {
        return Err(invalid());
    };
    let empty = Vec::new();
    let previous = if let Some(old) = old {
        if old["schemaVersion"] != 1 || old.as_object().is_none_or(|object| object.len() != 2) {
            return Err(invalid());
        }
        old["entries"].as_array().ok_or_else(invalid)?
    } else {
        &empty
    };
    if entries.len() <= previous.len() || entries[..previous.len()] != previous[..] {
        return Err(invalid());
    }
    let prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", finish]).ok_or_else(invalid)?;
    let mut checkpoints = Vec::new();
    for path in paths.lines().filter(|path| path.starts_with(&prefix)) {
        let checkpoint = git_json(root, finish, path)?;
        if checkpoint["kind"] != "verification_execution_checkpoint"
            || checkpoint["state"] != "node_execution_completed"
        {
            continue;
        }
        let Some(suffix) = path
            .strip_prefix(&prefix)
            .and_then(|value| value.strip_suffix(".json"))
        else {
            return Err(invalid());
        };
        let mut unsigned = checkpoint.clone();
        unsigned
            .as_object_mut()
            .ok_or_else(invalid)?
            .remove("checkpointId");
        let digest = cockpit_protocol::digest_json(&unsigned)
            .map_err(|_| invalid())?
            .to_string();
        if checkpoint["checkpointId"] != digest
            || digest.strip_prefix("sha256:") != Some(suffix)
            || checkpoint["workItemId"] != id
            || checkpoint["receipt"]["executionRecords"] != checkpoint["executionRecords"]
        {
            return Err(invalid());
        }
        checkpoints.push(checkpoint);
    }
    let mut seen = BTreeSet::new();
    for entry in previous {
        let (Some(execution_id), Some(node_id)) =
            (entry["executionId"].as_str(), entry["nodeId"].as_str())
        else {
            return Err(invalid());
        };
        if !seen.insert((execution_id, node_id)) {
            return Err(invalid());
        }
    }
    for entry in &entries[previous.len()..] {
        let Some(fields) = entry.as_object() else {
            return Err(invalid());
        };
        let (Some(execution_id), Some(node_id), Some(pid)) = (
            entry["executionId"].as_str(),
            entry["nodeId"].as_str(),
            entry["processId"].as_u64(),
        ) else {
            return Err(invalid());
        };
        if fields.len() != 13
            || pid == 0
            || pid > u32::MAX as u64
            || !seen.insert((execution_id, node_id))
            || entry["identityStrength"] != "numeric_pid_only"
            || !entry["platformIdentity"].is_null()
            || !matches!(
                entry["platform"].as_str(),
                Some("linux" | "macos" | "windows")
            )
        {
            return Err(invalid());
        }
        let (Some(started), Some(observed_at)) = (
            entry["startedAt"]
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok()),
            entry["observedAt"]
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok()),
        ) else {
            return Err(invalid());
        };
        if observed_at < started {
            return Err(invalid());
        }
        let matching = checkpoints
            .iter()
            .filter(|checkpoint| {
                checkpoint["executionId"] == execution_id
                    && checkpoint["runtimeDigest"] == entry["runtimeDigest"]
                    && checkpoint["commands"][0]["nodeId"] == node_id
            })
            .collect::<Vec<_>>();
        if matching.len() != 1 {
            return Err(invalid());
        }
        let records = matching[0]["executionRecords"]
            .as_array()
            .ok_or_else(invalid)?;
        let matching_records = records
            .iter()
            .filter(|record| record["nodeId"] == node_id && record["spawned"] == true)
            .collect::<Vec<_>>();
        if matching_records.len() != 1 {
            return Err(invalid());
        }
        let record = matching_records[0];
        let reaped = record["timedOut"] == false
            && (!record["exitCode"].is_null() || !record["terminationSignal"].is_null());
        if entry["state"]
            != if reaped {
                "direct_child_reaped"
            } else {
                "unknown"
            }
            || entry["directChildReaped"] != reaped
            || entry["unmanagedDescendantsUnproved"]
                != record["unmanagedDescendantsUnproved"]
                    .as_bool()
                    .unwrap_or(false)
            || entry["cleanupUncertainty"] != record["cleanupUncertainty"]
        {
            return Err(invalid());
        }
    }
    expected["processCleanup"] = new.clone();
    Ok(())
}

pub(crate) fn validate_post_merge_sync_repository_records(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
) -> Result<(), ObserverError> {
    if !receipt.is_post_merge_sync() {
        return Ok(());
    }
    let sync = receipt.post_merge_sync.as_ref().ok_or_else(|| {
        post_merge_sync_error(
            root,
            "schema-v2 finalization is missing postMergeSync evidence",
        )
    })?;
    if matches!(
        receipt.schema_version,
        cockpit_protocol::RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION
            | cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
    ) {
        validate_post_merge_layout_stages(root, &receipt.work_item_id, sync)?;
    } else {
        validate_post_merge_sync_commit_stages(root, &receipt.work_item_id, sync)?;
    }
    validate_post_merge_sync_delegated_evidence(root, receipt, sync)
}

fn validate_post_merge_sync_repository_evidence(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
) -> Result<(), ObserverError> {
    validate_post_merge_sync_repository_records(root, receipt)?;
    if receipt.is_post_merge_sync()
        && let Some(sync) = receipt.post_merge_sync.as_ref()
    {
        validate_post_merge_sync_local_state(root, receipt, sync)?;
    }
    Ok(())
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
    if receipt.is_post_merge_sync()
        && (sequence != 1 || receipt.result.disposition != ResourceFinalizationDisposition::Deleted)
    {
        return Err(finalization_observation_error(
            path.clone(),
            FinalizationErrorCode::CleanupPending,
            ObserverError::State {
                path: path.clone(),
                message: "schema-v2 finalization verification requires the sequence-1 Deleted transition after its Retained root".into(),
            },
        ));
    }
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
    validate_post_merge_sync_repository_evidence(&root, &receipt).map_err(|error| {
        finalization_observation_error(path.clone(), FinalizationErrorCode::IdentityMismatch, error)
    })?;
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OrdinaryCleanupBinding {
    schema_version: u32,
    repository_id: String,
    work_item_id: String,
    contract_digest: Digest,
    archive_manifest_digest: Digest,
    branch: String,
    branch_ref: String,
    head_revision: String,
    worktree_path: String,
    worktree_git_dir: String,
    worktree_id: Digest,
    runtime_version: String,
    runtime_digest: Digest,
    captured_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrdinaryCleanupObservation {
    pub branch: String,
    pub worktree: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrdinaryCleanupResult {
    pub state: String,
    #[serde(default)]
    pub failure_codes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrdinaryCleanupReceipt {
    pub schema_version: u32,
    pub operation_id: String,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub binding_digest: Digest,
    pub branch_ref: String,
    pub head_revision: String,
    pub worktree_id: Digest,
    pub sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor_receipt_digest: Option<Digest>,
    pub runtime_version: String,
    pub runtime_digest: Digest,
    pub observed_at: String,
    pub observation: OrdinaryCleanupObservation,
    pub result: OrdinaryCleanupResult,
}

pub(crate) struct ValidatedOrdinaryCleanupReceipt {
    pub(crate) receipt: OrdinaryCleanupReceipt,
    pub(crate) digest: Digest,
}

#[derive(Default)]
pub(crate) struct GitWorktreeRecord {
    pub(crate) path: Option<PathBuf>,
    pub(crate) head: Option<String>,
    pub(crate) branch_ref: Option<String>,
}

fn git_bytes(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

pub(crate) fn git_worktree_records(root: &Path) -> Result<Vec<GitWorktreeRecord>, ObserverError> {
    let output = git_text(root, &["worktree", "list", "--porcelain"]).ok_or_else(|| {
        ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot prove an exact worktree: `git worktree list --porcelain` failed"
                .into(),
        }
    })?;
    let mut records = Vec::new();
    for block in output
        .split("\n\n")
        .filter(|block| !block.trim().is_empty())
    {
        let mut record = GitWorktreeRecord::default();
        for line in block.lines() {
            if let Some(value) = line.strip_prefix("worktree ") {
                record.path = Some(PathBuf::from(value));
            } else if let Some(value) = line.strip_prefix("HEAD ") {
                record.head = Some(value.into());
            } else if let Some(value) = line.strip_prefix("branch ") {
                record.branch_ref = Some(value.into());
            }
        }
        records.push(record);
    }
    Ok(records)
}

fn ordinary_worktree_id(repository_id: &str, worktree_path: &str, git_dir: &str) -> Digest {
    Digest::sha256_bytes(
        format!("ordinary-worktree-v1\0{repository_id}\0{worktree_path}\0{git_dir}").as_bytes(),
    )
}

fn archive_bytes_are_at_head(
    root: &Path,
    work_item_id: &str,
    artifact: &str,
) -> Result<(), ObserverError> {
    let relative = format!(".ai/work-items/archive/{work_item_id}.{artifact}.json");
    let path = root.join(&relative);
    let expected = super::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    let spec = format!("HEAD:{relative}");
    let Some(actual) = git_bytes(root, &["show", &spec]) else {
        return Err(ObserverError::State {
            path,
            message: format!(
                "ordinary close cannot prove an exact archived {artifact} at current HEAD"
            ),
        });
    };
    if actual != expected {
        return Err(ObserverError::State {
            path,
            message: format!(
                "ordinary close cannot prove exact archived {artifact} bytes at current HEAD"
            ),
        });
    }
    Ok(())
}

pub(crate) fn capture_ordinary_cleanup_binding(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
    contract_path: &Path,
    archive_manifest_path: &Path,
    runtime: &RuntimeContext,
) -> Result<OrdinaryCleanupBinding, ObserverError> {
    archive_bytes_are_at_head(root, work_item_id, "contract")?;
    archive_bytes_are_at_head(root, work_item_id, "archive")?;

    let canonical_root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let readiness = repository_readiness(&canonical_root)?;
    let layout = discover_worktree_layout(&canonical_root)?;
    let current_is_primary = layout.primary == canonical_root;
    if (current_is_primary && readiness.reserves_primary_checkout(layout.paths.len()))
        || (!current_is_primary && readiness.current_branch_is_local_primary_base())
    {
        let discovered_default = readiness
            .default_branch
            .as_deref()
            .map(|branch| format!("discovered default branch {branch}"))
            .unwrap_or_else(|| "the primary repository worktree".into());
        return Err(ObserverError::State {
            path: canonical_root,
            message: format!(
                "ordinary close requires a dedicated linked worktree on a non-default branch; current checkout is {discovered_default}; switch to the Work Item worktree before close"
            ),
        });
    }
    let records = git_worktree_records(root)?;
    let matching = records
        .into_iter()
        .filter_map(|record| {
            let path = record.path.clone()?;
            let canonical = fs::canonicalize(&path).ok()?;
            (canonical == canonical_root).then_some(record)
        })
        .collect::<Vec<_>>();
    if matching.len() != 1 {
        return Err(ObserverError::State {
            path: canonical_root,
            message: format!(
                "ordinary close requires exactly one associated worktree record for the repository root; found {}",
                matching.len()
            ),
        });
    }
    let record = &matching[0];
    let branch_ref = record
        .branch_ref
        .as_deref()
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot bind cleanup from a detached worktree".into(),
        })?;
    let branch = branch_ref
        .strip_prefix("refs/heads/")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: format!(
                "ordinary close requires an exact local branch ref, found {branch_ref}"
            ),
        })?;
    let symbolic_ref = git_text(root, &["symbolic-ref", "--quiet", "HEAD"]).ok_or_else(|| {
        ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot prove the current symbolic branch ref".into(),
        }
    })?;
    if symbolic_ref != branch_ref {
        return Err(ObserverError::State {
            path: root.into(),
            message: format!(
                "ordinary close branch identity mismatch: worktree records {branch_ref}, HEAD records {symbolic_ref}"
            ),
        });
    }
    let head_revision =
        git_text(root, &["rev-parse", "--verify", "HEAD^{commit}"]).ok_or_else(|| {
            ObserverError::State {
                path: root.into(),
                message: "ordinary close cannot prove an exact current HEAD commit".into(),
            }
        })?;
    if !valid_git_object_id(&head_revision)
        || record.head.as_deref() != Some(head_revision.as_str())
    {
        return Err(ObserverError::State {
            path: root.into(),
            message: "ordinary close worktree HEAD does not match the exact current HEAD commit"
                .into(),
        });
    }
    let git_dir = git_text(root, &["rev-parse", "--absolute-git-dir"])
        .map(PathBuf::from)
        .and_then(|path| fs::canonicalize(path).ok())
        .ok_or_else(|| ObserverError::State {
            path: root.into(),
            message: "ordinary close cannot prove a stable exact worktree Git directory".into(),
        })?;
    let worktree_path = canonical_root.display().to_string();
    let worktree_git_dir = git_dir.display().to_string();
    Ok(OrdinaryCleanupBinding {
        schema_version: 1,
        repository_id: contract.repository_id.clone(),
        work_item_id: work_item_id.into(),
        contract_digest: contract_digest(contract_path)?,
        archive_manifest_digest: Digest::sha256_bytes(
            &super::read_governance_bytes(archive_manifest_path).map_err(|source| {
                ObserverError::Read {
                    path: archive_manifest_path.into(),
                    source,
                }
            })?,
        ),
        branch: branch.into(),
        branch_ref: branch_ref.into(),
        head_revision,
        worktree_id: ordinary_worktree_id(
            &contract.repository_id,
            &worktree_path,
            &worktree_git_dir,
        ),
        worktree_path,
        worktree_git_dir,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        captured_at: now(),
    })
}

pub(crate) fn ordinary_cleanup_binding_from_decision(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
    decision: &serde_json::Value,
) -> Result<Option<OrdinaryCleanupBinding>, ObserverError> {
    let binding_value = decision.get("ordinaryCleanupBinding");
    let digest_value = decision
        .get("ordinaryCleanupBindingDigest")
        .and_then(serde_json::Value::as_str);
    if binding_value.is_none() && digest_value.is_none() {
        return Ok(None);
    }
    let binding_value = binding_value.ok_or_else(|| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: "ordinary cleanup binding digest exists without its binding".into(),
    })?;
    let expected_digest = digest_value.ok_or_else(|| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: "ordinary cleanup binding is missing its digest".into(),
    })?;
    let actual_digest = cockpit_protocol::digest_json(binding_value)
        .map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?
        .to_string();
    if actual_digest != expected_digest {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "ordinary cleanup binding digest mismatch".into(),
        });
    }
    let binding: OrdinaryCleanupBinding =
        serde_json::from_value(binding_value.clone()).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: format!("ordinary cleanup binding is invalid: {error}"),
        })?;
    if binding.schema_version != 1
        || binding.repository_id != repository_id
        || binding.work_item_id != work_item_id
        || binding.branch_ref != format!("refs/heads/{}", binding.branch)
        || !valid_git_object_id(&binding.head_revision)
        || !Path::new(&binding.worktree_path).is_absolute()
        || !Path::new(&binding.worktree_git_dir).is_absolute()
        || Path::new(&binding.worktree_path)
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        || Path::new(&binding.worktree_git_dir)
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "ordinary cleanup binding identity fields are invalid".into(),
        });
    }
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let manifest_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.archive.json"));
    if binding.contract_digest != contract_digest(&contract_path)?
        || binding.archive_manifest_digest
            != Digest::sha256_bytes(&super::read_governance_bytes(&manifest_path).map_err(
                |source| ObserverError::Read {
                    path: manifest_path.clone(),
                    source,
                },
            )?)
    {
        return Err(ObserverError::State {
            path: contract_path,
            message: "ordinary cleanup binding does not match the immutable archive".into(),
        });
    }
    if binding.worktree_id
        != ordinary_worktree_id(
            repository_id,
            &binding.worktree_path,
            &binding.worktree_git_dir,
        )
    {
        return Err(ObserverError::State {
            path: root.join(".ai/decisions"),
            message: "ordinary cleanup binding worktree identity digest mismatch".into(),
        });
    }
    let common_dir = git_text(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .map(PathBuf::from)
    .and_then(|path| fs::canonicalize(path).ok())
    .ok_or_else(|| ObserverError::State {
        path: root.into(),
        message: "cannot prove the repository common Git directory".into(),
    })?;
    let bound_git_dir = Path::new(&binding.worktree_git_dir);
    if bound_git_dir != common_dir && !bound_git_dir.starts_with(common_dir.join("worktrees")) {
        return Err(ObserverError::State {
            path: bound_git_dir.into(),
            message:
                "ordinary cleanup binding points outside this repository's worktree identities"
                    .into(),
        });
    }
    Ok(Some(binding))
}

pub(crate) fn ordinary_cleanup_receipt_head(
    root: &Path,
    work_item_id: &str,
    binding: &OrdinaryCleanupBinding,
    binding_digest: &Digest,
) -> Result<Option<ValidatedOrdinaryCleanupReceipt>, ObserverError> {
    let decisions = root.join(".ai/decisions");
    let prefix = format!("{work_item_id}.cleanup.");
    let mut receipts = Vec::new();
    for entry in
        super::legacy_closeout_source::read_query_directory(&decisions).map_err(|source| {
            ObserverError::Read {
                path: decisions.clone(),
                source,
            }
        })?
    {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: decisions.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) {
            continue;
        }
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(ObserverError::State {
                path,
                message: "ordinary cleanup receipt must be a regular non-symlink file".into(),
            });
        }
        let suffix = name
            .strip_prefix(&prefix)
            .and_then(|value| value.strip_suffix(".json"))
            .ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "ordinary cleanup receipt filename is malformed".into(),
            })?;
        let (sequence_text, digest_text) =
            suffix.split_once('.').ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "ordinary cleanup receipt filename is missing sequence or digest".into(),
            })?;
        let filename_sequence = sequence_text
            .parse::<u64>()
            .map_err(|_| ObserverError::State {
                path: path.clone(),
                message: "ordinary cleanup receipt filename sequence is invalid".into(),
            })?;
        let value = read_json(&path)?;
        let receipt: OrdinaryCleanupReceipt =
            serde_json::from_value(value.clone()).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: format!("ordinary cleanup receipt is invalid: {error}"),
            })?;
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: error.to_string(),
            })?;
        let expected_filename_digest = digest
            .to_string()
            .strip_prefix("sha256:")
            .unwrap_or_default()
            .to_owned();
        if filename_sequence != receipt.sequence || digest_text != expected_filename_digest {
            return Err(ObserverError::State {
                path,
                message: "ordinary cleanup receipt filename does not match its content".into(),
            });
        }
        if receipt.schema_version != 1
            || receipt.repository_id != binding.repository_id
            || receipt.work_item_id != work_item_id
            || receipt.contract_digest != binding.contract_digest
            || &receipt.binding_digest != binding_digest
            || receipt.branch_ref != binding.branch_ref
            || receipt.head_revision != binding.head_revision
            || receipt.worktree_id != binding.worktree_id
            || !matches!(receipt.result.state.as_str(), "failed" | "verified")
        {
            return Err(ObserverError::State {
                path,
                message: "ordinary cleanup receipt identity or state is invalid".into(),
            });
        }
        receipts.push(ValidatedOrdinaryCleanupReceipt { receipt, digest });
    }
    receipts.sort_by_key(|item| item.receipt.sequence);
    let mut predecessor = None;
    for (index, item) in receipts.iter().enumerate() {
        let expected_sequence = index as u64 + 1;
        if item.receipt.sequence != expected_sequence
            || item.receipt.predecessor_receipt_digest != predecessor
        {
            return Err(ObserverError::State {
                path: decisions.clone(),
                message: "ordinary cleanup receipt chain is not contiguous and append-only".into(),
            });
        }
        predecessor = Some(item.digest.clone());
    }
    Ok(receipts.pop())
}

fn observe_bound_ordinary_resources(
    root: &Path,
    binding: &OrdinaryCleanupBinding,
) -> Result<OrdinaryCleanupObservation, ObserverError> {
    let branch_output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "for-each-ref",
            "--format=%(objectname)",
            &binding.branch_ref,
        ])
        .output()
        .map_err(|source| ObserverError::State {
            path: root.into(),
            message: format!("cannot observe exact local branch ref: {source}"),
        })?;
    let branch = if branch_output.status.success() {
        let target = String::from_utf8(branch_output.stdout)
            .map_err(|error| ObserverError::State {
                path: root.into(),
                message: format!("local branch observation is not UTF-8: {error}"),
            })?
            .trim()
            .to_owned();
        if target.is_empty() {
            "removed"
        } else if target == binding.head_revision {
            "present"
        } else {
            "identity_conflict"
        }
    } else {
        return Err(ObserverError::State {
            path: root.into(),
            message: format!(
                "cannot distinguish an absent local branch from Git observation failure: {}",
                String::from_utf8_lossy(&branch_output.stderr).trim()
            ),
        });
    };

    let mut associated = Vec::new();
    let mut observation_unknown = false;
    for record in git_worktree_records(root)? {
        let Some(path) = record.path.as_ref() else {
            observation_unknown = true;
            continue;
        };
        let canonical_path = match fs::canonicalize(path) {
            Ok(path) => Some(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => {
                observation_unknown = true;
                None
            }
        };
        let canonical_git_dir = if canonical_path.is_some() {
            match git_text(path, &["rev-parse", "--absolute-git-dir"]) {
                Some(git_dir) => match fs::canonicalize(git_dir) {
                    Ok(path) => Some(path),
                    Err(_) => {
                        observation_unknown = true;
                        None
                    }
                },
                None => {
                    observation_unknown = true;
                    None
                }
            }
        } else {
            None
        };
        if canonical_path
            .as_ref()
            .is_some_and(|path| path == Path::new(&binding.worktree_path))
            || canonical_git_dir
                .as_ref()
                .is_some_and(|path| path == Path::new(&binding.worktree_git_dir))
        {
            associated.push((record, canonical_path, canonical_git_dir));
        }
    }
    let worktree = if associated.len() > 1 {
        "identity_conflict"
    } else if let Some((record, path, git_dir)) = associated.first() {
        if path.as_deref() == Some(Path::new(&binding.worktree_path))
            && git_dir.as_deref() == Some(Path::new(&binding.worktree_git_dir))
            && record.branch_ref.as_deref() == Some(binding.branch_ref.as_str())
            && record.head.as_deref() == Some(binding.head_revision.as_str())
        {
            "present"
        } else if observation_unknown {
            "unknown"
        } else {
            "identity_conflict"
        }
    } else {
        let worktree_path = match fs::symlink_metadata(&binding.worktree_path) {
            Ok(_) => Some(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        };
        let worktree_git_dir = match fs::symlink_metadata(&binding.worktree_git_dir) {
            Ok(_) => Some(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        };
        if worktree_path == Some(true) || worktree_git_dir == Some(true) {
            "identity_conflict"
        } else if worktree_path.is_none() || worktree_git_dir.is_none() || observation_unknown {
            "unknown"
        } else {
            "removed"
        }
    };
    Ok(OrdinaryCleanupObservation {
        branch: branch.into(),
        worktree: worktree.into(),
    })
}

pub fn record_ordinary_cleanup_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    record_ordinary_cleanup_with_caller(root, work_item_id, runtime, None)
}

pub fn record_ordinary_cleanup_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<OrdinaryCleanupReceipt, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = acquire_lifecycle_lock(&root, work_item_id)?;
    super::task_authorization::require_task_caller(
        &root,
        work_item_id,
        "cleanup_auxiliary_resources",
        runtime,
        caller,
    )?;
    let contract_path = root
        .join(".ai/work-items/archive")
        .join(format!("{work_item_id}.contract.json"));
    let contract = read_contract(&contract_path)?;
    if effective_resource_context(&root, work_item_id, &contract)?.is_some() {
        return Err(ObserverError::State {
            path: contract_path,
            message: "ordinary post-close cleanup is not available for provider-bound Work Items"
                .into(),
        });
    }
    let close_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let decision = read_json(&close_path)?;
    let binding = ordinary_cleanup_binding_from_decision(
        &root,
        work_item_id,
        &contract.repository_id,
        &decision,
    )?
    .ok_or_else(|| ObserverError::State {
        path: close_path.clone(),
        message: "historical close lacks a Runtime-owned ordinary cleanup binding; cleanup is unsupported"
            .into(),
    })?;
    if !close_decision_is_valid_for_status(&root, work_item_id, &contract.repository_id) {
        return Err(ObserverError::State {
            path: close_path,
            message: "ordinary cleanup requires a valid closed decision".into(),
        });
    }
    let binding_value = serde_json::to_value(&binding).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let binding_digest =
        cockpit_protocol::digest_json(&binding_value).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: error.to_string(),
        })?;
    let predecessor =
        ordinary_cleanup_receipt_head(&root, work_item_id, &binding, &binding_digest)?;
    let observation = observe_bound_ordinary_resources(&root, &binding)?;
    let mut failure_codes = Vec::new();
    if observation.branch != "removed" {
        failure_codes.push(format!("local_branch_{}", observation.branch));
    }
    if observation.worktree != "removed" {
        failure_codes.push(format!("worktree_{}", observation.worktree));
    }
    let state = if failure_codes.is_empty() {
        "verified"
    } else {
        "failed"
    };
    let sequence = predecessor
        .as_ref()
        .map_or(1, |head| head.receipt.sequence + 1);
    let observed_at = now();
    let operation_id = Digest::sha256_bytes(
        format!(
            "ordinary-cleanup-v1\0{}\0{work_item_id}\0{sequence}\0{observed_at}",
            binding.repository_id
        )
        .as_bytes(),
    )
    .to_string();
    let receipt = OrdinaryCleanupReceipt {
        schema_version: 1,
        operation_id,
        repository_id: binding.repository_id.clone(),
        work_item_id: work_item_id.into(),
        contract_digest: binding.contract_digest.clone(),
        binding_digest,
        branch_ref: binding.branch_ref.clone(),
        head_revision: binding.head_revision.clone(),
        worktree_id: binding.worktree_id.clone(),
        sequence,
        predecessor_receipt_digest: predecessor.map(|head| head.digest),
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        observed_at,
        observation,
        result: OrdinaryCleanupResult {
            state: state.into(),
            failure_codes,
        },
    };
    let value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let digest = cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let digest_text = digest.to_string();
    let digest_suffix = digest_text.strip_prefix("sha256:").unwrap_or(&digest_text);
    let path = root.join(".ai/decisions").join(format!(
        "{work_item_id}.cleanup.{sequence:06}.{digest_suffix}.json"
    ));
    if fs::symlink_metadata(&path).is_ok() {
        return Err(ObserverError::State {
            path,
            message: "ordinary cleanup receipt already exists".into(),
        });
    }
    atomic_json(&path, &value)?;
    Ok(receipt)
}

pub(crate) fn resource_cleanup_completion_state(
    root: &Path,
    work_item_id: &str,
    contract: &Contract,
    close_decision_valid: bool,
    runtime: &RuntimeContext,
) -> String {
    let resource_bound = match effective_resource_context(root, work_item_id, contract) {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(_) => return "unknown".into(),
    };
    if resource_bound {
        return match verify_resource_finalization_internal(root, work_item_id, Some(runtime)) {
            Ok(value) if matches!(value["disposition"].as_str(), Some("deleted" | "abandoned")) => {
                "verified".into()
            }
            Ok(_) => "pending".into(),
            Err(_) if resource_finalization_decision_path(root, work_item_id).exists() => {
                "failed".into()
            }
            Err(_) => "pending".into(),
        };
    }
    if !close_decision_valid {
        return "not_started".into();
    }
    let path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let Ok(decision) = read_json(&path) else {
        return "unknown".into();
    };
    match ordinary_cleanup_binding_from_decision(
        root,
        work_item_id,
        &contract.repository_id,
        &decision,
    ) {
        Ok(Some(binding)) => {
            let Ok(binding_value) = serde_json::to_value(&binding) else {
                return "unknown".into();
            };
            let Ok(binding_digest) = cockpit_protocol::digest_json(&binding_value) else {
                return "unknown".into();
            };
            match ordinary_cleanup_receipt_head(root, work_item_id, &binding, &binding_digest) {
                Ok(Some(head)) => head.receipt.result.state,
                Ok(None) => "pending".into(),
                Err(_) => "unknown".into(),
            }
        }
        Ok(None) => "unsupported".into(),
        Err(_) => "unknown".into(),
    }
}

#[cfg(test)]
mod post_merge_sync_tests {
    use super::{local_resources_deleted, validate_post_merge_sync_local_state};
    use crate::{
        RepositoryVerificationPolicy, RepositoryVerificationRequest,
        preflight_work_item_with_runtime, start_work_item_with_options,
    };
    use cockpit_core::Digest;
    use cockpit_protocol::{
        AssuranceLevel, DelegatedEvidence, DelegatedEvidenceObservationSelector, EvidenceValidity,
        PostMergeSyncEvidence, PostMergeSyncEvidenceObservationSelectors,
        PostMergeSyncRemoteBranchState, ResourceFinalizationBranchIdentity,
        ResourceFinalizationBranchState, ResourceFinalizationContext,
        ResourceFinalizationDisposition, ResourceFinalizationPullRequestIdentity,
        ResourceFinalizationPullRequestState, ResourceFinalizationReceipt,
        ResourceFinalizationResult, ResourceFinalizationState,
        ResourceFinalizationTransitionReceipt, ResourceFinalizationWorktreeIdentity,
        ResourceFinalizationWorktreeState, RuntimeContext,
    };
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .expect("git command starts");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .expect("git output is UTF-8")
            .trim()
            .to_owned()
    }

    #[test]
    fn exact_archive_delta_compares_the_two_selected_commits() {
        let directory = post_merge_history_fixture();
        let root = directory.path();
        git(root, &["config", "diff.renames", "true"]);

        let active = ".ai/work-items/active/WI-DELTA-FIXTURE";
        let archive = ".ai/work-items/archive/WI-DELTA-FIXTURE";
        for location in [active, archive] {
            std::fs::create_dir_all(root.join(location).parent().unwrap()).unwrap();
        }
        let records = [
            "contract.json",
            "summary.json",
            "events.jsonl",
            "outcome.json",
            "task-report.json",
            "task-report.md",
        ];
        for record in records {
            std::fs::write(root.join(format!("{active}.{record}")), record).unwrap();
        }
        let foreign_paths = ["product.txt", ".ai/cockpit.toml"];
        for path in foreign_paths {
            std::fs::write(root.join(path), "original\n").unwrap();
        }
        let source = commit(root, "finished source");

        let mut expected = vec![format!("A:{archive}.archive.json")];
        for record in records {
            let from = format!("{active}.{record}");
            let to = format!("{archive}.{record}");
            std::fs::rename(root.join(&from), root.join(&to)).unwrap();
            expected.push(format!("D:{from}"));
            expected.push(format!("A:{to}"));
        }
        std::fs::write(root.join(format!("{archive}.archive.json")), "{}\n").unwrap();
        let archive_commit = commit(root, "archive records");
        super::validate_stage_changes(root, &archive_commit, &expected)
            .expect("the archive itself has exactly the expected path changes");

        git(
            root,
            &["commit", "--allow-empty", "-qm", "same archive tree"],
        );
        let archive_tip = git(root, &["rev-parse", "HEAD"]);
        super::validate_commit_path_changes(root, &source, &archive_tip, &expected)
            .expect("the source-to-tip comparison accepts the exact archive delta");
        assert!(
            super::validate_stage_changes(root, &archive_tip, &expected).is_err(),
            "stage validation still compares only with the direct parent"
        );

        for path in foreign_paths {
            git(root, &["checkout", "-q", "--detach", &archive_tip]);
            std::fs::write(root.join(path), "changed\n").unwrap();
            let drifted = commit(root, "unrelated change");
            let error = super::validate_commit_path_changes(root, &source, &drifted, &expected)
                .expect_err("an extra path must be rejected");
            assert!(
                error
                    .to_string()
                    .contains("changed paths outside its exact approved set"),
                "{path}: {error}"
            );
        }
    }

    #[test]
    fn finish_parent_must_be_the_single_direct_predecessor() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let ancestor = git(root, &["rev-parse", "HEAD"]);
        let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
        let parent = commit_tree_with_parents(root, &tree, &[&ancestor], "finish predecessor");
        let finish = commit_tree_with_parents(root, &tree, &[&parent], "finish");
        let side = commit_tree_with_parents(root, &tree, &[&ancestor], "other branch");
        let merge = commit_tree_with_parents(root, &tree, &[&parent, &side], "two-parent finish");

        assert_eq!(
            super::single_parent(root, &finish).expect("read the finish parent"),
            parent
        );
        super::require_exact_parent_chain(root, &finish, &[&parent])
            .expect("the declared direct predecessor matches");
        let error = super::require_exact_parent_chain(root, &finish, &[&ancestor])
            .expect_err("an ancestor is not the direct predecessor");
        assert!(error.to_string().contains("unexpected parent list"));

        for revision in [&ancestor, &merge] {
            let error =
                super::single_parent(root, revision).expect_err("a finish must have one parent");
            assert!(
                error.to_string().contains("must have exactly one parent"),
                "{revision}: {error}"
            );
            let error = super::require_exact_parent_chain(root, revision, &[&parent])
                .expect_err("an exact one-parent match must reject the other parent counts");
            assert!(error.to_string().contains("unexpected parent list"));
        }
    }

    fn github_pull_request_origin_for_repository(
        identity: &ResourceFinalizationPullRequestIdentity,
    ) -> String {
        let (repository, number) =
            super::github_repository_from_pull_request_url(&identity.url).unwrap();
        format!("https://api.github.com/repos/{repository}/pulls/{number}")
    }

    fn github_pull_request_body_for_repository(
        identity: &ResourceFinalizationPullRequestIdentity,
        head_ref: &str,
    ) -> Vec<u8> {
        let (repository, _) =
            super::github_repository_from_pull_request_url(&identity.url).unwrap();
        serde_json::to_vec(&serde_json::json!({
            "number": identity.number,
            "html_url": identity.url,
            "state": "closed",
            "merged": true,
            "merge_commit_sha": identity.merge_commit,
            "head": {
                "ref": head_ref,
                "sha": identity.head_revision,
                "repo": {"full_name": repository}
            },
            "base": {
                "ref": identity.base_branch,
                "sha": identity.base_revision,
                "repo": {"full_name": repository}
            }
        }))
        .expect("GitHub pull request observation serializes")
    }

    fn commit_tree_with_parents(
        root: &Path,
        tree: &str,
        parents: &[&str],
        message: &str,
    ) -> String {
        let mut args = vec!["commit-tree", tree];
        for parent in parents {
            args.extend(["-p", parent]);
        }
        args.extend(["-m", message]);
        git(root, &args)
    }

    #[test]
    fn record_resource_finalization_accepts_tempdir_bound_initial_contract() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path().join("repository");
        let worktree_path = fixture.path().join("synthetic-resource-worktree");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["config", "user.name", "AI Cockpit Tests"]);
        git(&root, &["config", "user.email", "tests@example.invalid"]);
        git(&root, &["checkout", "-q", "-b", "main"]);
        std::fs::write(root.join("source.txt"), "synthetic repository\n").unwrap();
        git(&root, &["add", "source.txt"]);
        let head = commit(&root, "synthetic initial repository");

        let id = "WI-1080-resource-finalization-tempdir";
        let branch = "codex/wi1080-resource-finalization-tempdir";
        let pull_request = "https://github.com/example/ai-cockpit-fixture/pull/9001";
        let context = ResourceFinalizationContext {
            branch: branch.into(),
            worktree: worktree_path.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: pull_request.into(),
        };
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                branch,
                worktree_path.to_str().unwrap(),
                &head,
            ],
        );

        let repository_id = super::super::repository_id(&root).to_string();
        let contract = serde_json::json!({
            "protocolVersion": 1,
            "repositoryId": repository_id,
            "workItemId": id,
            "intent": "Exercise the public resource-finalization boundary with an isolated fixture.",
            "goal": "Bind a synthetic retained resource to a TempDir-owned initial Contract.",
            "scope": ["source.txt"],
            "outOfScope": [],
            "risk": "normal",
            "authority": "authorized",
            "acceptanceCriteria": ["The retained resource receipt matches the initial Contract."],
            "requiredEvidenceClasses": ["verification"],
            "baseRevision": head,
            "projectProfileDigest": Digest::sha256_bytes(b"synthetic project profile").to_string(),
            "repositorySnapshotDigest": Digest::sha256_bytes(b"synthetic repository snapshot").to_string(),
            "resourceContext": serde_json::to_value(&context).unwrap()
        });
        let contract: cockpit_protocol::Contract =
            serde_json::from_value(contract.clone()).expect("synthetic initial Contract parses");
        contract
            .validate()
            .expect("synthetic initial Contract is valid");
        let contract_bytes = serde_json::to_vec_pretty(&contract).unwrap();
        let contract_digest = Digest::sha256_bytes(&contract_bytes);

        let archive = root.join(".ai/work-items/archive");
        let active = root.join(".ai/work-items/active");
        std::fs::create_dir_all(&archive).unwrap();
        std::fs::create_dir_all(&active).unwrap();
        let contract_path = archive.join(format!("{id}.contract.json"));
        std::fs::write(&contract_path, &contract_bytes).unwrap();
        std::fs::write(active.join(format!("{id}.contract.json")), &contract_bytes).unwrap();
        let summary_bytes = serde_json::to_vec(&serde_json::json!({"workItemId": id})).unwrap();
        let outcome_bytes = serde_json::to_vec(&serde_json::json!({"workItemId": id})).unwrap();
        std::fs::write(archive.join(format!("{id}.summary.json")), &summary_bytes).unwrap();
        std::fs::write(archive.join(format!("{id}.outcome.json")), &outcome_bytes).unwrap();
        let manifest = serde_json::json!({
            "workItemId": id,
            "state": "archived",
            "files": {
                "contractDigest": contract_digest.to_string(),
                "summaryDigest": Digest::sha256_bytes(&summary_bytes).to_string(),
                "outcomeDigest": Digest::sha256_bytes(&outcome_bytes).to_string()
            }
        });
        std::fs::write(
            archive.join(format!("{id}.archive.json")),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        git(
            &root,
            &[
                "add",
                "--",
                &format!(".ai/work-items/archive/{id}.archive.json"),
                &format!(".ai/work-items/archive/{id}.contract.json"),
                &format!(".ai/work-items/archive/{id}.summary.json"),
                &format!(".ai/work-items/archive/{id}.outcome.json"),
            ],
        );
        git(
            &root,
            &[
                "commit",
                "--quiet",
                "-m",
                "record the synthetic archive introduction",
            ],
        );

        let runtime = RuntimeContext {
            runtime_version: "test-runtime".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"synthetic test runtime"),
        };
        let mut receipt = deleted_receipt(
            branch,
            &worktree_path,
            &worktree_path.join(".git"),
            &root.join(".git"),
        );
        receipt.schema_version = cockpit_protocol::RESOURCE_FINALIZATION_SCHEMA_VERSION;
        receipt.work_item_id = id.into();
        receipt.repository_id = repository_id;
        receipt.runtime_version = runtime.runtime_version.clone();
        receipt.runtime_digest = runtime.runtime_digest.clone();
        receipt.provider = "github".into();
        receipt.pull_request = ResourceFinalizationPullRequestIdentity {
            number: 9001,
            url: pull_request.into(),
            head_revision: head.clone(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            base_revision: head.clone(),
            merge_commit: Some(head.clone()),
        };
        receipt.branch = ResourceFinalizationBranchIdentity {
            name: branch.into(),
            remote: "origin".into(),
            head_revision: head.clone(),
        };
        receipt.worktree = ResourceFinalizationWorktreeIdentity {
            worktree_id: "synthetic-tempdir-worktree".into(),
            path: worktree_path.display().to_string(),
            branch: branch.into(),
            head_revision: head,
        };
        receipt.before = ResourceFinalizationState {
            pull_request: ResourceFinalizationPullRequestState::Merged,
            branch: ResourceFinalizationBranchState::Present,
            worktree: ResourceFinalizationWorktreeState::Clean,
        };
        receipt.after = receipt.before.clone();
        receipt.result.disposition = ResourceFinalizationDisposition::Retained;
        receipt.contract_digest = Some(contract_digest.clone());
        receipt.contract_base_revision = Some(contract.base_revision.clone());
        receipt.resource_context = Some(context.clone());
        receipt.post_merge_sync = None;
        receipt.timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        cockpit_protocol::validate_resource_finalization_receipt_for(
            &receipt,
            &contract.repository_id,
            id,
            Some(&contract_digest),
            Some(&context),
        )
        .expect("the synthetic receipt must pass protocol identity validation");
        let receipt_path = fixture.path().join("retained-resource-receipt.json");
        std::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
        let result = super::record_resource_finalization(&root, id, &receipt_path, &runtime)
            .expect("the public repository finalization entry point accepts the TempDir fixture");
        assert_eq!(result["state"], "recorded");
    }

    fn recorded_post_merge_layout_fixture(
        schema_version: u32,
    ) -> (
        tempfile::TempDir,
        PathBuf,
        PathBuf,
        ResourceFinalizationReceipt,
        RuntimeContext,
    ) {
        recorded_post_merge_layout_fixture_with_docs(schema_version, false)
    }

    fn recorded_post_merge_layout_fixture_with_docs(
        schema_version: u32,
        projected: bool,
    ) -> (
        tempfile::TempDir,
        PathBuf,
        PathBuf,
        ResourceFinalizationReceipt,
        RuntimeContext,
    ) {
        post_merge_layout_fixture(schema_version, projected, false)
    }

    fn gitlab_fixture_caller() -> cockpit_protocol::TaskAuthorizationCaller {
        cockpit_protocol::TaskAuthorizationCaller {
            schema_version: 1,
            actor: "agent:gitlab-fixture".into(),
            authority_source: "conversation:gitlab-fixture-owner".into(),
            assurance: AssuranceLevel::SelfDeclared,
        }
    }

    fn post_merge_layout_fixture(
        schema_version: u32,
        projected: bool,
        gitlab: bool,
    ) -> (
        tempfile::TempDir,
        PathBuf,
        PathBuf,
        ResourceFinalizationReceipt,
        RuntimeContext,
    ) {
        use cockpit_protocol::PROTOCOL_VERSION;

        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path().join("repository");
        let worktree_path = fixture.path().join("synthetic-resource-worktree");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "--quiet", "-b", "main"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        git(&root, &["config", "user.name", "AI Cockpit Tests"]);
        git(&root, &["config", "user.email", "tests@example.invalid"]);
        std::fs::write(root.join("seed.txt"), "synthetic repository\n").unwrap();
        super::super::attach(&root).expect("attach synthetic repository");
        if projected {
            write_synthetic_layout_docs(
                &root,
                "WI-1080-resource-finalization-v3-tempdir",
                &Digest::sha256_bytes(b"initial document placeholder"),
                false,
            );
        }
        git(&root, &["add", "--all"]);
        git(
            &root,
            &["commit", "--quiet", "-m", "synthetic repository baseline"],
        );
        let base = git(&root, &["rev-parse", "HEAD"]);

        let id = "WI-1080-resource-finalization-v3-tempdir";
        let branch = "codex/wi1080-resource-finalization-v3-tempdir";
        let (provider, source_pr_url, sync_pr_url) = if gitlab {
            (
                "gitlab",
                "https://gitlab.example.invalid/team/app/-/merge_requests/9001",
                "https://gitlab.example.invalid/team/app/-/merge_requests/9002",
            )
        } else {
            (
                "github",
                "https://github.com/example/ai-cockpit-fixture/pull/9001",
                "https://github.com/example/ai-cockpit-fixture/pull/9002",
            )
        };
        let context = ResourceFinalizationContext {
            branch: branch.into(),
            worktree: worktree_path.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: provider.into(),
            pull_request: source_pr_url.into(),
        };
        git(&root, &["checkout", "--quiet", "-b", branch]);
        start_work_item_with_options(
            &root,
            id,
            "exercise schema-v3 resource finalization end to end",
            "validate one TempDir-bound v3 receipt through the public recorder",
            &if projected {
                vec![".ai/**".into(), "seed.txt".into(), "docs/**".into()]
            } else {
                vec![".ai/**".into(), "seed.txt".into()]
            },
            &crate::WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec![
                    "the same v3 receipt passes both validation layers".into(),
                ],
                required_evidence_classes: vec!["verification".into()],
                verification_commands: if gitlab { vec!["true".into()] } else { vec![] },
                ..crate::WorkItemStartOptions::default()
            },
        )
        .expect("start synthetic lifecycle");
        super::plan_resource_finalization(&root, id, &context)
            .expect("bind the TempDir-owned resource before verification");
        let runtime = RuntimeContext {
            runtime_version: "test-runtime".into(),
            protocol_version: PROTOCOL_VERSION,
            runtime_digest: Digest::sha256_bytes(b"synthetic v3 test runtime"),
        };
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{id}.contract.json"));
        let caller = gitlab.then(gitlab_fixture_caller);
        if gitlab {
            let contract = super::read_json(&contract_path).unwrap();
            let policy = serde_json::json!({
                "schemaVersion":1, "agentActor":"agent:gitlab-fixture", "authoritySource":"conversation:gitlab-fixture-owner",
                "allowedActions":["checkpoint","run_preflight","run_verification","finish","archive_when_reviewed","record_finalization","finalize_verify"],
                "closeoutActions":[], "expiresAt":"2099-01-01T00:00:00Z",
                "publicTarget":{"provider":"gitlab","repository":"https://gitlab.example.invalid/team/app","baseBranch":"main"}
            });
            super::super::amend_work_item_contract_with_runtime(
                &root, id, &serde_json::json!({
                    "schemaVersion":1, "changeId":"gitlab-fixture-policy",
                    "expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
                    "reason":"isolated fixture owner policy",
                    "changes":[{"path":"/governanceProfile","operation":"set","value":{"taskAuthorization":policy}}]
                }), "isolated fixture owner policy", &runtime,
            ).unwrap();
            preflight_work_item_with_runtime(&root, &contract_path, &runtime).unwrap();
            let contract = super::read_json(&contract_path).unwrap();
            let summary =
                super::read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json")))
                    .unwrap();
            let decision = serde_json::json!({"decisionEvidence":{
                "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
                "workItemId":id, "repositoryId":super::super::repository_id(&root),
                "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
                "preflightDecisionDigest":summary["preflightDecisionDigest"],
                "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
                "recordedAt":chrono::Utc::now().to_rfc3339(), "recordedBy":"agent:fixture-authority",
                "reason":"synthetic owner confirmation in an isolated Work Item"
            }});
            super::super::record_work_item_governance_controls_with_runtime(
                &root, id, &decision, &runtime,
            )
            .unwrap();
        }
        let initial_preflight = if gitlab {
            super::super::preflight_work_item_with_caller(
                &root,
                &contract_path,
                &runtime,
                caller.as_ref(),
            )
            .expect("record GitLab fixture preflight")
            .decision
        } else {
            preflight_work_item_with_runtime(&root, &contract_path, &runtime)
                .expect("record initial preflight")
        };
        assert_ne!(
            initial_preflight.state,
            cockpit_core::DecisionState::Red,
            "initial fixture preflight: {initial_preflight:?}"
        );
        if gitlab {
            super::super::checkpoint_work_item_with_caller(&root, id, &runtime, caller.as_ref())
                .expect("checkpoint GitLab fixture source");
        } else {
            super::super::checkpoint_work_item(&root, id).expect("checkpoint synthetic source");
        }
        let record_fixture_verification = || {
            let request = RepositoryVerificationRequest {
                node_id: "resource-finalization-v3-tempdir".into(),
                program: "true".into(),
                args: Vec::new(),
                scope: if projected {
                    vec![".ai/**".into(), "seed.txt".into(), "docs/**".into()]
                } else {
                    vec![".ai/**".into(), "seed.txt".into()]
                },
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: runtime.runtime_digest.to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: Some(id.into()),
                timeout_seconds: None,
                policy: RepositoryVerificationPolicy::NeverReuse,
            };
            let execution = if gitlab {
                super::super::run_repository_verification_with_task_authorization(
                    &root,
                    &request,
                    &runtime,
                    caller.as_ref(),
                    |_, _, _| Ok(()),
                )
            } else {
                super::super::run_repository_verification(&root, &request)
            }
            .expect("run synthetic verification");
            let verification_receipt =
                serde_json::to_value(&execution.receipt).expect("verification receipt serializes");
            let attempt = super::super::persist_verification_attempt(
                &root,
                id,
                &[request],
                &execution.final_snapshot,
                &runtime,
                "execution_completed",
                None,
                Some(&verification_receipt),
            )
            .expect("persist immutable successful verification attempt");
            if gitlab {
                super::super::record_verification_with_attempt(
                    &root,
                    id,
                    &verification_receipt,
                    &runtime,
                    &execution.final_snapshot,
                    caller.as_ref(),
                    &attempt,
                )
            } else {
                super::super::record_verification_with_runtime(
                    &root,
                    id,
                    &verification_receipt,
                    &runtime,
                    &execution.final_snapshot,
                )
            }
            .expect("record synthetic verification");
        };
        let verified_before_merge =
            gitlab && crate::verification_admission::verification_admission_host().is_none();
        if verified_before_merge {
            record_fixture_verification();
        }
        let h0 = commit(&root, "source PR head with resource Contract");

        git(&root, &["checkout", "--quiet", "main"]);
        git(
            &root,
            &[
                "merge",
                "--quiet",
                "--no-ff",
                branch,
                "-m",
                "synthetic source PR merge",
            ],
        );
        let m0 = git(&root, &["rev-parse", "HEAD"]);
        git(
            &root,
            &[
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "synthetic provider-base advancement",
            ],
        );
        let provider_base = m0.clone();
        let actual_base = git(&root, &["rev-parse", "HEAD"]);
        assert_ne!(provider_base, actual_base);
        assert!(super::is_ancestor(&root, &provider_base, &actual_base).unwrap());
        git(&root, &["checkout", "--quiet", branch]);
        if !verified_before_merge {
            record_fixture_verification();
            git(
                &root,
                &[
                    "add",
                    "--all",
                    "--",
                    &format!(".ai/evidence/{id}.verification-attempt.*"),
                ],
            );
            git(
                &root,
                &[
                    "commit",
                    "--quiet",
                    "-m",
                    "append immutable verification attempt",
                ],
            );
        }
        if gitlab {
            super::super::finish_work_item_with_caller(&root, id, &runtime, caller.as_ref())
        } else {
            super::super::finish_work_item_with_runtime(&root, id, &runtime)
        }
        .expect("finish synthetic lifecycle");
        let finish = commit(&root, "finish verified synthetic Work Item");
        if gitlab {
            super::super::archive_work_item_with_caller(&root, id, &runtime, caller.as_ref())
        } else {
            super::super::archive_work_item_with_runtime(&root, id, &runtime)
        }
        .expect("archive synthetic lifecycle");
        let archive_revision = commit(&root, "archive synthetic Work Item");
        let h1 = if projected {
            let digest =
                super::archived_contract_digest_at_revision(&root, id, &archive_revision).unwrap();
            write_synthetic_layout_docs(&root, id, &digest, true);
            commit(&root, "project archived documents")
        } else {
            archive_revision.clone()
        };

        git(&root, &["checkout", "--quiet", "main"]);
        git(
            &root,
            &[
                "merge",
                "--quiet",
                "--no-ff",
                branch,
                "-m",
                "synthetic schema-v3 M1",
            ],
        );
        let m1 = git(&root, &["rev-parse", "HEAD"]);
        assert_eq!(
            git(&root, &["rev-list", "--parents", "-n", "1", &m1])
                .split_whitespace()
                .skip(1)
                .collect::<Vec<_>>(),
            vec![actual_base.as_str(), h1.as_str()],
            "the fixture M1 must bind its actual first parent and declared H1"
        );
        git(&root, &["update-ref", "refs/remotes/origin/main", &m1]);
        git(
            &root,
            &["update-ref", &format!("refs/remotes/origin/{branch}"), &h1],
        );
        git(
            &root,
            &[
                "worktree",
                "add",
                "--quiet",
                worktree_path.to_str().unwrap(),
                branch,
            ],
        );

        let repository_id = super::super::repository_id(&root).to_string();
        let common_dir = super::git_common_dir(&root).expect("repository common dir");
        let mut receipt = deleted_receipt(branch, &worktree_path, Path::new("unused"), &common_dir);
        let source_identity = ResourceFinalizationPullRequestIdentity {
            number: 9001,
            url: source_pr_url.into(),
            head_revision: h0.clone(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            base_revision: base.clone(),
            merge_commit: Some(m0.clone()),
        };
        let sync_identity = ResourceFinalizationPullRequestIdentity {
            number: 9002,
            url: sync_pr_url.into(),
            head_revision: h1.clone(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            base_revision: if gitlab {
                actual_base
            } else {
                provider_base.clone()
            },
            merge_commit: Some(m1.clone()),
        };
        receipt.schema_version = schema_version;
        receipt.provider = provider.into();
        receipt.work_item_id = id.into();
        receipt.repository_id = repository_id.clone();
        receipt.runtime_version = runtime.runtime_version.clone();
        receipt.runtime_digest = runtime.runtime_digest.clone();
        receipt.pull_request = source_identity.clone();
        receipt.branch = ResourceFinalizationBranchIdentity {
            name: branch.into(),
            remote: "origin".into(),
            head_revision: h1.clone(),
        };
        receipt.worktree = ResourceFinalizationWorktreeIdentity {
            worktree_id: "synthetic-v3-tempdir-worktree".into(),
            path: worktree_path.display().to_string(),
            branch: branch.into(),
            head_revision: h1.clone(),
        };
        receipt.before = ResourceFinalizationState {
            pull_request: ResourceFinalizationPullRequestState::Merged,
            branch: ResourceFinalizationBranchState::Present,
            worktree: ResourceFinalizationWorktreeState::Clean,
        };
        receipt.after = receipt.before.clone();
        receipt.result.disposition = ResourceFinalizationDisposition::Retained;
        receipt.contract_digest = Some(
            super::archived_contract_digest(&root, id)
                .expect("archived Contract digest")
                .1,
        );
        let (contract, _) = super::archived_contract_digest(&root, id).unwrap();
        receipt.contract_base_revision = Some(contract.base_revision.clone());
        receipt.resource_context = Some(context.clone());
        receipt.timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let sync = receipt.post_merge_sync.as_mut().unwrap();
        sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
        sync.documentation = Some(if projected {
            cockpit_protocol::PostMergeDocumentation::Projected
        } else {
            cockpit_protocol::PostMergeDocumentation::Absent
        });
        sync.source_pull_request = source_identity.clone();
        sync.sync_pull_request = sync_identity.clone();
        sync.finish_revision = finish;
        sync.archive_revision = archive_revision;
        sync.docs_revision = h1.clone();
        sync.current_main_revision = m1.clone();
        sync.remote_branch_ref = format!("refs/heads/{branch}");
        sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
        sync.git_common_dir = common_dir.display().to_string();
        sync.worktree_git_dir = git(&worktree_path, &["rev-parse", "--absolute-git-dir"]);

        if gitlab {
            return (fixture, root, worktree_path, receipt, runtime);
        }

        let collect_time = (chrono::Utc::now() - chrono::Duration::seconds(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let imports = [
            (
                "source",
                source_identity.clone(),
                github_pull_request_body_for_repository(&source_identity, branch),
            ),
            (
                "sync",
                sync_identity.clone(),
                github_pull_request_body_for_repository(&sync_identity, branch),
            ),
        ];
        let mut digests = Vec::new();
        let mut observation_selectors = Vec::new();
        for (name, identity, raw) in imports {
            let evidence = DelegatedEvidence {
                provider: "github".into(),
                subject: identity.url.clone(),
                origin: github_pull_request_origin_for_repository(&identity),
                assurance: AssuranceLevel::ProviderVerified,
                collected_at: collect_time.clone(),
                digest: Digest::sha256_bytes(&raw),
                validity: EvidenceValidity::Valid,
                raw_evidence_ref: format!(".ai/evidence/external/{id}-{name}.json"),
            };
            super::super::import_delegated_evidence(&root, id, &evidence, &raw, &runtime)
                .expect("import exact synthetic provider bytes");
            if schema_version == 4 {
                observation_selectors.push(
                    super::super::import_delegated_evidence_observation(
                        &root, id, &evidence, &raw, &runtime,
                    )
                    .expect("append exact synthetic provider observation")
                    .selector,
                );
            }
            digests.push(evidence.digest);
        }
        let remote_ref = sync.remote_branch_ref.clone();
        let remote_raw = github_present_ref_body(&remote_ref, &h1);
        let remote_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: remote_ref.clone(),
            origin: format!(
                "https://api.github.com/repos/example/ai-cockpit-fixture/git/ref/heads/{branch}"
            ),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collect_time,
            digest: Digest::sha256_bytes(&remote_raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: format!(".ai/evidence/external/{id}-remote.json"),
        };
        super::super::import_delegated_evidence(&root, id, &remote_evidence, &remote_raw, &runtime)
            .expect("import exact synthetic remote-ref bytes");
        if schema_version == 4 {
            let remote = super::super::import_delegated_evidence_observation(
                &root,
                id,
                &remote_evidence,
                &remote_raw,
                &runtime,
            )
            .expect("append exact synthetic remote-ref observation");
            sync.observation_selectors = Some(PostMergeSyncEvidenceObservationSelectors {
                source: observation_selectors[0].clone(),
                sync: observation_selectors[1].clone(),
                remote: remote.selector,
            });
        }
        sync.source_evidence_digest = digests[0].clone();
        sync.sync_evidence_digest = digests[1].clone();
        sync.remote_evidence_digest = remote_evidence.digest;
        let finalization_time = if schema_version == 4 {
            chrono::Utc::now()
        } else {
            chrono::Utc::now() + chrono::Duration::minutes(2)
        };
        receipt.timestamp = finalization_time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let (_, contract_digest) = super::archived_contract_digest(&root, id).unwrap();
        cockpit_protocol::validate_resource_finalization_receipt_for(
            &receipt,
            &repository_id,
            id,
            Some(&contract_digest),
            Some(&context),
        )
        .expect("the exact synthetic v3 receipt passes protocol validation");
        let receipt_path = fixture.path().join("retained-v3-resource-receipt.json");
        std::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
        let result = super::record_resource_finalization(&root, id, &receipt_path, &runtime)
            .expect("the same v3 receipt passes the public repository recorder");
        assert_eq!(result["state"], "recorded");
        let recorded: serde_json::Value =
            super::read_json(&root.join(result["path"].as_str().unwrap()))
                .expect("public recorder persists the accepted receipt");
        assert_eq!(recorded, serde_json::to_value(&receipt).unwrap());
        assert_eq!(
            recorded["postMergeSync"]["syncPullRequest"]["baseRevision"], provider_base,
            "provider raw base remains distinct from the actual M1 first parent"
        );
        (fixture, root, worktree_path, receipt, runtime)
    }

    #[test]
    fn gitlab_finalization_requires_authorized_durable_evidence_at_the_work_item_writer() {
        gitlab_finalization_with_verified_attempt();
    }

    #[test]
    fn gitlab_finalization_recomputes_post_merge_signed_verification() {
        use crate::verification_admission::{test_host, with_verification_admission_host};
        let host = test_host(gitlab_fixture_caller());
        with_verification_admission_host(host, gitlab_finalization_with_verified_attempt);
    }

    fn gitlab_finalization_with_verified_attempt() {
        use cockpit_protocol::{
            FinalizationEvidenceRequest,
            gitlab_finalization::{
                GitlabFinalizationMerge, GitlabFinalizationObservation, GitlabFinalizationObserver,
                GitlabFinalizationRefState, GitlabFinalizationVisibility,
            },
        };
        #[derive(Clone, Copy)]
        enum State {
            Present,
            Absent,
            Unknown,
            DifferentHead,
            WrongRef,
            WrongProject,
            WrongLanding,
            Hidden,
            Stale,
            Future,
        }
        struct Observer {
            state: std::cell::Cell<State>,
            branch: String,
            target_tip: String,
        }
        impl GitlabFinalizationObserver for Observer {
            fn observe_finalization(
                &self,
                request: FinalizationEvidenceRequest<'_>,
                source: &ResourceFinalizationPullRequestIdentity,
                sync: &ResourceFinalizationPullRequestIdentity,
            ) -> Option<GitlabFinalizationObservation> {
                assert_eq!(
                    request.work_item_id,
                    "WI-1080-resource-finalization-v3-tempdir"
                );
                assert!(!request.repository_id.is_empty());
                assert_ne!(request.authorization_digest, request.plan_digest);
                assert_ne!(request.contract_digest, request.plan_digest);
                if matches!(self.state.get(), State::Unknown) {
                    return None;
                }
                let merge =
                    |identity: &ResourceFinalizationPullRequestIdentity| GitlabFinalizationMerge {
                        url: identity.url.clone(),
                        project_id: 17,
                        source_project_id: 17,
                        iid: identity.number,
                        branch: self.branch.clone(),
                        target_branch: identity.base_branch.clone(),
                        reviewed_head: identity.head_revision.clone(),
                        landing_base: identity.base_revision.clone(),
                        landed_sha: identity.merge_commit.clone().unwrap(),
                        target_tip: self.target_tip.clone(),
                    };
                let mut observation = GitlabFinalizationObservation {
                    origin: "https://gitlab.example.invalid".into(),
                    source: merge(source),
                    synchronization: merge(sync),
                    remote_project_id: 17,
                    full_ref: format!("refs/heads/{}", self.branch),
                    principal: "fixture-reader".into(),
                    visibility: GitlabFinalizationVisibility::CompleteExactRef,
                    observed_at_millis: chrono::Utc::now().timestamp_millis(),
                    state: if matches!(self.state.get(), State::Present) {
                        GitlabFinalizationRefState::Present(sync.head_revision.clone())
                    } else {
                        GitlabFinalizationRefState::ObservedAbsent
                    },
                };
                match self.state.get() {
                    State::Stale => observation.observed_at_millis -= 360_000,
                    State::Future => observation.observed_at_millis += 360_000,
                    State::Hidden => {
                        observation.visibility = GitlabFinalizationVisibility::Unverified
                    }
                    State::WrongRef => observation.full_ref = "refs/heads/unrelated".into(),
                    State::WrongProject => observation.remote_project_id = 31,
                    State::WrongLanding => observation.synchronization.landed_sha = "1".repeat(40),
                    State::DifferentHead => {
                        observation.state =
                            GitlabFinalizationRefState::Present(source.head_revision.clone())
                    }
                    _ => {}
                }
                Some(observation)
            }
        }
        let (fixture, root, worktree, receipt, runtime) = post_merge_layout_fixture(4, false, true);
        let id = &receipt.work_item_id;
        let caller = gitlab_fixture_caller();
        let input = fixture.path().join("gitlab-resource-input.json");
        let observer = Observer {
            state: std::cell::Cell::new(State::Present),
            branch: receipt.branch.name.clone(),
            target_tip: receipt
                .post_merge_sync
                .as_ref()
                .unwrap()
                .current_main_revision
                .clone(),
        };
        std::fs::write(&input, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let record = |provided_caller, observed| {
            super::record_resource_finalization_with_gitlab_observer(
                &root,
                id,
                &input,
                &runtime,
                provided_caller,
                observed,
            )
        };
        assert!(record(None, Some(&observer)).is_err());
        let missing_host = record(Some(&caller), None).unwrap_err().to_string();
        assert!(
            missing_host.contains("authorized read-only host"),
            "{missing_host}"
        );
        for state in [
            State::Unknown,
            State::WrongRef,
            State::WrongProject,
            State::WrongLanding,
            State::Hidden,
            State::Stale,
            State::Future,
        ] {
            observer.state.set(state);
            assert!(record(Some(&caller), Some(&observer)).is_err());
            assert!(!super::resource_finalization_decision_path(&root, id).exists());
            assert!(
                super::super::list_delegated_evidence_observations(&root, id)
                    .unwrap()
                    .is_empty()
            );
        }

        observer.state.set(State::Present);
        let retained = record(Some(&caller), Some(&observer)).expect("authorized Retained root");
        assert_eq!(retained["state"], "recorded");
        let path = root.join(retained["path"].as_str().unwrap());
        let predecessor = super::read_resource_finalization_receipt(&path).unwrap();
        let mut cleaned = predecessor.clone();
        cleaned.before = predecessor.after.clone();
        cleaned.after.branch = ResourceFinalizationBranchState::Deleted;
        cleaned.after.worktree = ResourceFinalizationWorktreeState::Removed;
        cleaned.result.disposition = ResourceFinalizationDisposition::Deleted;
        cleaned
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_branch_state = PostMergeSyncRemoteBranchState::ObservedAbsent;
        let transition = ResourceFinalizationTransitionReceipt {
            schema_version: 1,
            transition_id: "gitlab-fixture-cleanup".into(),
            sequence: 1,
            predecessor_receipt_digest: cockpit_protocol::digest_json(
                &serde_json::to_value(&predecessor).unwrap(),
            )
            .unwrap(),
            governance_append_revision: None,
            receipt: cleaned,
        };
        std::fs::write(&input, serde_json::to_vec(&transition).unwrap()).unwrap();
        observer.state.set(State::Absent);
        assert!(
            record(Some(&caller), Some(&observer)).is_err(),
            "clean local resources remain"
        );
        git(&root, &["worktree", "remove", worktree.to_str().unwrap()]);
        git(&root, &["branch", "-D", &receipt.branch.name]);

        for state in [State::Present, State::DifferentHead, State::Unknown] {
            observer.state.set(state);
            assert!(record(Some(&caller), Some(&observer)).is_err());
        }
        let retained_time = chrono::DateTime::parse_from_rfc3339(&predecessor.timestamp)
            .unwrap()
            .timestamp();
        let remaining_millis = 1001 - chrono::Utc::now().timestamp_millis().rem_euclid(1000);
        if chrono::Utc::now().timestamp() <= retained_time {
            std::thread::sleep(std::time::Duration::from_millis(remaining_millis as u64));
        }
        observer.state.set(State::Absent);
        let terminal = record(Some(&caller), Some(&observer))
            .expect("verified absence in authorized transition");
        assert_eq!(terminal["state"], "appended");
        let persisted = super::read_json(&root.join(terminal["path"].as_str().unwrap())).unwrap();
        assert_eq!(
            persisted["receipt"]["postMergeSync"]["remoteBranchState"],
            "observed_absent"
        );
        let (head, _, _, sequence) = super::resolve_resource_finalization_head(&root, id).unwrap();
        assert_eq!(sequence, 1);
        assert_eq!(
            head.result.disposition,
            ResourceFinalizationDisposition::Deleted
        );
        let verified =
            super::verify_resource_finalization_with_caller(&root, id, &runtime, Some(&caller))
                .expect("standard Work Item finalize-verify reopens the durable evidence");
        assert_eq!(verified["state"], "verified");
        assert_eq!(
            verified["receipt"]["postMergeSync"]["remoteBranchState"],
            "observed_absent"
        );

        if crate::verification_admission::verification_admission_host().is_some() {
            let readonly_again =
                super::verify_resource_finalization_with_caller(&root, id, &runtime, Some(&caller))
                    .expect("read-only revalidation is repeatable");
            assert_eq!(readonly_again["headDigest"], verified["headDigest"]);
            let missing_trust = std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        super::verify_resource_finalization_with_caller(
                            &root,
                            id,
                            &runtime,
                            Some(&caller),
                        )
                        .unwrap_err()
                        .to_string()
                    })
                    .join()
                    .unwrap()
            });
            assert!(
                missing_trust.contains("trusted historical verifier is unavailable"),
                "{missing_trust}"
            );
            assert!(
                crate::work_item_status_snapshot_with_runtime(&root, id, &runtime)
                    .expect("status projection rechecks historical evidence")
                    .safe_actions
                    .iter()
                    .any(|action| action == "close")
            );
        }
        assert!(
            record(Some(&caller), Some(&observer)).is_err(),
            "cannot replay terminal cleanup"
        );
        if crate::verification_admission::verification_admission_host().is_some() {
            let decision = cockpit_protocol::HumanDecision {
                decision: "approved".into(),
                actor: "fixture-owner".into(),
                authority_source: "isolated-test".into(),
                reason: "close verified synthetic Work Item".into(),
                evidence_refs: Vec::new(),
                policy_refs: Vec::new(),
                decided_at: chrono::Utc::now().to_rfc3339(),
                resume_condition: None,
            };
            let closed = crate::close_work_item_with_structured_decision_and_runtime(
                &root, id, &decision, &runtime,
            )
            .expect("standard Work Item close checks the signed historical admission");
            assert_eq!(closed.state, "closed");
            use crate::verification_admission::{VerificationAdmissionHost, VerificationTrust};

            struct OfflineTrust(String, VerificationTrust);

            impl VerificationAdmissionHost for OfflineTrust {
                fn trust(&self, repository_id: &str, issuer: &str) -> Option<VerificationTrust> {
                    (repository_id == self.0 && issuer == self.1.issuer).then(|| self.1.clone())
                }
            }

            let trust = crate::verification_admission::verification_admission_host()
                .unwrap()
                .trust(&receipt.repository_id, "test-verification-host")
                .unwrap();
            crate::verification_admission::with_verification_admission_host(
                std::sync::Arc::new(OfflineTrust(receipt.repository_id.clone(), trust)),
                || {
                    assert!(crate::promotion_selection::fixture_proves_resource_closure(
                        &root,
                        id,
                        receipt.resource_context.as_ref().unwrap(),
                    ));
                },
            );
        }
    }

    #[test]
    fn record_resource_finalization_accepts_tempdir_bound_schema_v3_history() {
        let _fixture = recorded_post_merge_layout_fixture(3);
    }

    fn write_synthetic_layout_docs(
        root: &Path,
        id: &str,
        archive_digest: &Digest,
        projected: bool,
    ) {
        let old_digest = Digest::sha256_bytes(b"active contract digest");
        if !projected {
            for (suffix, status, active_label) in [
                (
                    "",
                    "In progress → Implemented after verified close",
                    "active",
                ),
                (".zh-CN", "进行中 → 验证关闭后已实现", "当前"),
                (".ja", "進行中 → 検証済みクローズ後に実装済み", "active な"),
            ] {
                let parity = root.join(format!("docs/reference/reference-parity{suffix}.md"));
                std::fs::create_dir_all(parity.parent().unwrap()).unwrap();
                let before_evidence = format!(
                    "[Work Item](../work-items/{id}{suffix}.md); {active_label} Contract `.ai/work-items/active/{id}.contract.json` (`{old_digest}`); planned archive `.ai/work-items/archive/{id}.contract.json`; planned verification `.ai/evidence/{id}.verification.json`; planned finalization `.ai/decisions/{id}.finalize.json`; planned close `.ai/decisions/{id}.close.json`."
                );
                std::fs::write(
                parity,
                format!("| Work Item | Status | Evidence |\n| --- | --- | --- |\n| {id} | {status} | {before_evidence} |\n| WI-8888 | Unrelated | unchanged |\n"),
            )
            .unwrap();
                let document = root.join(format!("docs/work-items/{id}{suffix}.md"));
                std::fs::create_dir_all(document.parent().unwrap()).unwrap();
                let (before_label, before_digest_text) = match suffix {
                    ".zh-CN" => ("当前", "，绑定摘要"),
                    ".ja" => ("active な", " に結び付いています。"),
                    _ => ("active", ", bound to"),
                };
                let body = match suffix {
                    ".zh-CN" => format!(
                        "本页投影{before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json){before_digest_text} `{old_digest}`。Runtime records remain authoritative.\n"
                    ),
                    ".ja" => format!(
                        "このページは {before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json) の投影であり、`{old_digest}`{before_digest_text}Runtime records remain authoritative.\n"
                    ),
                    _ => format!(
                        "This page projects the {before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json){before_digest_text} `{old_digest}`. Runtime records remain authoritative.\n"
                    ),
                };
                std::fs::write(
                document,
                format!("---\ntitle: Fixture\nworkItemId: {id}\nstatus: in_progress\nlastVerifiedBy: {id}\ncontractDigest: {old_digest}\n---\n\n{body}"),
            )
            .unwrap();
            }
        } else {
            for (suffix, status) in [
                ("", "In progress → Implemented after verified close"),
                (".zh-CN", "进行中 → 验证关闭后已实现"),
                (".ja", "進行中 → 検証済みクローズ後に実装済み"),
            ] {
                let parity = root.join(format!("docs/reference/reference-parity{suffix}.md"));
                let mut current = std::fs::read_to_string(&parity).unwrap();
                let work_item = format!("[Work Item](../work-items/{id}{suffix}.md)");
                let new_evidence = match suffix {
                    ".zh-CN" => format!(
                        "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); 验证 `.ai/evidence/{id}.verification.json` 已通过；归档 `.ai/work-items/archive/{id}.archive.json` 已记录；provider 最终化 `.ai/decisions/{id}.finalize.json` 和真人 close `.ai/decisions/{id}.close.json` 仍待完成."
                    ),
                    ".ja" => format!(
                        "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); verification `.ai/evidence/{id}.verification.json` は検証済み; archive `.ai/work-items/archive/{id}.archive.json` は記録済み; provider finalization `.ai/decisions/{id}.finalize.json` と human close `.ai/decisions/{id}.close.json` は未完了."
                    ),
                    _ => format!(
                        "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); verification `.ai/evidence/{id}.verification.json` is verified; archive `.ai/work-items/archive/{id}.archive.json` is recorded; provider finalization `.ai/decisions/{id}.finalize.json` and human close `.ai/decisions/{id}.close.json` remain pending."
                    ),
                };
                let old_row = current
                    .lines()
                    .find(|line| line.starts_with(&format!("| {id} |")))
                    .expect("target fixture row exists");
                let new_row = format!("| {id} | {status} | {new_evidence} |");
                current = current.replace(old_row, &new_row);
                std::fs::write(&parity, current).unwrap();
                let document = root.join(format!("docs/work-items/{id}{suffix}.md"));
                let mut current = std::fs::read_to_string(&document).unwrap();
                let target = format!("../../.ai/work-items/active/{id}.contract.json");
                let archive_target = format!("../../.ai/work-items/archive/{id}.contract.json");
                current = current.replace(&target, &archive_target);
                let (old_label, new_label) = match suffix {
                    ".zh-CN" => ("当前 [", "已归档的 ["),
                    ".ja" => (" active な [", "アーカイブ済みの ["),
                    _ => ("active [", "archived ["),
                };
                current = current.replace(old_label, new_label);
                current = current.replace(&old_digest.to_string(), &archive_digest.to_string());
                std::fs::write(document, current).unwrap();
                let row = format!("| {id} | {status} | ");
                assert!(std::fs::read_to_string(parity).unwrap().contains(&row));
            }
        }
    }

    #[test]
    fn schema_v3_separate_projected_accepts_complete_lifecycle() {
        let (_fixture, root, _worktree, receipt, _runtime) =
            recorded_post_merge_layout_fixture_with_docs(3, true);
        let sync = receipt.post_merge_sync.as_ref().unwrap();
        assert_eq!(
            sync.documentation,
            Some(cockpit_protocol::PostMergeDocumentation::Projected)
        );
        super::validate_post_merge_layout_stages(&root, &receipt.work_item_id, sync)
            .expect("complete Separate+Projected lifecycle");
    }

    #[test]
    fn schema_v3_delegated_provider_base_mismatch_is_rejected_from_raw_bytes() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let mut sync = receipt.post_merge_sync.as_ref().unwrap().clone();
        super::validate_post_merge_sync_delegated_evidence(&root, &receipt, &sync)
            .expect("the unmodified recorded receipt and raw provider bytes are valid");
        let original_provider_base = sync.sync_pull_request.base_revision.clone();
        let tampered_base = sync.sync_pull_request.head_revision.clone();
        assert_ne!(original_provider_base, tampered_base);
        sync.sync_pull_request.base_revision = tampered_base;

        let error = super::validate_post_merge_sync_delegated_evidence(&root, &receipt, &sync)
            .expect_err("the imported provider bytes still bind the original base revision");
        assert!(
            format!("{error:?}").contains(
                "delegated GitHub PR response does not prove the exact merged PR, head, base, and merge commit"
            ),
            "a receipt cannot replace the base reported by unchanged raw provider bytes: {error:?}"
        );
    }

    #[test]
    fn schema_v3_layout_rejects_wrong_m1_parent_bindings_and_tampered_tree() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let root = root.as_path();
        let id = receipt.work_item_id.as_str();
        let baseline = receipt.post_merge_sync.as_ref().unwrap();
        super::validate_post_merge_layout_stages(root, id, baseline)
            .expect("the recorded fixture passes the complete layout validator before mutations");
        let m1 = baseline.sync_pull_request.merge_commit.as_deref().unwrap();
        let m1_tree = git(root, &["rev-parse", &format!("{m1}^{{tree}}")]);
        let parents = git(root, &["rev-list", "--parents", "-n", "1", m1])
            .split_whitespace()
            .skip(1)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let actual_base = parents[0].as_str();
        let sync_head = parents[1].as_str();

        for (case, wrong_parents, expected) in [
            ("one parent", vec![actual_base], "exactly two parents"),
            (
                "extra parent",
                vec![
                    actual_base,
                    sync_head,
                    baseline.source_pull_request.head_revision.as_str(),
                ],
                "exactly two parents",
            ),
            (
                "wrong parent order",
                vec![sync_head, actual_base],
                "second parent does not match",
            ),
            (
                "wrong reviewed PR head",
                vec![
                    actual_base,
                    baseline.source_pull_request.head_revision.as_str(),
                ],
                "second parent does not match",
            ),
        ] {
            let candidate = commit_tree_with_parents(
                root,
                &m1_tree,
                &wrong_parents,
                &format!("synthetic {case} M1"),
            );
            let mut sync = baseline.clone();
            sync.sync_pull_request.merge_commit = Some(candidate.clone());
            sync.current_main_revision = candidate.clone();
            git(
                root,
                &["update-ref", "refs/remotes/origin/main", &candidate],
            );
            let error = super::validate_post_merge_layout_stages(root, id, &sync).unwrap_err();
            assert!(
                format!("{error:?}").contains(expected),
                "must reject {case} at the complete layout boundary, got {error:?}"
            );
        }

        let provider_base = baseline.sync_pull_request.base_revision.as_str();
        let provider_base_tree = git(root, &["rev-parse", &format!("{provider_base}^{{tree}}")]);
        let sibling_base = commit_tree_with_parents(
            root,
            &provider_base_tree,
            &[provider_base],
            "synthetic sibling provider base",
        );
        let mut non_ancestor = baseline.clone();
        non_ancestor.sync_pull_request.base_revision = sibling_base;
        let error = super::validate_post_merge_layout_stages(root, id, &non_ancestor).unwrap_err();
        assert!(
            format!("{error:?}").contains("not an ancestor of the actual merge first parent"),
            "provider base must be an ancestor of the M1 first parent, got {error:?}"
        );

        let clean_fork_tree = git(
            root,
            &["merge-tree", "--write-tree", actual_base, sync_head],
        );
        let forked_base = commit_tree_with_parents(
            root,
            clean_fork_tree.lines().next().unwrap(),
            &[actual_base, sync_head],
            "synthetic actual base already containing the sync head",
        );
        let forked_m1 = commit_tree_with_parents(
            root,
            &m1_tree,
            &[&forked_base, sync_head],
            "synthetic M1 whose first parent already contains H1",
        );
        let mut collapsed_fork = baseline.clone();
        collapsed_fork.sync_pull_request.merge_commit = Some(forked_m1.clone());
        collapsed_fork.current_main_revision = forked_m1.clone();
        git(
            root,
            &["update-ref", "refs/remotes/origin/main", &forked_m1],
        );
        let error =
            super::validate_post_merge_layout_stages(root, id, &collapsed_fork).unwrap_err();
        assert!(
            format!("{error:?}")
                .contains("actual sync base must preserve the original source-head fork"),
            "M1 first parent must preserve the source-head fork, got {error:?}"
        );
        git(root, &["checkout", "--quiet", "--detach", m1]);
        std::fs::write(root.join("unreviewed-m1-content.txt"), "unreviewed\n").unwrap();
        git(root, &["add", "unreviewed-m1-content.txt"]);
        let tampered_tree = git(root, &["write-tree"]);
        git(root, &["reset", "--hard", m1]);
        let _ = std::fs::remove_file(root.join("unreviewed-m1-content.txt"));
        let tampered_m1 = commit_tree_with_parents(
            root,
            &tampered_tree,
            &[actual_base, sync_head],
            "synthetic M1 with unreviewed tree content",
        );
        let mut tampered = baseline.clone();
        tampered.sync_pull_request.merge_commit = Some(tampered_m1.clone());
        tampered.current_main_revision = tampered_m1.clone();
        git(
            root,
            &["update-ref", "refs/remotes/origin/main", &tampered_m1],
        );
        let error = super::validate_post_merge_layout_stages(root, id, &tampered).unwrap_err();
        assert!(
            format!("{error:?}").contains("actual merge tree contains unproven content"),
            "M1 tree must equal the clean merge of its reviewed parents, got {error:?}"
        );
    }

    #[test]
    fn schema_v3_absent_docs_rejects_page_at_actual_m1_first_parent() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let root = root.as_path();
        let id = receipt.work_item_id.as_str();
        let mut sync = receipt.post_merge_sync.as_ref().unwrap().clone();
        super::validate_post_merge_layout_stages(root, id, &sync)
            .expect("the recorded fixture passes the complete layout validator before mutation");
        let m1 = sync.sync_pull_request.merge_commit.as_deref().unwrap();
        let parents = git(root, &["rev-list", "--parents", "-n", "1", m1])
            .split_whitespace()
            .skip(1)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let actual_base = parents[0].as_str();
        let sync_head = parents[1].as_str();

        git(root, &["checkout", "--quiet", "--detach", actual_base]);
        let page = root.join(format!("docs/work-items/{id}.md"));
        std::fs::create_dir_all(page.parent().unwrap()).unwrap();
        std::fs::write(&page, "unexpected page at the actual M1 first parent\n").unwrap();
        git(root, &["add", &format!("docs/work-items/{id}.md")]);
        let actual_base_with_page = commit(root, "synthetic page at actual M1 first parent");
        assert!(
            super::is_ancestor(
                root,
                &sync.sync_pull_request.base_revision,
                &actual_base_with_page
            )
            .unwrap()
        );

        let merged_tree = git(
            root,
            &[
                "merge-tree",
                "--write-tree",
                &actual_base_with_page,
                sync_head,
            ],
        );
        let m1_with_page = commit_tree_with_parents(
            root,
            merged_tree.lines().next().unwrap(),
            &[&actual_base_with_page, sync_head],
            "synthetic clean M1 with page at actual first parent",
        );
        sync.sync_pull_request.merge_commit = Some(m1_with_page.clone());
        sync.current_main_revision = m1_with_page.clone();
        git(
            root,
            &["update-ref", "refs/remotes/origin/main", &m1_with_page],
        );
        let error = super::validate_post_merge_layout_stages(root, id, &sync).unwrap_err();
        assert!(
            format!("{error:?}").contains("absent projection has an existing Work Item page"),
            "absent documentation must inspect the actual M1 first parent, got {error:?}"
        );
    }

    #[test]
    fn schema_v3_combined_absent_accepts_self_contained_lifecycle() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let mut sync = receipt.post_merge_sync.as_ref().unwrap().clone();
        let finish_parent = git(&root, &["rev-parse", &format!("{}^", sync.finish_revision)]);
        let archive_tree = git(
            &root,
            &["rev-parse", &format!("{}^{{tree}}", sync.archive_revision)],
        );
        let combined = commit_tree_with_parents(
            &root,
            &archive_tree,
            &[&finish_parent],
            "synthetic combined finish and archive",
        );
        let actual_base = git(
            &root,
            &["rev-parse", &format!("{}^1", sync.current_main_revision)],
        );
        let merged_tree = git(
            &root,
            &["merge-tree", "--write-tree", &actual_base, &combined],
        );
        let merged = commit_tree_with_parents(
            &root,
            merged_tree.lines().next().unwrap(),
            &[&actual_base, &combined],
            "synthetic combined M1",
        );
        sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Combined);
        sync.finish_revision = combined.clone();
        sync.archive_revision = combined.clone();
        sync.docs_revision = combined.clone();
        sync.sync_pull_request.head_revision = combined;
        sync.sync_pull_request.merge_commit = Some(merged.clone());
        sync.current_main_revision = merged.clone();
        git(&root, &["update-ref", "refs/remotes/origin/main", &merged]);
        assert_eq!(
            sync.documentation,
            Some(cockpit_protocol::PostMergeDocumentation::Absent)
        );
        super::validate_post_merge_layout_stages(&root, &receipt.work_item_id, &sync)
            .expect("combined+absent must pass the complete production layout validator");
    }

    #[test]
    fn schema_v3_combined_finish_semantics_rejects_resealed_artifacts() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let id = &receipt.work_item_id;
        let sync = receipt.post_merge_sync.as_ref().unwrap();
        let parent = git(&root, &["rev-parse", &format!("{}^", sync.finish_revision)]);
        let archive = format!(".ai/work-items/archive/{id}");
        let tree = git(
            &root,
            &["rev-parse", &format!("{}^{{tree}}", sync.archive_revision)],
        );
        let baseline =
            commit_tree_with_parents(&root, &tree, &[&parent], "synthetic combined baseline");
        super::validate_layout_finish_semantics(&root, id, &parent, &baseline, &baseline, true)
            .expect("combined finish semantic baseline must pass before mutation");
        for case in [
            "summary",
            "events",
            "report",
            "outcome",
            "verification",
            "runtime",
        ] {
            git(&root, &["read-tree", "--reset", "-u", &baseline]);
            let (path, key) = match case {
                "summary" => (format!("{archive}.summary.json"), Some("summaryDigest")),
                "events" => (format!("{archive}.events.jsonl"), Some("eventsDigest")),
                "report" => (
                    format!("{archive}.task-report.json"),
                    Some("taskReportDigest"),
                ),
                "outcome" => (format!("{archive}.outcome.json"), Some("outcomeDigest")),
                _ => (format!(".ai/evidence/{id}.verification.json"), None),
            };
            let file = root.join(&path);
            if case == "events" {
                let mut bytes = std::fs::read(&file).unwrap();
                bytes.extend_from_slice(b"{\"forged\":true}\n");
                std::fs::write(&file, bytes).unwrap();
            } else {
                let mut value: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
                match case {
                    "summary" => value["checkpointCount"] = 2.into(),
                    "report" => {
                        value["sections"]["outcomeSummary"][0]["text"] = "forged report".into()
                    }
                    "outcome" => value["acceptanceResults"][0] = "forged acceptance".into(),
                    "verification" => value["passed"] = false.into(),
                    _ => {
                        value["runtimeDigest"] =
                            Digest::sha256_bytes(b"forged runtime").to_string().into()
                    }
                }
                std::fs::write(&file, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
            }
            git(&root, &["add", "-f", "--", &path]);
            if let Some(key) = key {
                let path = format!("{archive}.archive.json");
                let mut manifest: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(root.join(&path)).unwrap()).unwrap();
                manifest["files"][key] = Digest::sha256_bytes(&std::fs::read(&file).unwrap())
                    .to_string()
                    .into();
                std::fs::write(
                    root.join(&path),
                    serde_json::to_vec_pretty(&manifest).unwrap(),
                )
                .unwrap();
                git(&root, &["add", "-f", "--", &path]);
            }
            let tree = git(&root, &["write-tree"]);
            let candidate = commit_tree_with_parents(
                &root,
                &tree,
                &[&parent],
                "synthetic resealed combined finish",
            );
            let error = super::validate_layout_finish_semantics(
                &root, id, &parent, &candidate, &candidate, true,
            )
            .expect_err("resealing cannot authorize forged finish semantics");
            assert!(
                !format!("{error:?}").contains("stage commit changed paths"),
                "{case} must reach finish semantics: {error:?}"
            );
        }
    }

    #[test]
    fn schema_v3_same_green_finish_requires_valid_material() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let id = &receipt.work_item_id;
        let sync = receipt.post_merge_sync.as_ref().unwrap();
        let original_parent = git(&root, &["rev-parse", &format!("{}^", sync.finish_revision)]);
        let active = format!(".ai/work-items/active/{id}.summary.json");
        let observed = super::git_json(
            &root,
            &sync.archive_revision,
            &format!(".ai/work-items/archive/{id}.summary.json"),
        )
        .unwrap();
        for case in ["valid", "missing", "invalid"] {
            git(&root, &["read-tree", "--reset", "-u", &original_parent]);
            let mut summary = super::git_json(&root, &original_parent, &active).unwrap();
            for key in ["preflightState", "preflightDecisionDigest", "preflightAt"] {
                summary[key] = observed[key].clone();
            }
            let material_path =
                format!(".ai/evidence/material-inspection-review/{id}/synthetic.json");
            if case != "valid" {
                summary["materialReviewReceipt"] = serde_json::json!({
                    "path": material_path,
                    "digest": Digest::sha256_bytes(b"synthetic invalid material").to_string()
                });
            }
            std::fs::write(
                root.join(&active),
                serde_json::to_vec_pretty(&summary).unwrap(),
            )
            .unwrap();
            git(&root, &["add", "-f", "--", &active]);
            if case == "invalid" {
                let path = root.join(&material_path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, b"{\"rationale\":\"invalid synthetic sidecar\"}").unwrap();
                git(&root, &["add", "-f", "--", &material_path]);
            }
            let parent_tree = git(&root, &["write-tree"]);
            let parent = commit_tree_with_parents(
                &root,
                &parent_tree,
                &[&original_parent],
                "synthetic unchanged-green preflight",
            );
            let tree = git(
                &root,
                &["rev-parse", &format!("{}^{{tree}}", sync.archive_revision)],
            );
            let combined = commit_tree_with_parents(
                &root,
                &tree,
                &[&parent],
                "synthetic combined material check",
            );
            let result = super::validate_layout_finish_semantics(
                &root, id, &parent, &combined, &combined, true,
            );
            if case == "valid" {
                result.expect("same green valid material baseline");
            } else {
                let error = result.expect_err("same green must not bypass invalid material");
                assert!(
                    error
                        .to_string()
                        .contains("material_review_receipt_invalid"),
                    "unexpected {case} failure: {error}"
                );
                let checkout = super::materialize_git_revision(&root, &parent).unwrap();
                let isolated = &checkout.repository;
                let contract = crate::read_contract(
                    &isolated.join(format!(".ai/work-items/active/{id}.contract.json")),
                )
                .unwrap();
                let projection = crate::material_review::material_review_gate_projection(
                    isolated,
                    &contract,
                    &isolated.join(&active),
                )
                .unwrap();
                assert!(
                    projection
                        .effective_unknowns
                        .iter()
                        .any(|code| code == "material_review_receipt_invalid"),
                    "{case} must be rejected specifically for material receipt: {:?}",
                    projection.effective_unknowns
                );
            }
        }
    }

    #[test]
    fn schema_v3_layout_rejects_resealed_archive_tamper_foreign_paths_and_attempt_loss() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let root = root.as_path();
        let id = receipt.work_item_id.as_str();
        let baseline = receipt.post_merge_sync.as_ref().unwrap();
        super::validate_post_merge_layout_stages(root, id, baseline).expect(
            "the recorded fixture passes the complete layout validator before stage mutations",
        );
        let original_head = baseline.sync_pull_request.head_revision.as_str();
        let finish = baseline.finish_revision.as_str();
        let current_m1 = baseline.sync_pull_request.merge_commit.as_deref().unwrap();
        let parents = git(root, &["rev-list", "--parents", "-n", "1", current_m1])
            .split_whitespace()
            .skip(1)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let actual_base = parents[0].as_str();
        let attempt_prefix = format!(".ai/evidence/{id}.verification-attempt.");
        let attempt = git(
            root,
            &[
                "ls-tree",
                "-r",
                "--name-only",
                original_head,
                ".ai/evidence",
            ],
        )
        .lines()
        .find(|path| path.starts_with(&attempt_prefix))
        .expect("fixture contains an immutable verification attempt")
        .to_owned();
        let archive_prefix = format!(".ai/work-items/archive/{id}");

        for case in [
            "source",
            "foreign_archive_path",
            "unknown_artifact",
            "contract",
            "summary",
            "events",
            "report",
            "outcome",
            "deleted_attempt",
            "changed_attempt",
            "verification",
            "runtime_rebinding",
        ] {
            git(root, &["checkout", "--quiet", "--detach", original_head]);
            git(root, &["read-tree", "--reset", "-u", original_head]);
            let path = match case {
                "source" => "seed.txt".to_owned(),
                "foreign_archive_path" => {
                    ".ai/work-items/archive/WI-FOREIGN.summary.json".to_owned()
                }
                "unknown_artifact" => format!("{archive_prefix}.unknown.json"),
                "contract" => format!("{archive_prefix}.contract.json"),
                "summary" => format!("{archive_prefix}.summary.json"),
                "events" => format!("{archive_prefix}.events.jsonl"),
                "report" => format!("{archive_prefix}.task-report.json"),
                "outcome" => format!("{archive_prefix}.outcome.json"),
                "deleted_attempt" | "changed_attempt" => attempt.clone(),
                _ => format!(".ai/evidence/{id}.verification.json"),
            };
            let absolute = root.join(&path);
            if case == "deleted_attempt" {
                std::fs::remove_file(&absolute).unwrap();
            } else if case == "events" {
                let mut bytes = std::fs::read(&absolute).unwrap();
                bytes.extend_from_slice(b"{\"forged\":true}\n");
                std::fs::write(&absolute, bytes).unwrap();
            } else if matches!(case, "source" | "foreign_archive_path" | "unknown_artifact") {
                std::fs::write(&absolute, "unreviewed content\n").unwrap();
            } else {
                let mut value: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&absolute).unwrap()).unwrap();
                match case {
                    "contract" => value["goal"] = "forged Contract goal".into(),
                    "summary" => value["checkpointCount"] = 2.into(),
                    "report" => {
                        value["sections"]["outcomeSummary"][0]["text"] = "forged report".into()
                    }
                    "outcome" => value["acceptanceResults"][0] = "forged acceptance".into(),
                    "verification" => value["passed"] = false.into(),
                    _ => {
                        value["runtimeDigest"] =
                            Digest::sha256_bytes(b"forged runtime").to_string().into()
                    }
                }
                std::fs::write(&absolute, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
            }
            git(root, &["add", "-f", "--", &path]);
            let digest_key = match case {
                "contract" => Some("contractDigest"),
                "summary" => Some("summaryDigest"),
                "events" => Some("eventsDigest"),
                "report" => Some("taskReportDigest"),
                "outcome" => Some("outcomeDigest"),
                _ => None,
            };
            if let Some(key) = digest_key {
                let manifest_path = format!("{archive_prefix}.archive.json");
                let mut manifest: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(root.join(&manifest_path)).unwrap())
                        .unwrap();
                manifest["files"][key] = Digest::sha256_bytes(&std::fs::read(&absolute).unwrap())
                    .to_string()
                    .into();
                std::fs::write(
                    root.join(&manifest_path),
                    serde_json::to_vec_pretty(&manifest).unwrap(),
                )
                .unwrap();
                git(root, &["add", "-f", "--", &manifest_path]);
            }
            let tree = git(root, &["write-tree"]);
            let archive_head = commit_tree_with_parents(
                root,
                &tree,
                &[finish],
                &format!("tampered archive {case}"),
            );
            let merged_tree = git(
                root,
                &["merge-tree", "--write-tree", actual_base, &archive_head],
            );
            let m1 = commit_tree_with_parents(
                root,
                merged_tree.lines().next().unwrap(),
                &[actual_base, &archive_head],
                &format!("synthetic M1 after {case}"),
            );
            let mut sync = baseline.clone();
            sync.sync_pull_request.head_revision = archive_head.clone();
            sync.sync_pull_request.merge_commit = Some(m1.clone());
            sync.archive_revision = archive_head.clone();
            sync.docs_revision = archive_head;
            sync.current_main_revision = m1.clone();
            git(root, &["update-ref", "refs/remotes/origin/main", &m1]);

            let error = super::validate_post_merge_layout_stages(root, id, &sync).unwrap_err();
            let expected = match case {
                "summary" | "events" | "report" | "outcome" => {
                    "exact normalized finish-stage artifact"
                }
                "contract" => "immutable artifact changed",
                "deleted_attempt" => "required final blob is missing",
                "changed_attempt" => "immutable historical blob changed after its stage",
                _ => "stage commit changed paths outside its exact approved set",
            };
            assert!(
                format!("{error:?}").contains(expected),
                "must reject {case} through the complete layout validator, got {error:?}"
            );
        }
    }

    #[test]
    fn schema_v4_rejects_source_sync_observation_selector_role_swap() {
        let (_fixture, root, _worktree, mut receipt, _runtime) =
            recorded_post_merge_layout_fixture(4);
        let sync = receipt.post_merge_sync.as_mut().unwrap();
        let selectors = sync.observation_selectors.as_mut().unwrap();
        std::mem::swap(&mut selectors.source, &mut selectors.sync);
        assert_ne!(sync.source_evidence_digest, sync.sync_evidence_digest);
        let result = super::validate_post_merge_sync_delegated_evidence(
            &root,
            &receipt,
            receipt.post_merge_sync.as_ref().unwrap(),
        );
        assert!(
            result.is_err(),
            "source/sync selectors must retain their exact role/raw bindings"
        );
    }

    #[test]
    fn schema_v4_deleted_head_revalidates_retained_remote_observation() {
        let (fixture, root, worktree, retained, runtime) = recorded_post_merge_layout_fixture(4);
        let id = retained.work_item_id.clone();
        let old_remote = retained
            .post_merge_sync
            .as_ref()
            .unwrap()
            .observation_selectors
            .as_ref()
            .unwrap()
            .remote
            .clone();
        let old_observation_path = root.join(".ai/evidence/observations").join(format!(
            "{id}.{}.observation.json",
            old_remote
                .observation_digest
                .as_str()
                .strip_prefix("sha256:")
                .unwrap()
        ));
        let original_observation_bytes = std::fs::read(&old_observation_path).unwrap();
        let root_receipt_path = super::resource_finalization_decision_path(&root, &id);
        let original_root_bytes = std::fs::read(&root_receipt_path).unwrap();

        git(
            &root,
            &["worktree", "remove", "--force", worktree.to_str().unwrap()],
        );
        git(&root, &["branch", "-D", &retained.branch.name]);
        git(
            &root,
            &[
                "update-ref",
                "-d",
                &format!("refs/remotes/origin/{}", retained.branch.name),
            ],
        );
        std::thread::sleep(std::time::Duration::from_secs(1));
        let collected_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let remote_ref = retained
            .post_merge_sync
            .as_ref()
            .unwrap()
            .remote_branch_ref
            .clone();
        let raw = github_deleted_ref_body(
            "example/ai-cockpit-fixture",
            &remote_ref,
            "v4-absence-after-retained",
            "fixture-user",
            &collected_at,
        );
        let evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: remote_ref,
            origin: format!(
                "https://api.github.com/repos/example/ai-cockpit-fixture/git/ref/heads/{}",
                retained.branch.name
            ),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at,
            digest: Digest::sha256_bytes(&raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: format!(".ai/evidence/external/{id}-remote-deleted.json"),
        };
        let observation = super::super::import_delegated_evidence_observation(
            &root, &id, &evidence, &raw, &runtime,
        )
        .expect("append the fresh absence observation");
        let mut deleted = retained.clone();
        deleted.before = retained.after.clone();
        deleted.after.branch = ResourceFinalizationBranchState::Deleted;
        deleted.after.worktree = ResourceFinalizationWorktreeState::Removed;
        deleted.result.disposition = ResourceFinalizationDisposition::Deleted;
        deleted.timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let sync = deleted.post_merge_sync.as_mut().unwrap();
        sync.remote_branch_state = PostMergeSyncRemoteBranchState::Deleted;
        sync.remote_evidence_digest = evidence.digest;
        sync.observation_selectors.as_mut().unwrap().remote = observation.selector;
        let transition = ResourceFinalizationTransitionReceipt {
            schema_version: 1,
            transition_id: "v4-root-observation-integrity".into(),
            sequence: 1,
            predecessor_receipt_digest: cockpit_protocol::digest_json(
                &serde_json::to_value(&retained).unwrap(),
            )
            .unwrap(),
            governance_append_revision: None,
            receipt: deleted,
        };
        let input = fixture.path().join("deleted-v4-resource-transition.json");
        std::fs::write(&input, serde_json::to_vec_pretty(&transition).unwrap()).unwrap();
        super::record_resource_finalization(&root, &id, &input, &runtime)
            .expect("record the valid Deleted transition after Retained");
        let verified = super::verify_resource_finalization(&root, &id, &runtime)
            .expect("the intact v4 Deleted head verifies end to end");
        assert_eq!(verified["disposition"], "deleted");
        assert_eq!(verified["sequence"], 1);

        std::fs::remove_file(&old_observation_path).unwrap();
        assert!(
            super::verify_resource_finalization(&root, &id, &runtime).is_err(),
            "a Deleted head must not silently lose its Retained root remote observation"
        );
        std::fs::write(&old_observation_path, &original_observation_bytes).unwrap();
        let mut changed: serde_json::Value =
            serde_json::from_slice(&original_observation_bytes).unwrap();
        changed["boundAt"] = (chrono::Utc::now() + chrono::Duration::minutes(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            .into();
        std::fs::write(
            &old_observation_path,
            serde_json::to_vec_pretty(&changed).unwrap(),
        )
        .unwrap();
        assert!(
            super::verify_resource_finalization(&root, &id, &runtime).is_err(),
            "a Deleted head must retain the original root observation receipt bytes"
        );
        assert_eq!(
            std::fs::read(&root_receipt_path).unwrap(),
            original_root_bytes
        );
    }

    #[test]
    fn post_merge_layout_merge_proof_rejects_wrong_base_extra_content_and_conflict() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let baseline = git(root, &["rev-parse", "HEAD"]);
        std::fs::write(root.join("shared.txt"), "baseline\n").unwrap();
        let fork = commit(root, "fork");
        git(root, &["checkout", "-q", "-b", "feature"]);
        std::fs::write(root.join("feature.txt"), "feature\n").unwrap();
        let head = commit(root, "feature");
        git(root, &["checkout", "-q", "--detach", &fork]);
        std::fs::write(root.join("advance.txt"), "main advanced\n").unwrap();
        let base = commit(root, "base advanced");
        git(
            root,
            &["merge", "-q", "--no-ff", &head, "-m", "clean merge"],
        );
        let merge = git(root, &["rev-parse", "HEAD"]);
        super::prove_clean_merge(root, &base, &head, &merge).unwrap();
        assert!(super::prove_clean_merge(root, &baseline, &head, &merge).is_err());
        std::fs::write(root.join("private.txt"), "unreviewed content\n").unwrap();
        git(root, &["add", "private.txt"]);
        git(root, &["commit", "-q", "--amend", "--no-edit"]);
        let tampered = git(root, &["rev-parse", "HEAD"]);
        assert!(super::prove_clean_merge(root, &base, &head, &tampered).is_err());
        git(root, &["checkout", "-q", "--detach", &fork]);
        std::fs::write(root.join("shared.txt"), "base conflict\n").unwrap();
        let conflicting_base = commit(root, "conflicting base");
        git(root, &["checkout", "-q", "--detach", &head]);
        std::fs::write(root.join("shared.txt"), "feature conflict\n").unwrap();
        let conflicting_head = commit(root, "conflicting head");
        let tree = git(root, &["rev-parse", &format!("{merge}^{{tree}}")]);
        let resolved = git(
            root,
            &[
                "commit-tree",
                &tree,
                "-p",
                &conflicting_base,
                "-p",
                &conflicting_head,
                "-m",
                "synthetic resolved conflict fixture",
            ],
        );
        assert!(
            super::prove_clean_merge(root, &conflicting_base, &conflicting_head, &resolved)
                .is_err()
        );
    }

    #[test]
    fn post_merge_layout_absent_projection_rejects_existing_pages_parity_and_active_refs() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9997-layout";
        let baseline = git(root, &["rev-parse", "HEAD"]);
        super::validate_absent_projection(root, id, &baseline).unwrap();
        for path in [
            "docs/work-items/WI-9997-layout.md",
            "docs/reference/reference-parity.md",
            "docs/reference/example.md",
        ] {
            git(root, &["checkout", "-q", "--detach", &baseline]);
            let absolute = root.join(path);
            std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
            std::fs::write(
                &absolute,
                ".ai/work-items/active/WI-9997-layout.contract.json\n| WI-9997 | pending |\n",
            )
            .unwrap();
            let revision = commit(root, "existing documentation, never absent");
            assert!(super::validate_absent_projection(root, id, &revision).is_err());
            std::fs::remove_file(&absolute).unwrap();
            let deleted = commit(root, "cannot disguise old projection as absent");
            super::validate_absent_projection(root, id, &deleted).unwrap();
            assert!(super::validate_absent_projection(root, id, &revision).is_err());
        }
    }

    #[test]
    fn finish_process_projection_rejects_an_unbound_reaped_pid() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let revision = git(root, &["rev-parse", "HEAD"]);
        let id = "WI-990130-synthetic-post-merge-sync";
        let mut expected = serde_json::json!({});
        let observed = serde_json::json!({
            "processCleanup": {
                "schemaVersion": 1,
                "entries": [{
                    "executionId": format!("sha256:{}", "0".repeat(64)),
                    "nodeId": "forged-node",
                    "runtimeDigest": format!("sha256:{}", "1".repeat(64)),
                    "processId": 123,
                    "platform": "macos",
                    "platformIdentity": null,
                    "identityStrength": "numeric_pid_only",
                    "startedAt": "2026-11-04T00:00:00Z",
                    "state": "direct_child_reaped",
                    "directChildReaped": true,
                    "unmanagedDescendantsUnproved": true,
                    "observedAt": "2026-11-04T00:00:01Z",
                    "cleanupUncertainty": null
                }]
            }
        });
        assert!(
            super::reconcile_finish_process_cleanup(root, id, &revision, &mut expected, &observed,)
                .is_err(),
            "a numeric PID without a linked immutable execution cannot claim reaping"
        );
    }

    #[test]
    fn synthetic_archive_manifest_rejects_identity_paths_and_close_boundary_tampering() {
        let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
        let id = &receipt.work_item_id;
        let revision = &receipt.post_merge_sync.as_ref().unwrap().archive_revision;
        let path = format!(".ai/work-items/archive/{id}.archive.json");
        let original = super::git_json(&root, revision, &path).unwrap();
        super::validate_layout_archive_manifest(&root, id, revision, &original)
            .expect("valid synthetic manifest");
        let mut extra_files = original["files"].clone();
        extra_files["unexpectedPath"] = "outside-the-Work-Item.json".into();
        let mut missing_files = original["files"].clone();
        missing_files
            .as_object_mut()
            .unwrap()
            .remove("taskReportMarkdownPath");
        let changes = [
            ("files", extra_files),
            ("files", missing_files),
            ("workItemId", serde_json::json!("WI-foreign")),
            ("closeRequired", serde_json::json!(false)),
            ("state", serde_json::json!("retired")),
            (
                "repositoryId",
                serde_json::json!(Digest::sha256_bytes(b"foreign repository").to_string()),
            ),
            ("protocolVersion", serde_json::json!(2)),
            ("actorProvenance", serde_json::json!("human:forged")),
            ("recordedAt", serde_json::json!("2026-10-13T00:00:00Z")),
            ("createdAt", serde_json::json!("not a timestamp")),
            ("unexpectedMetadata", serde_json::json!(true)),
        ];
        for (key, value) in changes {
            let mut manifest = original.clone();
            manifest[key] = value;
            assert!(
                super::validate_layout_archive_manifest(&root, id, revision, &manifest).is_err(),
                "reject mutated {key}"
            );
        }
    }

    #[test]
    fn post_merge_layout_historical_checkout_pins_byte_preserving_git_configuration() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let revision = git(root, &["rev-parse", "HEAD"]);
        let checkout = super::materialize_git_revision(root, &revision).unwrap();
        assert_eq!(
            checkout.repository,
            std::fs::canonicalize(&checkout.repository).unwrap(),
            "historical consumers must derive paths from the exact canonical root"
        );
        for (key, expected) in [("core.autocrlf", "false"), ("core.longpaths", "true")] {
            let output = Command::new("git")
                .arg("-C")
                .arg(&checkout.repository)
                .args(["config", "--local", "--get", key])
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).trim(),
                expected,
                "historical checkout must explicitly pin {key} without altering global configuration"
            );
        }
    }

    #[test]
    fn post_merge_layout_nested_checkout_uses_local_paths_with_spaces() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let revision = git(root, &["rev-parse", "HEAD"]);
        let first = super::materialize_git_revision(root, &revision).unwrap();
        let checkout_parent = first.repository.parent().expect("checkout parent");
        let long_parent = checkout_parent
            .join("long local path ".repeat(6).trim_end())
            .join("nested path ".repeat(8).trim_end());
        std::fs::create_dir_all(&long_parent).unwrap();
        let spaced = long_parent.join("local repository with spaces");
        std::fs::rename(&first.repository, &spaced).unwrap();
        let canonical = std::fs::canonicalize(&spaced).unwrap();
        assert!(canonical.as_os_str().len() > 260);
        let (cwd, source_argument) = super::historical_clone_location(&canonical).unwrap();
        assert!(source_argument.is_relative());
        assert_eq!(
            std::fs::canonicalize(cwd.join(&source_argument)).unwrap(),
            canonical
        );
        #[cfg(windows)]
        assert!(cwd.as_os_str().len() <= 200);
        let nested = super::materialize_git_revision(&canonical, &revision);
        #[cfg(windows)]
        if nested.is_err() {
            diagnose_long_local_clone(
                &cwd,
                &source_argument,
                &canonical,
                checkout_parent,
                &revision,
            );
        }
        let nested = nested.unwrap();
        assert_eq!(git(&nested.repository, &["rev-parse", "HEAD"]), revision);
        #[cfg(windows)]
        let source_identity = String::from_utf8(
            super::windows_metadata_output(
                &canonical,
                &[
                    std::ffi::OsStr::new("rev-parse"),
                    std::ffi::OsStr::new("HEAD"),
                    std::ffi::OsStr::new("HEAD^{tree}"),
                ],
            )
            .unwrap(),
        )
        .unwrap();
        #[cfg(not(windows))]
        let source_identity = format!(
            "{}\n{}",
            git(&cwd, &["rev-parse", "HEAD"]),
            git(&cwd, &["rev-parse", "HEAD^{tree}"])
        );
        let mut source_lines = source_identity.lines();
        assert_eq!(source_lines.next(), Some(revision.as_str()));
        assert_eq!(
            Some(git(&nested.repository, &["rev-parse", "HEAD^{tree}"])).as_deref(),
            source_lines.next()
        );
        assert_eq!(
            std::fs::read(nested.repository.join("source.txt")).unwrap(),
            std::fs::read(canonical.join("source.txt")).unwrap()
        );
        assert!(
            super::materialize_git_revision(
                std::path::Path::new("ssh://invalid.example/repository"),
                &revision
            )
            .is_err(),
            "remote-looking input must fail local filesystem resolution"
        );
    }

    #[cfg(windows)]
    fn diagnose_long_local_clone(
        cwd: &Path,
        native: &Path,
        source: &Path,
        directory: &Path,
        revision: &str,
    ) {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        let units: Vec<u16> = native
            .as_os_str()
            .encode_wide()
            .map(|unit| {
                if unit == u16::from(b'\\') {
                    u16::from(b'/')
                } else {
                    unit
                }
            })
            .collect();
        let slashes = PathBuf::from(std::ffi::OsString::from_wide(&units));
        assert_eq!(std::fs::canonicalize(cwd.join(&slashes)).unwrap(), source);
        eprintln!(
            "long clone diagnostic: cwd_units={} source_units={} relative_units={} git_head_read={:?}",
            cwd.as_os_str().encode_wide().count(),
            source.as_os_str().encode_wide().count(),
            native.as_os_str().encode_wide().count(),
            std::fs::read(source.join(".git/HEAD")).map(|bytes| bytes.len())
        );
        let report_from = |label: &str, mut command: Command, process_cwd: &Path| {
            let started = std::time::Instant::now();
            command
                .current_dir(process_cwd)
                .stdin(std::process::Stdio::null())
                .env("GIT_TRACE", "1");
            match command.output() {
                Ok(output) => {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    eprintln!(
                        "long clone probe {label}: elapsed_ms={} exit_code={:?} stdout_bytes={} stderr_bytes={} upload_pack_seen={} enter_repo_rejected={} path_too_long={} permission_denied={}",
                        started.elapsed().as_millis(),
                        output.status.code(),
                        output.stdout.len(),
                        output.stderr.len(),
                        stderr.contains("git-upload-pack") || stderr.contains("git upload-pack"),
                        stderr.contains("does not appear to be a git repository"),
                        stderr.contains("Filename too long")
                            || stderr.contains("File name too long"),
                        stderr.contains("Permission denied")
                    );
                    if let Some(fatal) = stderr.lines().find(|line| line.starts_with("fatal:")) {
                        let redacted = fatal
                            .split(char::from(39))
                            .enumerate()
                            .map(|(index, part)| if index % 2 == 0 { part } else { "<path>" })
                            .collect::<Vec<_>>()
                            .join("'");
                        eprintln!("long clone probe {label}: fatal_template={redacted}");
                    }
                    drop(stderr);
                    Some(output)
                }
                Err(error) => {
                    eprintln!(
                        "long clone probe {label}: elapsed_ms={} spawn_error={error:?}",
                        started.elapsed().as_millis()
                    );
                    None
                }
            }
        };
        let report = |label: &str, command: Command| {
            let _ = report_from(label, command, cwd);
        };
        for (label, argument) in [("native", native), ("forward-slash", slashes.as_path())] {
            let mut discover = Command::new("git");
            discover
                .args(["-c", "core.longpaths=true", "-C"])
                .arg(argument)
                .args(["rev-parse", "--absolute-git-dir", "HEAD"]);
            report(&format!("discover-{label}"), discover);
            let mut clone = Command::new("git");
            clone
                .args([
                    "-c",
                    "core.longpaths=true",
                    "clone",
                    "--quiet",
                    "--shared",
                    "--local",
                    "--no-checkout",
                    "--config",
                    "core.autocrlf=false",
                    "--config",
                    "core.longpaths=true",
                    "--",
                ])
                .arg(argument)
                .arg(directory.join(format!("diagnostic-{label}")));
            report(&format!("clone-{label}"), clone);
        }
        for strict in [false, true] {
            let mut upload = Command::new("git");
            upload.args([
                "-c",
                "core.longpaths=true",
                "upload-pack",
                "--stateless-rpc",
                "--advertise-refs",
            ]);
            if strict {
                upload.arg("--strict");
            }
            upload.arg(source.join(".git"));
            report(
                if strict {
                    "upload-pack-strict"
                } else {
                    "upload-pack-default"
                },
                upload,
            );
        }
        let safe_cwd = source
            .ancestors()
            .find(|path| path.as_os_str().len() <= 200)
            .unwrap();
        let git_dir = cwd.join(native).join(".git");
        assert_eq!(
            std::fs::canonicalize(&git_dir).unwrap(),
            source.join(".git")
        );
        eprintln!(
            "long clone bundle geometry: safe_cwd_units={} git_dir_units={}",
            safe_cwd.as_os_str().encode_wide().count(),
            git_dir.as_os_str().encode_wide().count()
        );
        let mut dos_units: Vec<u16> = git_dir.as_os_str().encode_wide().collect();
        if dos_units.starts_with(&[92, 92, 63, 92]) && dos_units.get(5) == Some(&58) {
            dos_units.drain(..4);
        }
        for unit in &mut dos_units {
            if *unit == 92 {
                *unit = 47;
            }
        }
        let dos_git_dir = PathBuf::from(std::ffi::OsString::from_wide(&dos_units));
        assert_eq!(
            std::fs::canonicalize(&dos_git_dir).unwrap(),
            source.join(".git")
        );
        let mut selected_dir = git_dir.clone();
        let mut selected_bare = false;
        let mut source_output = None;
        for (form, locator) in [
            ("verbatim", git_dir.as_path()),
            ("dos", dos_git_dir.as_path()),
        ] {
            for bare in [false, true] {
                let mut metadata = Command::new("git");
                metadata.args(["-c", "core.longpaths=true"]);
                if bare {
                    metadata.arg("--bare");
                }
                metadata
                    .arg("--git-dir")
                    .arg(locator)
                    .args(["rev-parse", "HEAD", "HEAD^{tree}"]);
                let output = report_from(
                    &format!("explicit-metadata-{form}-bare-{bare}"),
                    metadata,
                    safe_cwd,
                );
                if source_output.is_none() && output.as_ref().is_some_and(|o| o.status.success()) {
                    source_output = output;
                    selected_dir = locator.to_path_buf();
                    selected_bare = bare;
                }
            }
        }
        let expected_tree = source_output
            .as_ref()
            .filter(|o| o.status.success())
            .and_then(|o| std::str::from_utf8(&o.stdout).ok())
            .and_then(|s| s.lines().nth(1));
        let source_head_match = source_output
            .as_ref()
            .filter(|o| o.status.success())
            .and_then(|o| std::str::from_utf8(&o.stdout).ok())
            .and_then(|s| s.lines().next())
            == Some(revision);
        eprintln!(
            "long clone bundle source: head_match={source_head_match} tree_read={}",
            expected_tree.is_some()
        );
        let bundle = directory.join("diagnostic-source.bundle");
        let mut create = Command::new("git");
        create.args(["-c", "core.longpaths=true"]);
        if selected_bare {
            create.arg("--bare");
        }
        create
            .arg("--git-dir")
            .arg(&selected_dir)
            .args(["bundle", "create"])
            .arg(&bundle)
            .arg("--all")
            .arg(revision);
        let created = report_from("bundle-create", create, safe_cwd);
        if created.is_some_and(|o| o.status.success()) {
            let target = directory.join("diagnostic-bundle-clone");
            let mut clone = Command::new("git");
            clone
                .args([
                    "-c",
                    "core.longpaths=true",
                    "clone",
                    "--quiet",
                    "--no-checkout",
                    "--config",
                    "core.autocrlf=false",
                    "--config",
                    "core.longpaths=true",
                    "--",
                ])
                .arg(&bundle)
                .arg(&target);
            let cloned = report_from("bundle-clone", clone, safe_cwd);
            if cloned.is_some_and(|o| o.status.success()) {
                let mut checkout = Command::new("git");
                checkout
                    .arg("-C")
                    .arg(&target)
                    .args(["checkout", "--quiet", "--detach"])
                    .arg(revision);
                let checked = report_from("bundle-checkout", checkout, safe_cwd);
                let mut identity = Command::new("git");
                identity
                    .arg("-C")
                    .arg(&target)
                    .args(["rev-parse", "HEAD", "HEAD^{tree}"]);
                let identity = report_from("bundle-identity", identity, safe_cwd);
                let lines = identity
                    .as_ref()
                    .filter(|o| o.status.success())
                    .and_then(|o| std::str::from_utf8(&o.stdout).ok());
                let bytes_match = std::fs::read(target.join("source.txt"))
                    .ok()
                    .zip(std::fs::read(source.join("source.txt")).ok())
                    .is_some_and(|(a, b)| a == b);
                eprintln!(
                    "long clone bundle proof: checkout_ok={} head_match={} tree_match={} bytes_match={bytes_match}",
                    checked.is_some_and(|o| o.status.success()),
                    lines.and_then(|s| s.lines().next()) == Some(revision),
                    expected_tree.is_some()
                        && lines.and_then(|s| s.lines().nth(1)) == expected_tree
                );
            }
        }
    }

    #[test]
    fn post_merge_layout_recipe_comparison_accepts_only_platform_line_endings() {
        assert!(super::analysis_recipe_source_matches(
            b"same recipe\n",
            b"same recipe\r\n"
        ));
        assert!(!super::analysis_recipe_source_matches(
            b"same recipe\n",
            b"changed recipe\r\n"
        ));
        assert!(!super::analysis_recipe_source_matches(
            b"same recipe\n",
            b"same recipe\r"
        ));
    }

    #[test]
    fn post_merge_layout_recipe_projection_keeps_the_writer_boundary_narrow() {
        let baseline = br#"
fn implementation_digest_from_sources() { let _ = "domain-v1"; }
fn analysis_implementation_digest() {}
pub fn record_work_item_material_review() { let _ = format!("old writer"); }
#[cfg(test)]
fn helper_fixture_only() {}
"#;
        assert!(super::analysis_recipe_source_matches(baseline, baseline));
        let writer_body_change = String::from_utf8(baseline.to_vec())
            .unwrap()
            .replace("format!(\"old writer\")", "format!(\"new writer\")");
        assert!(super::analysis_recipe_source_matches(
            baseline,
            writer_body_change.as_bytes()
        ));

        let test_helper_change = String::from_utf8(baseline.to_vec())
            .unwrap()
            .replace("fn helper_fixture_only()", "fn renamed_fixture_helper()");
        assert!(super::analysis_recipe_source_matches(
            baseline,
            test_helper_change.as_bytes()
        ));

        let recipe_change = String::from_utf8(baseline.to_vec())
            .unwrap()
            .replace("domain-v1", "domain-v2");
        assert!(!super::analysis_recipe_source_matches(
            baseline,
            recipe_change.as_bytes()
        ));

        let missing_writer = String::from_utf8(baseline.to_vec())
            .unwrap()
            .replace("record_work_item_material_review", "renamed_writer");
        assert!(!super::analysis_recipe_source_matches(
            baseline,
            missing_writer.as_bytes()
        ));

        let duplicate_writer = format!(
            "{}\npub fn record_work_item_material_review() {{}}\n",
            String::from_utf8(baseline.to_vec()).unwrap()
        );
        assert!(!super::analysis_recipe_source_matches(
            baseline,
            duplicate_writer.as_bytes()
        ));

        let injected_writer_macro = String::from_utf8(baseline.to_vec())
            .unwrap()
            .replace("format!(\"old writer\")", "include!(\"foreign.rs\")");
        assert!(!super::analysis_recipe_source_matches(
            baseline,
            injected_writer_macro.as_bytes()
        ));

        let widened_test_cfg = String::from_utf8(baseline.to_vec()).unwrap().replace(
            "#[cfg(test)]",
            "#[cfg(any(test, feature = \"fixture-test\"))]",
        );
        assert!(!super::analysis_recipe_source_matches(
            baseline,
            widened_test_cfg.as_bytes()
        ));
    }

    #[test]
    fn recipe_projection_rejects_unsupported_production_and_writer_syntax() {
        let baseline = r#"
use crate::require_current_action_admission;
fn implementation_digest_from_sources() { let _ = "domain-v1"; let _ = 1_u32.to_le_bytes(); let _ = "Cargo.lock"; }
fn analysis_implementation_digest() { Digest::sha256_bytes(&hasher.finalize()); }
fn valid_digest() { fields.remove("reviewDiagnostic"); }
pub fn record_work_item_material_review() { let root = fs::canonicalize(root); }
#[cfg(test)]
mod tests { fn fixture() {} }
"#;
        for (before, after) in [
            (".to_le_bytes()", ".to_be_bytes()"),
            ("Cargo.lock", "foreign.lock"),
            (
                "Digest::sha256_bytes(&hasher.finalize())",
                "Digest::sha256_bytes(b\"foreign\")",
            ),
            ("reviewDiagnostic", "foreignDiagnostic"),
            ("fn valid_digest", "fn foreign_valid_digest"),
            (
                "require_current_action_admission;",
                "require_current_action_admission as foreign_admission;",
            ),
            (
                "pub fn record_work_item_material_review",
                "#[foreign_writer_macro]\npub fn record_work_item_material_review",
            ),
            (
                "let root =",
                "#[macro_export] macro_rules! foreign_writer { () => {} } let root =",
            ),
            ("let root =", "include!(\"foreign.rs\"); let root ="),
            ("let root =", "let _ = foreign_writer!(); let root ="),
            (
                "let root =",
                "let _ = format!(\"{}\", { #[macro_export] macro_rules! foreign_writer { () => {} } 0 }); let root =",
            ),
        ] {
            let changed = baseline.replacen(before, after, 1);
            assert_ne!(baseline, changed);
            assert!(
                !super::analysis_recipe_source_matches(baseline.as_bytes(), changed.as_bytes()),
                "unsupported mutation accepted: {after}"
            );
        }
        assert!(!super::analysis_recipe_source_matches(
            baseline.as_bytes(),
            format!("{baseline}\n{{").as_bytes()
        ));
        for ending in ["\n", "\r\n"] {
            let source = baseline.replace('\n', ending);
            let changed = source.replace(
                "#[cfg(test)]",
                "#[cfg(any(test, feature = \"fixture-test\"))]",
            );
            assert!(!super::analysis_recipe_source_matches(
                source.as_bytes(),
                changed.as_bytes()
            ));
        }
        let actual = include_str!("material_review.rs");
        let changed = actual.replacen(
            "comparison_snapshot.head.as_deref() != Some(proof.source_head.as_str())",
            "comparison_snapshot.head.as_deref() == Some(proof.source_head.as_str())",
            1,
        );
        assert_ne!(actual, changed, "current comparison proof must exist");
        assert!(!super::analysis_recipe_source_matches(
            actual.as_bytes(),
            changed.as_bytes()
        ));
    }

    fn github_pull_request_origin(identity: &ResourceFinalizationPullRequestIdentity) -> String {
        format!(
            "https://api.github.com/repos/example/fixture/pulls/{}",
            identity.number
        )
    }

    fn github_pull_request_body(
        identity: &ResourceFinalizationPullRequestIdentity,
        head_ref: &str,
    ) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "number": identity.number,
            "html_url": identity.url,
            "state": "closed",
            "merged": true,
            "merge_commit_sha": identity.merge_commit,
            "head": {
                "ref": head_ref,
                "sha": identity.head_revision,
                "repo": {"full_name": "example/fixture"}
            },
            "base": {
                "ref": identity.base_branch,
                "sha": identity.base_revision,
                "repo": {"full_name": "example/fixture"}
            }
        }))
        .expect("GitHub pull request observation serializes")
    }

    fn github_ref_origin(reference: &str) -> String {
        let branch = reference
            .strip_prefix("refs/heads/")
            .expect("branch ref has refs/heads prefix");
        format!("https://api.github.com/repos/example/fixture/git/ref/heads/{branch}")
    }

    fn github_present_ref_body(reference: &str, sha: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "ref": reference,
            "node_id": "fixture-node",
            "url": "https://api.github.com/repos/example/fixture/git/refs/heads/fixture",
            "object": {
                "sha": sha,
                "type": "commit",
                "url": "https://api.github.com/repos/example/fixture/git/commits/fixture"
            }
        }))
        .expect("GitHub present-ref observation serializes")
    }

    fn github_deleted_ref_body(
        repository: &str,
        reference: &str,
        observation_id: &str,
        principal: &str,
        observed_at: &str,
    ) -> Vec<u8> {
        let branch = reference.strip_prefix("refs/heads/").unwrap();
        serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 1,
            "observationId": observation_id,
            "principal": principal,
            "repository": repository,
            "ref": reference,
            "observedAt": observed_at,
            "accessCheck": {
                "observationId": observation_id,
                "principal": principal,
                "repository": repository,
                "ref": reference,
                "method": "GET",
                "url": format!("https://api.github.com/repos/{repository}/git/matching-refs/heads/{branch}"),
                "httpStatus": 200,
                "nextPageUrl": null,
                "refs": []
            },
            "refQuery": {
                "observationId": observation_id,
                "principal": principal,
                "repository": repository,
                "ref": reference,
                "method": "GET",
                "url": format!("https://api.github.com/repos/{repository}/git/ref/heads/{branch}"),
                "httpStatus": 404,
                "body": {
                    "message": "Not Found",
                    "documentation_url": "https://docs.github.com/rest/git/refs#get-a-reference",
                    "status": "404"
                }
            }
        }))
        .expect("GitHub deleted-ref observation serializes")
    }

    fn deleted_receipt(
        branch: &str,
        worktree: &Path,
        worktree_git_dir: &Path,
        common_dir: &Path,
    ) -> ResourceFinalizationReceipt {
        let revision = "head-1".to_owned();
        let branch = branch.to_owned();
        ResourceFinalizationReceipt {
            schema_version: cockpit_protocol::RESOURCE_FINALIZATION_POST_MERGE_SYNC_SCHEMA_VERSION,
            receipt_id: "receipt-1".into(),
            operation_id: "operation-1".into(),
            repository_id:
                "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            work_item_id: "WI-9997-post-merge-sync-fixture".into(),
            runtime_version: "test-runtime".into(),
            runtime_digest: Digest::sha256_bytes(b"runtime"),
            provider: "github".into(),
            pull_request: ResourceFinalizationPullRequestIdentity {
                number: 9001,
                url: "https://github.com/example/fixture/pull/9001".into(),
                head_revision: "source-head-revision".into(),
                base_branch: "main".into(),
                base_remote: "origin".into(),
                base_revision: "source-base-revision".into(),
                merge_commit: Some("source-merge-commit".into()),
            },
            branch: ResourceFinalizationBranchIdentity {
                name: branch.clone(),
                remote: "origin".into(),
                head_revision: revision.clone(),
            },
            worktree: ResourceFinalizationWorktreeIdentity {
                worktree_id: "worktree-1".into(),
                path: worktree.display().to_string(),
                branch: branch.clone(),
                head_revision: revision,
            },
            before: ResourceFinalizationState {
                pull_request: ResourceFinalizationPullRequestState::Merged,
                branch: ResourceFinalizationBranchState::Present,
                worktree: ResourceFinalizationWorktreeState::Clean,
            },
            after: ResourceFinalizationState {
                pull_request: ResourceFinalizationPullRequestState::Merged,
                branch: ResourceFinalizationBranchState::Deleted,
                worktree: ResourceFinalizationWorktreeState::Removed,
            },
            result: ResourceFinalizationResult {
                disposition: ResourceFinalizationDisposition::Deleted,
                failure_codes: Vec::new(),
                unknown_codes: Vec::new(),
            },
            actor: "human:test".into(),
            authority_source: "test".into(),
            reason: "test deleted post-merge sync resources".into(),
            timestamp: "2026-10-12T00:00:00Z".into(),
            contract_digest: None,
            contract_base_revision: None,
            resource_context: None,
            historical: None,
            post_merge_sync: Some(PostMergeSyncEvidence {
                lifecycle_layout: None,
                documentation: None,
                observation_selectors: None,
                source_pull_request: ResourceFinalizationPullRequestIdentity {
                    number: 9001,
                    url: "https://github.com/example/fixture/pull/9001".into(),
                    head_revision: "source-head-revision".into(),
                    base_branch: "main".into(),
                    base_remote: "origin".into(),
                    base_revision: "source-base-revision".into(),
                    merge_commit: Some("source-merge-commit".into()),
                },
                sync_pull_request: ResourceFinalizationPullRequestIdentity {
                    number: 9002,
                    url: "https://github.com/example/fixture/pull/9002".into(),
                    head_revision: "head-1".into(),
                    base_branch: "main".into(),
                    base_remote: "origin".into(),
                    base_revision: "source-merge-commit".into(),
                    merge_commit: Some("merge-commit".into()),
                },
                source_evidence_digest: Digest::sha256_bytes(b"source"),
                sync_evidence_digest: Digest::sha256_bytes(b"sync"),
                finish_revision: "finish-1".into(),
                archive_revision: "archive-1".into(),
                docs_revision: "head-1".into(),
                current_main_revision: "merge-commit".into(),
                remote_branch_ref: format!("refs/heads/{branch}"),
                remote_branch_state: PostMergeSyncRemoteBranchState::Deleted,
                remote_evidence_digest: Digest::sha256_bytes(b"remote"),
                git_common_dir: common_dir.display().to_string(),
                worktree_git_dir: worktree_git_dir.display().to_string(),
            }),
        }
    }

    fn commit(root: &Path, message: &str) -> String {
        git(root, &["add", "--all"]);
        git(root, &["commit", "-q", "-m", message]);
        git(root, &["rev-parse", "HEAD"])
    }

    fn fixture_attempt_receipt(
        work_item_id: &str,
        bindings: &super::FinishAttemptBindings,
        passed: bool,
        execution_records: serde_json::Value,
        processes_spawned: u64,
        process_spawn_failures: u64,
    ) -> serde_json::Value {
        serde_json::json!({
            "workItemId": work_item_id,
            "repositoryId": bindings.repository_id,
            "runtimeVersion": bindings.runtime_version,
            "runtimeDigest": bindings.runtime_digest.to_string(),
            "results": [{
                "nodeId": "fixture-command",
                "passed": passed,
                "reused": false,
                "protected": false,
                "action": "execute",
                "state": "not_applicable",
                "reason": "reuse_not_configured",
                "receiptId": null,
                "outputDigest": Digest::sha256_bytes(b"fixture output").to_string(),
                "outputTruncated": false,
                "timedOut": false,
                "satisfiedBy": "execution"
            }],
            "executionRecords": execution_records,
            "receiptCandidates": [],
            "nodesPlanned": 1,
            "nodesExecuted": 1,
            "nodesReused": 0,
            "rerunStale": 0,
            "rerunUnknown": 0,
            "protectedNodesExecuted": 0,
            "protectedNodesSkipped": 0,
            "planningElapsedMs": 0,
            "executionElapsedMs": 1,
            "processesSpawned": processes_spawned,
            "maxConcurrentProcesses": processes_spawned,
            "processSpawnFailures": process_spawn_failures,
            "gitCalls": 0,
            "filesRead": 0,
            "filesHashed": 0,
            "elapsedMs": 1,
            "passed": passed
        })
    }

    fn fixture_attempt_command(bindings: &super::FinishAttemptBindings) -> serde_json::Value {
        serde_json::json!({
            "nodeId": "fixture-command",
            "program": "cargo",
            "args": ["test", "--locked", "--package", "cockpit-repository"],
            "scope": ["source.txt"],
            "stage": "task",
            "runner": "local",
            "runtimeDigest": bindings.runtime_digest.to_string(),
            "baseCommit": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "timeoutSeconds": 10,
            "commandDigest": Digest::sha256_bytes(b"fixture command").to_string()
        })
    }

    fn fixture_attempt_value(
        work_item_id: &str,
        bindings: &super::FinishAttemptBindings,
        state: &str,
        passed: bool,
    ) -> serde_json::Value {
        let execution_records = if state == "precondition_rejected" {
            serde_json::json!([])
        } else {
            serde_json::json!([{
                "nodeId": "fixture-command",
                "commandDigest": Digest::sha256_bytes(b"fixture command").to_string(),
                "timeoutSeconds": 10,
                "deadlineMs": 1000,
                "spawned": true,
                "passed": passed,
                "exitCode": if passed { 0 } else { 1 },
                "stdout": "",
                "stderr": "",
                "stdoutTruncated": false,
                "stderrTruncated": false,
                "timedOut": false,
                "elapsedMs": 1
            }])
        };
        let processes_spawned = if state == "precondition_rejected" {
            0
        } else {
            1
        };
        let receipt = if state == "precondition_rejected" {
            serde_json::Value::Null
        } else {
            fixture_attempt_receipt(
                work_item_id,
                bindings,
                passed,
                execution_records.clone(),
                processes_spawned,
                0,
            )
        };
        let mut attempt = serde_json::json!({
            "protocolVersion": 1,
            "schemaVersion": 1,
            "kind": "verification_attempt",
            "state": state,
            "workItemId": work_item_id,
            "repositoryId": bindings.repository_id,
            "runtimeVersion": bindings.runtime_version,
            "runtimeDigest": bindings.runtime_digest.to_string(),
            "contractDigest": bindings.contract_digest.to_string(),
            "contractExecutionScopeDigest": bindings.scope_digest.to_string(),
            "repositorySnapshotDigest": bindings.snapshot_digest.to_string(),
            "commands": [fixture_attempt_command(bindings)],
            "passed": passed,
            "processesSpawned": processes_spawned,
            "executionRecords": execution_records,
            "receipt": receipt,
            "createdAt": "2026-10-12T00:00:00Z"
        });
        if state == "formal_receipt_rejected" {
            attempt["diagnostic"] =
                serde_json::json!({"code": "fixture_rejected", "message": "fixture diagnostic"});
        }
        seal_attempt(&mut attempt);
        attempt
    }

    fn seal_attempt(attempt: &mut serde_json::Value) {
        if let Some(object) = attempt.as_object_mut() {
            object.remove("attemptId");
        }
        let digest = cockpit_protocol::digest_json(&attempt).unwrap();
        attempt["attemptId"] = serde_json::json!(digest.to_string());
    }

    fn attempt_filename_digest(attempt: &serde_json::Value) -> String {
        attempt["attemptId"]
            .as_str()
            .unwrap()
            .strip_prefix("sha256:")
            .unwrap()
            .to_owned()
    }

    fn append_attempt(
        root: &Path,
        work_item_id: &str,
        bindings: &super::FinishAttemptBindings,
    ) -> String {
        let attempt = fixture_attempt_value(work_item_id, bindings, "execution_failed", false);
        let suffix = attempt["attemptId"]
            .as_str()
            .unwrap()
            .strip_prefix("sha256:")
            .unwrap()
            .to_owned();
        let path = root.join(format!(
            ".ai/evidence/{work_item_id}.verification-attempt.{suffix}.json"
        ));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec_pretty(&attempt).unwrap()).unwrap();
        suffix
    }

    fn fixture_finish_bindings(
        root: &Path,
        work_item_id: &str,
    ) -> (String, super::FinishAttemptBindings) {
        let contract_path = root.join(format!(
            ".ai/work-items/active/{work_item_id}.contract.json"
        ));
        std::fs::create_dir_all(contract_path.parent().unwrap()).unwrap();
        let contract = serde_json::json!({"workItemId": work_item_id, "scope": ["source.txt"]});
        std::fs::write(
            &contract_path,
            serde_json::to_vec_pretty(&contract).unwrap(),
        )
        .unwrap();
        let source_head = commit(root, "source Contract");
        let contract_digest = super::super::canonical_contract_digest(&contract).unwrap();
        let scope_digest = cockpit_protocol::digest_json(&serde_json::json!({
            "scope": contract["scope"],
        }))
        .unwrap();
        let bindings = super::FinishAttemptBindings {
            repository_id: super::super::repository_id(root).to_string(),
            contract_digest,
            scope_digest,
            snapshot_digest: Digest::sha256_bytes(b"fixture source snapshot"),
            runtime_version: "test-runtime".into(),
            runtime_digest: Digest::sha256_bytes(b"test runtime"),
        };
        (source_head, bindings)
    }

    fn write_finish_verification(
        root: &Path,
        work_item_id: &str,
        bindings: &super::FinishAttemptBindings,
    ) {
        let evidence = root.join(format!(".ai/evidence/{work_item_id}.verification.json"));
        std::fs::create_dir_all(evidence.parent().unwrap()).unwrap();
        let value = serde_json::json!({
            "passed": true,
            "repositoryId": bindings.repository_id,
            "contractDigest": bindings.contract_digest.to_string(),
            "repositorySnapshotDigest": bindings.snapshot_digest.to_string(),
            "runtimeVersion": bindings.runtime_version,
            "runtimeDigest": bindings.runtime_digest.to_string(),
            "receipt": {
                "passed": true,
                "runtimeVersion": bindings.runtime_version,
                "runtimeDigest": bindings.runtime_digest.to_string()
            }
        });
        std::fs::write(evidence, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    }

    fn post_merge_history_fixture() -> tempfile::TempDir {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "AI Cockpit Tests"]);
        git(root, &["config", "user.email", "tests@example.invalid"]);
        std::fs::write(root.join("source.txt"), "synthetic source\n").unwrap();
        commit(root, "source head");
        fixture
    }

    #[test]
    fn parallel_historical_checkouts_own_distinct_directories() {
        let fixture = post_merge_history_fixture();
        let revision = git(fixture.path(), &["rev-parse", "HEAD"]);
        let barrier = std::sync::Barrier::new(8);
        let checkouts = std::thread::scope(|scope| {
            let handles = (0..8)
                .map(|_| {
                    let root = fixture.path();
                    let revision = &revision;
                    let barrier = &barrier;
                    scope.spawn(move || {
                        barrier.wait();
                        super::materialize_git_revision(root, revision)
                            .expect("each observer owns an isolated checkout")
                    })
                })
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("observer completed"))
                .collect::<Vec<_>>()
        });
        let distinct = checkouts
            .iter()
            .map(|checkout| checkout.repository.clone())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(distinct.len(), checkouts.len());
        let mut checkouts = checkouts.into_iter();
        let first = checkouts.next().expect("first checkout");
        let removed = first
            .repository
            .parent()
            .expect("checkout parent")
            .to_owned();
        assert_eq!(git(&first.repository, &["rev-parse", "HEAD"]), revision);
        drop(first);
        assert!(!removed.exists());
        for other in checkouts {
            assert_eq!(git(&other.repository, &["rev-parse", "HEAD"]), revision);
        }
    }

    fn cutoff_report_archive_stage_fixture(
        id: &str,
        policy_before_finish: bool,
        remove_finish_policy: bool,
    ) -> (tempfile::TempDir, String, String) {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let active = root.join(format!(".ai/work-items/active/{id}"));
        let archive = root.join(format!(".ai/work-items/archive/{id}"));
        std::fs::create_dir_all(active.parent().unwrap()).unwrap();

        let active_reference = format!(".ai/work-items/active/{id}.contract.json");
        let report = serde_json::json!({
            "schemaVersion": 1,
            "usage": {"state": "unknown"},
            "sections": {"evidence": [{"evidenceRefs": [active_reference]}]}
        });
        let report_bytes = serde_json::to_vec_pretty(&report).unwrap();
        let markdown = format!("# Report\n\nEvidence: `{active_reference}`\n").into_bytes();
        let policy = super::super::new_task_outcome_projection_policy(
            &Digest::sha256_bytes(b"fixture repository").to_string(),
            id,
            Digest::sha256_bytes(b"fixture contract"),
            Digest::sha256_bytes(b"fixture source snapshot"),
            "fixture-runtime",
            Digest::sha256_bytes(b"fixture runtime"),
        );
        let policy_value = serde_json::to_value(&policy).unwrap();
        let predecessor_summary = if policy_before_finish {
            serde_json::json!({
                "state": "checkpointed",
                "taskOutcomeProjectionPolicy": policy_value,
                "lifecycleFacts": {}
            })
        } else {
            serde_json::json!({"state": "checkpointed", "lifecycleFacts": {}})
        };
        std::fs::write(
            format!("{}.contract.json", active.display()),
            b"{\"workItemId\":\"fixture\"}\n",
        )
        .unwrap();
        std::fs::write(
            format!("{}.summary.json", active.display()),
            serde_json::to_vec_pretty(&predecessor_summary).unwrap(),
        )
        .unwrap();
        std::fs::write(
            format!("{}.events.jsonl", active.display()),
            format!("{{\"workItemId\":\"{id}\"}}\n"),
        )
        .unwrap();
        commit(root, "persist finish-time projection policy");

        let binding = cockpit_protocol::TaskOutcomeProjectionFinishBinding {
            schema_version: 1,
            projection_policy_digest: cockpit_protocol::digest_json(&policy).unwrap(),
            task_report_json_digest: Digest::sha256_bytes(&report_bytes),
            task_report_markdown_digest: Digest::sha256_bytes(&markdown),
        };
        let finish_summary = if remove_finish_policy {
            serde_json::json!({"state": "finish_ready", "lifecycleFacts": {}})
        } else if policy_before_finish {
            serde_json::json!({
                "state": "finish_ready",
                "taskOutcomeProjectionPolicy": policy_value,
                "lifecycleFacts": {
                    "taskOutcomeProjectionFinishBinding": binding
                }
            })
        } else {
            serde_json::json!({"state": "finish_ready", "lifecycleFacts": {}})
        };
        let outcome = serde_json::json!({
            "taskOutcomeReport": report,
            "taskReportDigest": Digest::sha256_bytes(&report_bytes),
            "taskReportMarkdownDigest": Digest::sha256_bytes(&markdown)
        });
        std::fs::write(
            format!("{}.summary.json", active.display()),
            serde_json::to_vec_pretty(&finish_summary).unwrap(),
        )
        .unwrap();
        std::fs::write(
            format!("{}.outcome.json", active.display()),
            serde_json::to_vec_pretty(&outcome).unwrap(),
        )
        .unwrap();
        std::fs::write(
            format!("{}.task-report.json", active.display()),
            &report_bytes,
        )
        .unwrap();
        std::fs::write(format!("{}.task-report.md", active.display()), &markdown).unwrap();
        let finish = commit(root, "finish with a cutoff-bound report");

        std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
        for suffix in ["contract.json", "summary.json", "events.jsonl"] {
            let source = std::fs::read(format!("{}.{}", active.display(), suffix)).unwrap();
            std::fs::write(
                format!("{}.{}", archive.display(), suffix),
                super::super::normalized_archive_artifact_bytes(suffix, &source, id).unwrap(),
            )
            .unwrap();
        }
        std::fs::write(
            format!("{}.task-report.json", archive.display()),
            &report_bytes,
        )
        .unwrap();
        std::fs::write(format!("{}.task-report.md", archive.display()), &markdown).unwrap();
        let outcome_bytes = std::fs::read(format!("{}.outcome.json", active.display())).unwrap();
        let mut archived_outcome: serde_json::Value = serde_json::from_slice(
            &super::super::normalized_archive_artifact_bytes("outcome.json", &outcome_bytes, id)
                .unwrap(),
        )
        .unwrap();
        if policy_before_finish {
            archived_outcome["taskOutcomeReport"] = report.clone();
        }
        archived_outcome["taskReportDigest"] =
            serde_json::json!(Digest::sha256_bytes(&report_bytes).to_string());
        archived_outcome["taskReportMarkdownDigest"] =
            serde_json::json!(Digest::sha256_bytes(&markdown).to_string());
        std::fs::write(
            format!("{}.outcome.json", archive.display()),
            serde_json::to_vec_pretty(&archived_outcome).unwrap(),
        )
        .unwrap();
        let archive_revision = commit(root, "archive the cutoff-bound report");
        (fixture, finish, archive_revision)
    }

    fn fixture_finish_checkpoint(
        id: &str,
        bindings: &super::FinishAttemptBindings,
        state: &str,
    ) -> serde_json::Value {
        let attempt = fixture_attempt_value(id, bindings, "execution_completed", true);
        let mut value = serde_json::json!({});
        for key in [
            "protocolVersion",
            "schemaVersion",
            "workItemId",
            "repositoryId",
            "runtimeVersion",
            "runtimeDigest",
            "contractDigest",
            "contractExecutionScopeDigest",
            "repositorySnapshotDigest",
            "commands",
            "createdAt",
        ] {
            value[key] = attempt[key].clone();
        }
        value["state"] = state.into();
        value["passed"] = false.into();
        value["postExecutionIdentityValidated"] = false.into();
        let mut receipt = attempt["receipt"].clone();
        for key in [
            "workItemId",
            "repositoryId",
            "runtimeVersion",
            "runtimeDigest",
        ] {
            receipt.as_object_mut().unwrap().remove(key);
        }
        receipt["timeoutSeconds"] = 10.into();
        if matches!(state, "run_prepared" | "run_completed" | "interrupted") {
            value["kind"] = "verification_run_checkpoint".into();
            value["runId"] = Digest::sha256_bytes(b"native fixture run")
                .to_string()
                .into();
            let command = &mut value["commands"][0];
            command["plannedNode"] = serde_json::json!({
                "nodeId": command["nodeId"],
                "program": command["program"],
                "args": command["args"],
                "timeoutSeconds": command["timeoutSeconds"],
                "identityBinding": {
                    "commandDigest": command["commandDigest"],
                    "repositoryId": bindings.repository_id,
                    "repositorySnapshotDigest": bindings.snapshot_digest.to_string(),
                    "runtimeDigest": bindings.runtime_digest.to_string(),
                    "profileDigest": null
                },
                "dependencies": [],
                "action": "execute",
                "state": "unknown",
                "reason": "local_store_or_identity_unknown",
                "receiptId": null,
                "bindingMismatches": [],
                "satisfiedBy": "execution",
                "planningElapsedMs": 0,
                "localNodeReuseReason": "local_store_or_identity_unknown",
                "reuseAuthorization": "fresh_required_by_native_observation"
            });
            if state == "run_completed" {
                let mut parent = attempt.clone();
                parent["runId"] = value["runId"].clone();
                seal_attempt(&mut parent);
                value["parentAttemptId"] = parent["attemptId"].clone();
            } else if state == "interrupted" {
                value["completedNodes"] = serde_json::json!(["fixture-command"]);
                value["completedReceipts"] = serde_json::json!([receipt]);
                value["unavailableNodes"] = serde_json::json!([]);
                value["unstartedNodes"] = serde_json::json!([]);
                value["diagnostic"] = serde_json::json!({
                    "phase": "post_execution", "message": "native observation unavailable"
                });
            }
        } else {
            value["kind"] = "verification_execution_checkpoint".into();
            value["executionId"] = Digest::sha256_bytes(b"native fixture execution")
                .to_string()
                .into();
            value["executionRecords"] = serde_json::json!([]);
            value["processesSpawned"] = 0.into();
            value["receipt"] = serde_json::Value::Null;
            if state == "node_execution_completed" {
                value["executionRecords"] = receipt["executionRecords"].clone();
                value["processesSpawned"] = receipt["processesSpawned"].clone();
                value["receipt"] = receipt;
            } else if state == "execution_outcome_unavailable" {
                value["processesSpawned"] = serde_json::Value::Null;
                value["diagnostic"] = serde_json::json!({
                    "code": "executor_outcome_unavailable", "message": "native worker unavailable"
                });
            }
        }
        seal_finish_checkpoint(&mut value);
        value
    }

    fn seal_finish_checkpoint(value: &mut serde_json::Value) {
        value.as_object_mut().unwrap().remove("checkpointId");
        value["checkpointId"] = serde_json::json!(cockpit_protocol::digest_json(value).unwrap());
    }

    fn finish_checkpoint_filename_digest(value: &serde_json::Value) -> String {
        value["checkpointId"]
            .as_str()
            .unwrap()
            .strip_prefix("sha256:")
            .unwrap()
            .to_owned()
    }

    #[test]
    fn post_merge_sync_finish_history_accepts_native_diagnostic_checkpoint_commits() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9970-post-merge-sync-fixture";
        let (source, bindings) = fixture_finish_bindings(root, id);
        for state in [
            "run_prepared",
            "execution_prepared",
            "node_execution_completed",
            "run_completed",
        ] {
            let value = fixture_finish_checkpoint(id, &bindings, state);
            let suffix = finish_checkpoint_filename_digest(&value);
            let path = root.join(format!(
                ".ai/evidence/{id}.verification-attempt.{suffix}.json"
            ));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
            commit(root, state);
        }
        let mut parent = fixture_attempt_value(id, &bindings, "execution_completed", true);
        parent["runId"] = Digest::sha256_bytes(b"native fixture run")
            .to_string()
            .into();
        seal_attempt(&mut parent);
        let suffix = attempt_filename_digest(&parent);
        let path = root.join(format!(
            ".ai/evidence/{id}.verification-attempt.{suffix}.json"
        ));
        std::fs::write(path, serde_json::to_vec_pretty(&parent).unwrap()).unwrap();
        commit(
            root,
            "append the actual successful run parent after its checkpoint",
        );
        write_finish_verification(root, id, &bindings);
        let evidence_path = root.join(format!(".ai/evidence/{id}.verification.json"));
        let mut formal: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&evidence_path).unwrap()).unwrap();
        formal["receipt"] = parent["receipt"].clone();
        std::fs::write(evidence_path, serde_json::to_vec_pretty(&formal).unwrap()).unwrap();
        let finish = commit(root, "finish after native diagnostic commits");
        super::validate_finish_attempt_history(root, id, &source, &finish, &finish)
            .expect("native checkpoint commits remain validated immutable history");
        let completed = fixture_finish_checkpoint(id, &bindings, "run_completed");
        for key in ["parentAttemptId", "runId"] {
            let mut forged = completed.clone();
            forged[key] = Digest::sha256_bytes(b"unrelated run parent")
                .to_string()
                .into();
            seal_finish_checkpoint(&mut forged);
            assert!(
                super::validate_finish_checkpoint_parent(
                    root, &finish, &finish, &forged, id, &bindings
                )
                .is_err(),
                "a terminal diagnostic must resolve an actual matching successful parent: {key}"
            );
        }
    }

    #[test]
    fn post_merge_sync_finish_checkpoint_accepts_native_states_without_claiming_success() {
        let fixture = post_merge_history_fixture();
        let id = "WI-9971-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(fixture.path(), id);
        for state in [
            "run_prepared",
            "run_completed",
            "interrupted",
            "execution_prepared",
            "node_execution_completed",
            "execution_outcome_unavailable",
        ] {
            let value = fixture_finish_checkpoint(id, &bindings, state);
            assert_eq!(value["passed"], false);
            assert_eq!(value["postExecutionIdentityValidated"], false);
            assert!(
                super::finish_attempt_matches(
                    &value,
                    &finish_checkpoint_filename_digest(&value),
                    id,
                    &bindings
                ),
                "native {state} checkpoint"
            );
        }
        let mut reused = fixture_finish_checkpoint(id, &bindings, "node_execution_completed");
        reused["receipt"]
            .as_object_mut()
            .unwrap()
            .remove("executionRecords");
        reused["executionRecords"] = serde_json::Value::Null;
        reused["processesSpawned"] = 0.into();
        for key in [
            "nodesExecuted",
            "processesSpawned",
            "maxConcurrentProcesses",
            "executionElapsedMs",
        ] {
            reused["receipt"][key] = 0.into();
        }
        reused["receipt"]["nodesReused"] = 1.into();
        reused["receipt"]["results"][0]["reused"] = true.into();
        reused["receipt"]["results"][0]["action"] = "reuse".into();
        reused["receipt"]["results"][0]["state"] = "fresh".into();
        reused["receipt"]["results"][0]["satisfiedBy"] = "reused_receipt".into();
        reused["receipt"]["results"][0]["reason"] = "fresh_exact_binding".into();
        reused["receipt"]["results"][0]["receiptId"] =
            Digest::sha256_bytes(b"native fixture reuse")
                .to_string()
                .into();
        seal_finish_checkpoint(&mut reused);
        assert!(
            super::finish_attempt_matches(
                &reused,
                &finish_checkpoint_filename_digest(&reused),
                id,
                &bindings
            ),
            "native pure reuse omits receipt records and copies null to its checkpoint"
        );
        for spawned in [true, false] {
            let mut failed = fixture_finish_checkpoint(id, &bindings, "node_execution_completed");
            failed["receipt"]["passed"] = false.into();
            failed["receipt"]["results"][0]["passed"] = false.into();
            failed["receipt"]["executionRecords"][0]["passed"] = false.into();
            failed["receipt"]["executionRecords"][0]["spawned"] = spawned.into();
            failed["receipt"]["executionRecords"][0]["exitCode"] = if spawned {
                1.into()
            } else {
                serde_json::Value::Null
            };
            failed["receipt"]["processesSpawned"] = u64::from(spawned).into();
            failed["receipt"]["processSpawnFailures"] = u64::from(!spawned).into();
            failed["executionRecords"] = failed["receipt"]["executionRecords"].clone();
            failed["processesSpawned"] = failed["receipt"]["processesSpawned"].clone();
            seal_finish_checkpoint(&mut failed);
            assert!(
                super::finish_attempt_matches(
                    &failed,
                    &finish_checkpoint_filename_digest(&failed),
                    id,
                    &bindings
                ),
                "native failed observation with spawned={spawned}"
            );
        }
        for unavailable in [true, false] {
            let mut interrupted = fixture_finish_checkpoint(id, &bindings, "interrupted");
            interrupted["completedNodes"] = serde_json::json!([]);
            interrupted["completedReceipts"] = serde_json::json!([]);
            if unavailable {
                interrupted["unavailableNodes"] = serde_json::json!([{
                    "nodeId": "fixture-command", "executionState": "unknown", "diagnostic": "worker unavailable"
                }]);
            } else {
                interrupted["unstartedNodes"] = serde_json::json!(["fixture-command"]);
            }
            seal_finish_checkpoint(&mut interrupted);
            assert!(
                super::finish_attempt_matches(
                    &interrupted,
                    &finish_checkpoint_filename_digest(&interrupted),
                    id,
                    &bindings
                ),
                "native interrupted partition with unavailable={unavailable}"
            );
        }
    }

    #[test]
    fn post_merge_sync_finish_checkpoint_rejects_resealed_identity_and_header_forgery() {
        let fixture = post_merge_history_fixture();
        let id = "WI-9972-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(fixture.path(), id);
        for state in [
            "run_prepared",
            "run_completed",
            "execution_prepared",
            "node_execution_completed",
        ] {
            let valid = fixture_finish_checkpoint(id, &bindings, state);
            assert!(!super::finish_attempt_matches(
                &valid,
                &"0".repeat(64),
                id,
                &bindings
            ));
            let mut unsealed = valid.clone();
            unsealed["createdAt"] = "2026-10-13T00:00:00Z".into();
            assert!(!super::finish_attempt_matches(
                &unsealed,
                &finish_checkpoint_filename_digest(&unsealed),
                id,
                &bindings
            ));
            for (pointer, bad) in [
                ("/kind", serde_json::json!("unknown_checkpoint")),
                ("/state", serde_json::json!("execution_completed")),
                ("/protocolVersion", serde_json::json!(2)),
                ("/schemaVersion", serde_json::json!(2)),
                ("/workItemId", serde_json::json!("WI-0000-wrong")),
                (
                    "/repositoryId",
                    serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
                ),
                ("/runtimeVersion", serde_json::json!("wrong")),
                (
                    "/runtimeDigest",
                    serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
                ),
                (
                    "/contractDigest",
                    serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
                ),
                (
                    "/contractExecutionScopeDigest",
                    serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
                ),
                (
                    "/repositorySnapshotDigest",
                    serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
                ),
                ("/createdAt", serde_json::json!("invalid")),
                ("/passed", serde_json::json!(true)),
                ("/postExecutionIdentityValidated", serde_json::json!(true)),
                ("/commands/0/timeoutSeconds", serde_json::json!(0)),
                ("/commands/0/commandDigest", serde_json::json!("invalid")),
                (
                    "/commands/0/runtimeDigest",
                    serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
                ),
                ("/commands/0/args", serde_json::json!([1])),
            ] {
                let mut forged = valid.clone();
                *forged.pointer_mut(pointer).unwrap() = bad;
                seal_finish_checkpoint(&mut forged);
                assert!(
                    !super::finish_attempt_matches(
                        &forged,
                        &finish_checkpoint_filename_digest(&forged),
                        id,
                        &bindings
                    ),
                    "reject {state} mutation {pointer}"
                );
            }
            let mut invalid_id = valid.clone();
            invalid_id[if state.starts_with("run_") {
                "runId"
            } else {
                "executionId"
            }] = "invalid".into();
            seal_finish_checkpoint(&mut invalid_id);
            assert!(!super::finish_attempt_matches(
                &invalid_id,
                &finish_checkpoint_filename_digest(&invalid_id),
                id,
                &bindings
            ));
            let mut invalid_digest = valid.clone();
            invalid_digest["checkpointId"] = "invalid".into();
            assert!(!super::finish_attempt_matches(
                &invalid_digest,
                &"0".repeat(64),
                id,
                &bindings
            ));
            let mut forged = valid.clone();
            forged["attemptId"] = Digest::sha256_bytes(b"forged attempt").to_string().into();
            seal_finish_checkpoint(&mut forged);
            assert!(!super::finish_attempt_matches(
                &forged,
                &finish_checkpoint_filename_digest(&forged),
                id,
                &bindings
            ));
        }
    }

    #[test]
    fn post_merge_sync_finish_checkpoint_rejects_resealed_state_and_receipt_forgery() {
        let fixture = post_merge_history_fixture();
        let id = "WI-9973-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(fixture.path(), id);
        let completed = fixture_finish_checkpoint(id, &bindings, "node_execution_completed");
        for (pointer, bad) in [
            ("/processesSpawned", serde_json::json!(0)),
            (
                "/executionRecords/0/commandDigest",
                serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
            ),
            ("/receipt/nodesPlanned", serde_json::json!(2)),
            ("/receipt/nodesExecuted", serde_json::json!(0)),
            ("/receipt/nodesReused", serde_json::json!(1)),
            ("/receipt/processesSpawned", serde_json::json!(0)),
            ("/receipt/processSpawnFailures", serde_json::json!(1)),
            ("/receipt/maxConcurrentProcesses", serde_json::json!(2)),
            ("/receipt/rerunUnknown", serde_json::json!(1)),
            ("/receipt/protectedNodesExecuted", serde_json::json!(1)),
            ("/receipt/results/0/nodeId", serde_json::json!("undeclared")),
            ("/receipt/results/0/passed", serde_json::json!(false)),
            ("/receipt/timeoutSeconds", serde_json::json!(11)),
        ] {
            let mut forged = completed.clone();
            *forged.pointer_mut(pointer).unwrap() = bad;
            seal_finish_checkpoint(&mut forged);
            assert!(
                !super::finish_attempt_matches(
                    &forged,
                    &finish_checkpoint_filename_digest(&forged),
                    id,
                    &bindings
                ),
                "reject completed mutation {pointer}"
            );
        }
        for (key, bad) in [
            (
                "commandDigest",
                serde_json::json!(Digest::sha256_bytes(b"wrong command").to_string()),
            ),
            ("timeoutSeconds", serde_json::json!(11)),
            ("exitCode", serde_json::json!(1)),
            ("spawned", serde_json::json!(false)),
            ("timedOut", serde_json::json!(true)),
            ("stdout", serde_json::json!("not hex")),
        ] {
            let mut forged = completed.clone();
            forged["executionRecords"][0][key] = bad.clone();
            forged["receipt"]["executionRecords"][0][key] = bad;
            seal_finish_checkpoint(&mut forged);
            assert!(
                !super::finish_attempt_matches(
                    &forged,
                    &finish_checkpoint_filename_digest(&forged),
                    id,
                    &bindings
                ),
                "matching duplicated records still must be native execution facts: {key}"
            );
        }
        let mut wrong_raw_identity = completed.clone();
        wrong_raw_identity["receipt"]["repositoryId"] =
            Digest::sha256_bytes(b"wrong repository").to_string().into();
        seal_finish_checkpoint(&mut wrong_raw_identity);
        assert!(!super::finish_attempt_matches(
            &wrong_raw_identity,
            &finish_checkpoint_filename_digest(&wrong_raw_identity),
            id,
            &bindings
        ));
        let mut wrong_plan = fixture_finish_checkpoint(id, &bindings, "run_prepared");
        wrong_plan["commands"][0]["plannedNode"]["identityBinding"]["commandDigest"] =
            Digest::sha256_bytes(b"wrong plan").to_string().into();
        seal_finish_checkpoint(&mut wrong_plan);
        assert!(!super::finish_attempt_matches(
            &wrong_plan,
            &finish_checkpoint_filename_digest(&wrong_plan),
            id,
            &bindings
        ));
        for state in [
            "run_prepared",
            "run_completed",
            "execution_prepared",
            "execution_outcome_unavailable",
        ] {
            let mut forged = fixture_finish_checkpoint(id, &bindings, state);
            forged["receipt"] = completed["receipt"].clone();
            forged["executionRecords"] = completed["executionRecords"].clone();
            forged["processesSpawned"] = 1.into();
            seal_finish_checkpoint(&mut forged);
            assert!(
                !super::finish_attempt_matches(
                    &forged,
                    &finish_checkpoint_filename_digest(&forged),
                    id,
                    &bindings
                ),
                "reject fabricated records on {state}"
            );
        }
        let interrupted = fixture_finish_checkpoint(id, &bindings, "interrupted");
        for (key, bad) in [
            ("completedNodes", serde_json::json!([])),
            ("unstartedNodes", serde_json::json!(["fixture-command"])),
            (
                "unavailableNodes",
                serde_json::json!([{"nodeId":"undeclared", "executionState":"unknown", "diagnostic":"unavailable"}]),
            ),
            (
                "diagnostic",
                serde_json::json!({"phase":"", "message":"unavailable"}),
            ),
        ] {
            let mut forged = interrupted.clone();
            forged[key] = bad;
            seal_finish_checkpoint(&mut forged);
            assert!(
                !super::finish_attempt_matches(
                    &forged,
                    &finish_checkpoint_filename_digest(&forged),
                    id,
                    &bindings
                ),
                "reject interrupted mutation {key}"
            );
        }
    }

    #[test]
    fn post_merge_sync_finish_history_accepts_only_append_only_attempt_commits() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let work_item_id = "WI-9999-post-merge-sync-fixture";
        let (source_head, bindings) = fixture_finish_bindings(root, work_item_id);
        append_attempt(root, work_item_id, &bindings);
        commit(root, "append failed verification attempt");
        std::fs::write(root.join("finish-evidence.txt"), "finish\n").unwrap();
        write_finish_verification(root, work_item_id, &bindings);
        let finish = commit(root, "finish");
        super::validate_finish_attempt_history(root, work_item_id, &source_head, &finish, &finish)
            .expect(
                "a Runtime execution_failed attempt may be appended before a successful finish",
            );
    }

    #[test]
    fn post_merge_sync_finish_history_rejects_even_reverted_intermediate_product_changes() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let work_item_id = "WI-9998-post-merge-sync-fixture";
        let (source_head, bindings) = fixture_finish_bindings(root, work_item_id);
        append_attempt(root, work_item_id, &bindings);
        commit(root, "append failed verification attempt");
        std::fs::write(root.join("product.txt"), "temporary product change\n").unwrap();
        commit(root, "unexpected product change");
        git(root, &["rm", "-q", "product.txt"]);
        commit(root, "revert product change");
        std::fs::write(root.join("finish-evidence.txt"), "finish\n").unwrap();
        write_finish_verification(root, work_item_id, &bindings);
        let finish = commit(root, "finish");
        assert!(
            super::validate_finish_attempt_history(
                root,
                work_item_id,
                &source_head,
                &finish,
                &finish
            )
            .is_err(),
            "reverting an intermediate product change must not erase it from the reviewed history"
        );
    }

    #[test]
    fn post_merge_sync_finish_attempts_bind_contract_snapshot_runtime_and_receipt() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9991-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(root, id);
        let valid = fixture_attempt_value(id, &bindings, "execution_failed", false);
        assert!(super::finish_attempt_matches(
            &valid,
            &attempt_filename_digest(&valid),
            id,
            &bindings,
        ));
        let precondition = fixture_attempt_value(id, &bindings, "precondition_rejected", false);
        assert!(super::finish_attempt_matches(
            &precondition,
            &attempt_filename_digest(&precondition),
            id,
            &bindings,
        ));

        let mut spawn_failure = valid.clone();
        spawn_failure["executionRecords"][0]["spawned"] = false.into();
        spawn_failure["executionRecords"][0]["exitCode"] = serde_json::Value::Null;
        spawn_failure["receipt"]["executionRecords"] = spawn_failure["executionRecords"].clone();
        spawn_failure["processesSpawned"] = 0.into();
        spawn_failure["receipt"]["processesSpawned"] = 0.into();
        spawn_failure["receipt"]["processSpawnFailures"] = 1.into();
        spawn_failure["receipt"]["maxConcurrentProcesses"] = 1.into();
        seal_attempt(&mut spawn_failure);
        assert!(
            super::finish_attempt_matches(
                &spawn_failure,
                &attempt_filename_digest(&spawn_failure),
                id,
                &bindings,
            ),
            "a typed failed spawn must be retained as an unspawned execution record"
        );

        let mut wrong_contract = valid.clone();
        wrong_contract["contractDigest"] =
            serde_json::json!(Digest::sha256_bytes(b"other contract").to_string());
        seal_attempt(&mut wrong_contract);
        assert!(!super::finish_attempt_matches(
            &wrong_contract,
            &attempt_filename_digest(&wrong_contract),
            id,
            &bindings,
        ));

        let mut wrong_snapshot = valid.clone();
        wrong_snapshot["repositorySnapshotDigest"] =
            serde_json::json!(Digest::sha256_bytes(b"other snapshot").to_string());
        seal_attempt(&mut wrong_snapshot);
        assert!(!super::finish_attempt_matches(
            &wrong_snapshot,
            &attempt_filename_digest(&wrong_snapshot),
            id,
            &bindings,
        ));

        let mut wrong_runtime = valid.clone();
        wrong_runtime["runtimeDigest"] =
            serde_json::json!(Digest::sha256_bytes(b"other runtime").to_string());
        seal_attempt(&mut wrong_runtime);
        assert!(!super::finish_attempt_matches(
            &wrong_runtime,
            &attempt_filename_digest(&wrong_runtime),
            id,
            &bindings,
        ));

        let mut spawned_without_command = valid.clone();
        spawned_without_command["commands"] = serde_json::json!([]);
        seal_attempt(&mut spawned_without_command);
        assert!(
            !super::finish_attempt_matches(
                &spawned_without_command,
                &attempt_filename_digest(&spawned_without_command),
                id,
                &bindings,
            ),
            "a spawned execution record must resolve to a declared command"
        );

        let mut missing_command_id = valid.clone();
        missing_command_id["commands"][0]
            .as_object_mut()
            .unwrap()
            .remove("nodeId");
        seal_attempt(&mut missing_command_id);
        assert!(!super::finish_attempt_matches(
            &missing_command_id,
            &attempt_filename_digest(&missing_command_id),
            id,
            &bindings,
        ));

        let mut missing_command_digest = valid.clone();
        missing_command_digest["commands"][0]
            .as_object_mut()
            .unwrap()
            .remove("commandDigest");
        seal_attempt(&mut missing_command_digest);
        assert!(!super::finish_attempt_matches(
            &missing_command_digest,
            &attempt_filename_digest(&missing_command_digest),
            id,
            &bindings,
        ));

        let mut mismatched_command_digest = valid.clone();
        mismatched_command_digest["commands"][0]["commandDigest"] =
            Digest::sha256_bytes(b"another command").to_string().into();
        seal_attempt(&mut mismatched_command_digest);
        assert!(
            !super::finish_attempt_matches(
                &mismatched_command_digest,
                &attempt_filename_digest(&mismatched_command_digest),
                id,
                &bindings,
            ),
            "execution records must bind the exact declared command digest"
        );

        let mut wrong_spawned_count = valid.clone();
        wrong_spawned_count["processesSpawned"] = 0.into();
        wrong_spawned_count["receipt"]["processesSpawned"] = 0.into();
        seal_attempt(&mut wrong_spawned_count);
        assert!(!super::finish_attempt_matches(
            &wrong_spawned_count,
            &attempt_filename_digest(&wrong_spawned_count),
            id,
            &bindings,
        ));

        let mut mismatched_result = valid.clone();
        mismatched_result["receipt"]["results"][0]["passed"] = true.into();
        seal_attempt(&mut mismatched_result);
        assert!(!super::finish_attempt_matches(
            &mismatched_result,
            &attempt_filename_digest(&mismatched_result),
            id,
            &bindings,
        ));

        let mut duplicate_command_id = valid.clone();
        let duplicate = duplicate_command_id["commands"][0].clone();
        duplicate_command_id["commands"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        seal_attempt(&mut duplicate_command_id);
        assert!(
            !super::finish_attempt_matches(
                &duplicate_command_id,
                &attempt_filename_digest(&duplicate_command_id),
                id,
                &bindings,
            ),
            "the command index must reject duplicate node IDs"
        );

        let mut duplicate_execution_id = valid.clone();
        let duplicate = duplicate_execution_id["executionRecords"][0].clone();
        duplicate_execution_id["executionRecords"]
            .as_array_mut()
            .unwrap()
            .push(duplicate.clone());
        duplicate_execution_id["receipt"]["executionRecords"] =
            duplicate_execution_id["executionRecords"].clone();
        duplicate_execution_id["receipt"]["processesSpawned"] = 2.into();
        duplicate_execution_id["processesSpawned"] = 2.into();
        duplicate_execution_id["receipt"]["processSpawnFailures"] = 0.into();
        duplicate_execution_id["receipt"]["nodesExecuted"] = 2.into();
        duplicate_execution_id["receipt"]["maxConcurrentProcesses"] = 2.into();
        seal_attempt(&mut duplicate_execution_id);
        assert!(
            !super::finish_attempt_matches(
                &duplicate_execution_id,
                &attempt_filename_digest(&duplicate_execution_id),
                id,
                &bindings,
            ),
            "the execution history must reject duplicate node IDs"
        );

        let mut wrong_receipt = valid.clone();
        wrong_receipt["receipt"]["runtimeDigest"] =
            serde_json::json!(Digest::sha256_bytes(b"foreign receipt runtime").to_string());
        seal_attempt(&mut wrong_receipt);
        assert!(!super::finish_attempt_matches(
            &wrong_receipt,
            &attempt_filename_digest(&wrong_receipt),
            id,
            &bindings,
        ));

        let mut invalid_state = valid;
        invalid_state["state"] = serde_json::json!("execution_completed");
        seal_attempt(&mut invalid_state);
        assert!(!super::finish_attempt_matches(
            &invalid_state,
            &attempt_filename_digest(&invalid_state),
            id,
            &bindings,
        ));
    }

    #[test]
    fn post_merge_sync_finish_attempt_rejects_passed_non_reused_result_without_execution_record() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9981-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(root, id);
        let mut attempt = fixture_attempt_value(id, &bindings, "execution_completed", true);
        attempt["executionRecords"] = serde_json::json!([]);
        attempt["receipt"]["executionRecords"] = serde_json::json!([]);
        attempt["receipt"]["nodesExecuted"] = 0.into();
        attempt["receipt"]["processesSpawned"] = 0.into();
        attempt["receipt"]["maxConcurrentProcesses"] = 0.into();
        attempt["processesSpawned"] = 0.into();
        seal_attempt(&mut attempt);

        assert!(
            !super::finish_attempt_matches(
                &attempt,
                &attempt_filename_digest(&attempt),
                id,
                &bindings,
            ),
            "every passed non-reused result must have one matching execution record"
        );
    }

    #[test]
    fn post_merge_sync_finish_attempt_rejects_passed_record_with_nonzero_exit_code() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9982-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(root, id);
        let mut attempt = fixture_attempt_value(id, &bindings, "execution_failed", false);
        attempt["state"] = "execution_completed".into();
        attempt["passed"] = true.into();
        attempt["receipt"]["passed"] = true.into();
        attempt["receipt"]["results"][0]["passed"] = true.into();
        attempt["executionRecords"][0]["passed"] = true.into();
        attempt["receipt"]["executionRecords"][0]["passed"] = true.into();
        seal_attempt(&mut attempt);

        assert!(
            !super::finish_attempt_matches(
                &attempt,
                &attempt_filename_digest(&attempt),
                id,
                &bindings,
            ),
            "a passed record must be spawned, successful, and not timed out"
        );
    }

    #[test]
    fn post_merge_sync_finish_attempt_preserves_spawned_observer_failure_without_exit_code() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9983-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(root, id);
        let mut attempt = fixture_attempt_value(id, &bindings, "execution_failed", false);
        attempt["executionRecords"][0]["exitCode"] = serde_json::Value::Null;
        attempt["receipt"]["executionRecords"][0]["exitCode"] = serde_json::Value::Null;
        seal_attempt(&mut attempt);

        assert!(
            super::finish_attempt_matches(
                &attempt,
                &attempt_filename_digest(&attempt),
                id,
                &bindings,
            ),
            "a process observer failure can be spawned but have no exit code"
        );
    }

    #[test]
    fn post_merge_sync_finish_attempt_preserves_success_with_truncated_output() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9984-post-merge-sync-fixture";
        let (_, bindings) = fixture_finish_bindings(root, id);
        let mut attempt = fixture_attempt_value(id, &bindings, "execution_completed", true);
        attempt["executionRecords"][0]["stdoutTruncated"] = true.into();
        attempt["receipt"]["executionRecords"][0]["stdoutTruncated"] = true.into();
        attempt["receipt"]["results"][0]["outputTruncated"] = true.into();
        seal_attempt(&mut attempt);

        assert!(
            super::finish_attempt_matches(
                &attempt,
                &attempt_filename_digest(&attempt),
                id,
                &bindings,
            ),
            "successful execution remains valid when captured output is truncated"
        );
    }

    #[test]
    fn post_merge_sync_historical_json_is_read_from_the_committed_revision() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let path = ".ai/evidence/WI-9996-post-merge-sync-fixture.verification.json";
        let absolute = root.join(path);
        std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
        std::fs::write(&absolute, br#"{"passed":false}"#).unwrap();
        let revision = commit(root, "commit immutable verification evidence");
        std::fs::write(&absolute, br#"{"passed":true}"#).unwrap();

        let historical = super::git_json(root, &revision, path).expect("read committed JSON blob");
        assert_eq!(historical["passed"], serde_json::json!(false));
        let checkout = super::materialize_git_revision(root, &revision)
            .expect("materialize an isolated historical checkout");
        let materialized = std::fs::read_to_string(checkout.repository.join(path)).unwrap();
        assert!(materialized.contains("false"));
        assert!(!materialized.contains("true"));
    }

    #[test]
    fn post_merge_sync_current_archive_must_match_the_selected_archive_commit() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9992-post-merge-sync-fixture";
        let archive = root.join(format!(".ai/work-items/archive/{id}"));
        std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
        for (suffix, contents) in [
            (
                "contract.json",
                b"{\"workItemId\":\"fixture\"}\n".as_slice(),
            ),
            ("summary.json", b"summary\n".as_slice()),
            ("outcome.json", b"outcome\n".as_slice()),
            ("task-report.json", b"report\n".as_slice()),
            ("task-report.md", b"report markdown\n".as_slice()),
            ("events.jsonl", b"event\n".as_slice()),
            ("archive.json", b"manifest\n".as_slice()),
        ] {
            std::fs::write(format!("{}.{}", archive.display(), suffix), contents).unwrap();
        }
        let archive_revision = commit(root, "select archive identity");
        super::validate_current_archive_matches_revision(root, id, &archive_revision)
            .expect("live archive records match their immutable archive commit");

        std::fs::write(
            format!("{}.summary.json", archive.display()),
            b"self-consistent replacement summary\n",
        )
        .unwrap();
        assert!(
            super::validate_current_archive_matches_revision(root, id, &archive_revision).is_err(),
            "a self-consistent replacement archive set cannot replace the selected commit blobs"
        );
    }

    #[test]
    fn post_merge_sync_archive_stage_requires_exact_normalized_finish_bytes() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9994-post-merge-sync-fixture";
        let active = root.join(format!(".ai/work-items/active/{id}"));
        std::fs::create_dir_all(active.parent().unwrap()).unwrap();
        let repository_id = format!("sha256:{}", "a".repeat(64));
        std::fs::write(
            root.join(".ai/agent-interface.json"),
            serde_json::to_vec(&serde_json::json!({"repositoryId": repository_id})).unwrap(),
        )
        .unwrap();
        std::fs::write(
            format!("{}.contract.json", active.display()),
            serde_json::to_vec(&serde_json::json!({
                "repositoryId": repository_id, "workItemId": id, "state": "implementation_active"
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            format!("{}.summary.json", active.display()),
            b"{\"state\":\"checkpointed\",\"lifecycleFacts\":{}}\n",
        )
        .unwrap();
        commit(root, "legacy checkpoint without a projection policy");
        for (suffix, bytes) in [
            ("outcome.json", b"{}\n".as_slice()),
            (
                "summary.json",
                b"{\"state\":\"finish_ready\",\"lifecycleFacts\":{}}\n".as_slice(),
            ),
            ("task-report.json", b"{}\n".as_slice()),
            ("task-report.md", b"report\n".as_slice()),
            ("events.jsonl", b"event\n".as_slice()),
        ] {
            std::fs::write(format!("{}.{}", active.display(), suffix), bytes).unwrap();
        }
        let finish = commit(root, "finish stage");

        let archive = root.join(format!(".ai/work-items/archive/{id}"));
        std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
        for suffix in [
            "contract.json",
            "summary.json",
            "task-report.json",
            "task-report.md",
            "events.jsonl",
        ] {
            let bytes = std::fs::read(format!("{}.{}", active.display(), suffix)).unwrap();
            std::fs::write(
                format!("{}.{}", archive.display(), suffix),
                super::super::normalized_archive_artifact_bytes(suffix, &bytes, id).unwrap(),
            )
            .unwrap();
        }
        let report = std::fs::read(format!("{}.task-report.json", archive.display())).unwrap();
        let markdown = std::fs::read(format!("{}.task-report.md", archive.display())).unwrap();
        let mut outcome = serde_json::json!({});
        outcome["taskReportDigest"] = serde_json::json!(Digest::sha256_bytes(&report).to_string());
        outcome["taskReportMarkdownDigest"] =
            serde_json::json!(Digest::sha256_bytes(&markdown).to_string());
        std::fs::write(
            format!("{}.outcome.json", archive.display()),
            serde_json::to_vec_pretty(&outcome).unwrap(),
        )
        .unwrap();
        let write_manifest = || {
            let mut files = serde_json::Map::new();
            for (field, suffix) in [
                ("contract", "contract.json"),
                ("summary", "summary.json"),
                ("events", "events.jsonl"),
                ("outcome", "outcome.json"),
                ("taskReport", "task-report.json"),
                ("taskReportMarkdown", "task-report.md"),
            ] {
                let path = format!(".ai/work-items/archive/{id}.{suffix}");
                let bytes = std::fs::read(root.join(&path)).unwrap();
                files.insert(format!("{field}Path"), path.into());
                files.insert(
                    format!("{field}Digest"),
                    Digest::sha256_bytes(&bytes).to_string().into(),
                );
            }
            let manifest =
                serde_json::json!({"workItemId": id, "state": "archived", "files": files});
            std::fs::write(
                format!("{}.archive.json", archive.display()),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();
        };
        for suffix in [
            "contract.json",
            "summary.json",
            "events.jsonl",
            "outcome.json",
            "task-report.json",
            "task-report.md",
        ] {
            std::fs::remove_file(format!("{}.{suffix}", active.display())).unwrap();
        }
        write_manifest();
        let archive_revision = commit(root, "archive stage");
        super::validate_archive_stage_bytes(root, id, &finish, &archive_revision)
            .expect("archive stage may copy the exact normal form of finish-stage artifacts");
        super::validate_local_archive_transition(root, id, &finish, &archive_revision)
            .expect("accept the exact two-commit archive transition");

        std::fs::write(
            format!("{}.summary.json", archive.display()),
            b"substituted summary\n",
        )
        .unwrap();
        write_manifest();
        let substituted_archive =
            commit(root, "tamper with archived summary and update its digest");
        let error =
            super::validate_local_archive_transition(root, id, &finish, &substituted_archive)
                .expect_err("a new digest does not authorize changing archived history");
        assert!(
            error
                .to_string()
                .contains("archive-stage summary.json bytes"),
            "{error}"
        );
        assert!(
            super::validate_archive_stage_bytes(root, id, &finish, &substituted_archive).is_err(),
            "an archive manifest cannot authorize a substituted archived summary blob"
        );
    }

    #[test]
    fn post_merge_sync_archive_stage_preserves_cutoff_bound_embedded_report_bytes() {
        let id = "WI-9997-post-merge-sync-fixture";
        let (fixture, finish, archive_revision) =
            cutoff_report_archive_stage_fixture(id, true, false);
        let root = fixture.path();
        super::validate_archive_stage_bytes(root, id, &finish, &archive_revision)
            .expect("the archived embedded report must preserve the exact frozen finish bytes");
    }

    #[test]
    fn post_merge_sync_legacy_archive_stage_normalizes_embedded_report_references() {
        let id = "WI-9996-post-merge-sync-fixture";
        let (fixture, finish, archive_revision) =
            cutoff_report_archive_stage_fixture(id, false, false);
        super::validate_archive_stage_bytes(fixture.path(), id, &finish, &archive_revision)
            .expect("fixed legacy projection keeps the historical normalized archive references");
    }

    #[test]
    fn post_merge_sync_archive_stage_rejects_policy_removal_before_finish() {
        let id = "WI-9995-post-merge-sync-fixture";
        let (fixture, finish, archive_revision) =
            cutoff_report_archive_stage_fixture(id, true, true);
        let error =
            super::validate_archive_stage_bytes(fixture.path(), id, &finish, &archive_revision)
                .expect_err("a policy-bound predecessor cannot be reclassified as legacy");
        assert!(
            format!("{error:?}").contains("removed"),
            "expected a policy removal diagnostic, got {error:?}"
        );
    }

    #[test]
    fn post_merge_sync_document_projection_preserves_pending_state() {
        let id = "WI-9995-post-merge-sync-fixture";
        let old_digest = Digest::sha256_bytes(b"old contract");
        let archive_digest = Digest::sha256_bytes(b"archived contract");
        let before = format!(
            "---\ntitle: Fixture\nworkItemId: {id}\nstatus: in_progress\nlastVerifiedBy: {id}\ncontractDigest: {old_digest}\n---\n\nThis page projects the active [{id} Contract](../../.ai/work-items/active/{id}.contract.json), bound to `{old_digest}`. Runtime records remain authoritative.\n"
        );
        let after = format!(
            "---\ntitle: Fixture\nworkItemId: {id}\nstatus: in_progress\nlastVerifiedBy: {id}\ncontractDigest: {archive_digest}\n---\n\nThis page projects the archived [{id} Contract](../../.ai/work-items/archive/{id}.contract.json), bound to `{archive_digest}`. Runtime records remain authoritative.\n"
        );
        super::validate_work_item_document_projection(
            Path::new("/synthetic/repository"),
            id,
            "",
            &archive_digest,
            &before,
            &after,
        )
        .expect("the archived Contract link and digest may change while the page stays pending");

        let premature_terminal = after.replace("status: in_progress", "status: implemented");
        assert!(
            super::validate_work_item_document_projection(
                Path::new("/synthetic/repository"),
                id,
                "",
                &archive_digest,
                &before,
                &premature_terminal,
            )
            .is_err(),
            "documentation projection must reject premature terminal status"
        );

        let changed_body = after.replace("Runtime records remain authoritative.", "unrelated edit");
        assert!(
            super::validate_work_item_document_projection(
                Path::new("/synthetic/repository"),
                id,
                "",
                &archive_digest,
                &before,
                &changed_body,
            )
            .is_err()
        );
    }

    #[test]
    fn post_merge_sync_docs_projection_accepts_pending_archive_and_rejects_other_row_changes() {
        let fixture = post_merge_history_fixture();
        let root = fixture.path();
        let id = "WI-9993-post-merge-sync-fixture";
        let archive = root.join(format!(".ai/work-items/archive/{id}.contract.json"));
        std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
        let contract = serde_json::json!({"workItemId": id, "scope": ["source.txt"]});
        std::fs::write(&archive, serde_json::to_vec_pretty(&contract).unwrap()).unwrap();
        let archive_digest = super::super::canonical_contract_digest(&contract).unwrap();
        let old_digest = Digest::sha256_bytes(b"active contract digest");
        for (suffix, status, active_label) in [
            (
                "",
                "In progress → Implemented after verified close",
                "active",
            ),
            (".zh-CN", "进行中 → 验证关闭后已实现", "当前"),
            (".ja", "進行中 → 検証済みクローズ後に実装済み", "active な"),
        ] {
            let parity = root.join(format!("docs/reference/reference-parity{suffix}.md"));
            std::fs::create_dir_all(parity.parent().unwrap()).unwrap();
            let before_evidence = format!(
                "[Work Item](../work-items/{id}{suffix}.md); {active_label} Contract `.ai/work-items/active/{id}.contract.json` (`{old_digest}`); planned archive `.ai/work-items/archive/{id}.contract.json`; planned verification `.ai/evidence/{id}.verification.json`; planned finalization `.ai/decisions/{id}.finalize.json`; planned close `.ai/decisions/{id}.close.json`."
            );
            std::fs::write(
                parity,
                format!("| Work Item | Status | Evidence |\n| --- | --- | --- |\n| WI-9993 | {status} | {before_evidence} |\n| WI-8888 | Unrelated | unchanged |\n"),
            )
            .unwrap();
            let document = root.join(format!("docs/work-items/{id}{suffix}.md"));
            std::fs::create_dir_all(document.parent().unwrap()).unwrap();
            let (before_label, before_digest_text) = match suffix {
                ".zh-CN" => ("当前", "，绑定摘要"),
                ".ja" => ("active な", " に結び付いています。"),
                _ => ("active", ", bound to"),
            };
            let body = match suffix {
                ".zh-CN" => format!(
                    "本页投影{before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json){before_digest_text} `{old_digest}`。Runtime records remain authoritative.\n"
                ),
                ".ja" => format!(
                    "このページは {before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json) の投影であり、`{old_digest}`{before_digest_text}Runtime records remain authoritative.\n"
                ),
                _ => format!(
                    "This page projects the {before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json){before_digest_text} `{old_digest}`. Runtime records remain authoritative.\n"
                ),
            };
            std::fs::write(
                document,
                format!("---\ntitle: Fixture\nworkItemId: {id}\nstatus: in_progress\nlastVerifiedBy: {id}\ncontractDigest: {old_digest}\n---\n\n{body}"),
            )
            .unwrap();
        }
        let archive_revision = commit(root, "archive projection source");
        for (suffix, status) in [
            ("", "In progress → Implemented after verified close"),
            (".zh-CN", "进行中 → 验证关闭后已实现"),
            (".ja", "進行中 → 検証済みクローズ後に実装済み"),
        ] {
            let parity = root.join(format!("docs/reference/reference-parity{suffix}.md"));
            let mut current = std::fs::read_to_string(&parity).unwrap();
            let work_item = format!("[Work Item](../work-items/{id}{suffix}.md)");
            let new_evidence = match suffix {
                ".zh-CN" => format!(
                    "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); 验证 `.ai/evidence/{id}.verification.json` 已通过；归档 `.ai/work-items/archive/{id}.archive.json` 已记录；provider 最终化 `.ai/decisions/{id}.finalize.json` 和真人 close `.ai/decisions/{id}.close.json` 仍待完成."
                ),
                ".ja" => format!(
                    "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); verification `.ai/evidence/{id}.verification.json` は検証済み; archive `.ai/work-items/archive/{id}.archive.json` は記録済み; provider finalization `.ai/decisions/{id}.finalize.json` と human close `.ai/decisions/{id}.close.json` は未完了."
                ),
                _ => format!(
                    "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); verification `.ai/evidence/{id}.verification.json` is verified; archive `.ai/work-items/archive/{id}.archive.json` is recorded; provider finalization `.ai/decisions/{id}.finalize.json` and human close `.ai/decisions/{id}.close.json` remain pending."
                ),
            };
            let old_row = current
                .lines()
                .find(|line| line.starts_with("| WI-9993 |"))
                .expect("target fixture row exists");
            let new_row = format!("| WI-9993 | {status} | {new_evidence} |");
            current = current.replace(old_row, &new_row);
            std::fs::write(&parity, current).unwrap();
            let document = root.join(format!("docs/work-items/{id}{suffix}.md"));
            let mut current = std::fs::read_to_string(&document).unwrap();
            let target = format!("../../.ai/work-items/active/{id}.contract.json");
            let archive_target = format!("../../.ai/work-items/archive/{id}.contract.json");
            current = current.replace(&target, &archive_target);
            let (old_label, new_label) = match suffix {
                ".zh-CN" => ("当前 [", "已归档的 ["),
                ".ja" => (" active な [", "アーカイブ済みの ["),
                _ => ("active [", "archived ["),
            };
            current = current.replace(old_label, new_label);
            current = current.replace(&old_digest.to_string(), &archive_digest.to_string());
            std::fs::write(document, current).unwrap();
            let row = format!("| WI-9993 | {status} | ");
            assert!(std::fs::read_to_string(parity).unwrap().contains(&row));
        }
        let docs_revision = commit(root, "sync pending archive documentation");
        super::validate_documentation_projection(root, id, &archive_revision, &docs_revision)
            .expect("the real archive-pending-close projection must pass in all languages");

        let parity = root.join("docs/reference/reference-parity.md");
        let current = std::fs::read_to_string(&parity).unwrap().replace(
            "WI-8888 | Unrelated | unchanged",
            "WI-8888 | Unrelated | changed",
        );
        std::fs::write(parity, current).unwrap();
        let tampered_docs = commit(root, "change unrelated parity row");
        assert!(
            super::validate_documentation_projection(root, id, &archive_revision, &tampered_docs)
                .is_err(),
            "documentation projection must reject unrelated Work Item row changes"
        );
    }

    #[test]
    fn schema_v2_first_root_must_be_retained() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path();
        let common = root.join(".git");
        let worktree = root.join("target-worktree");
        let worktree_git_dir = root.join(".git/worktrees/target-worktree");
        let deleted = deleted_receipt(
            "codex/test-post-merge-sync",
            &worktree,
            &worktree_git_dir,
            &common,
        );
        let deleted_digest =
            cockpit_protocol::digest_json(&serde_json::to_value(&deleted).unwrap()).unwrap();
        assert!(
            super::resolve_resource_finalization_head_from_observed(
                root,
                &deleted.work_item_id,
                deleted.clone(),
                PathBuf::from(".ai/decisions/root.json"),
                deleted_digest,
                Vec::new(),
            )
            .is_err(),
            "a schema-v2 Deleted receipt cannot masquerade as the canonical root"
        );

        let mut retained = deleted;
        retained.result.disposition = ResourceFinalizationDisposition::Retained;
        retained.after.branch = ResourceFinalizationBranchState::Present;
        retained.after.worktree = ResourceFinalizationWorktreeState::Clean;
        retained
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_branch_state = PostMergeSyncRemoteBranchState::Present;
        let digest =
            cockpit_protocol::digest_json(&serde_json::to_value(&retained).unwrap()).unwrap();
        let retained_work_item_id = retained.work_item_id.clone();
        super::resolve_resource_finalization_head_from_observed(
            root,
            &retained_work_item_id,
            retained,
            PathBuf::from(".ai/decisions/root.json"),
            digest,
            Vec::new(),
        )
        .expect("a schema-v2 Retained receipt is a valid first root");
    }

    #[test]
    fn post_merge_sync_requires_imported_provider_assurance_without_upgrading_evidence() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path();
        let output = Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .expect("git init starts");
        assert!(output.success());
        git(root, &["config", "user.name", "AI Cockpit Tests"]);
        git(root, &["config", "user.email", "tests@example.invalid"]);
        std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
        git(root, &["add", "tracked.txt"]);
        git(root, &["commit", "-q", "-m", "fixture baseline"]);
        super::super::attach(root).expect("attach fixture repository");
        super::super::start_work_item(
            root,
            "WI-9997-post-merge-sync-fixture",
            "bind post-merge evidence",
            "test the delegated evidence trust boundary",
            &[".ai/**".into()],
        )
        .expect("start Work Item for evidence binding");
        let runtime = RuntimeContext {
            runtime_version: "test-runtime".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"test-runtime"),
        };
        let collect_time = (chrono::Utc::now() - chrono::Duration::seconds(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let common_dir = super::git_common_dir(root).unwrap();
        let mut receipt = deleted_receipt(
            "codex/test-post-merge-sync",
            &fixture.path().join("target-worktree"),
            &fixture.path().join(".git/worktrees/target-worktree"),
            &common_dir,
        );
        receipt.timestamp = (chrono::Utc::now() + chrono::Duration::minutes(2))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let post_merge_sync = receipt.post_merge_sync.as_ref().unwrap().clone();
        let remote_reference = post_merge_sync.remote_branch_ref.clone();
        let mut retained_root = receipt.clone();
        retained_root.result.disposition = ResourceFinalizationDisposition::Retained;
        retained_root.after.branch = ResourceFinalizationBranchState::Present;
        retained_root.after.worktree = ResourceFinalizationWorktreeState::Clean;
        retained_root.timestamp = (chrono::Utc::now() - chrono::Duration::seconds(60))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        retained_root
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_branch_state = PostMergeSyncRemoteBranchState::Present;
        let retained_root_path =
            super::resource_finalization_decision_path(root, "WI-9997-post-merge-sync-fixture");
        std::fs::create_dir_all(retained_root_path.parent().unwrap()).unwrap();
        std::fs::write(
            &retained_root_path,
            serde_json::to_vec_pretty(&retained_root).unwrap(),
        )
        .unwrap();
        let imports = [
            (
                "source",
                post_merge_sync.source_pull_request.url.clone(),
                github_pull_request_origin(&post_merge_sync.source_pull_request),
                github_pull_request_body(&post_merge_sync.source_pull_request, "source"),
                AssuranceLevel::ProviderVerified,
            ),
            (
                "sync",
                post_merge_sync.sync_pull_request.url.clone(),
                github_pull_request_origin(&post_merge_sync.sync_pull_request),
                github_pull_request_body(&post_merge_sync.sync_pull_request, &receipt.branch.name),
                AssuranceLevel::ProviderVerified,
            ),
            (
                "remote",
                remote_reference.clone(),
                github_ref_origin(&remote_reference),
                github_deleted_ref_body(
                    "example/fixture",
                    &remote_reference,
                    "observation-1",
                    "fixture-user",
                    &collect_time,
                ),
                AssuranceLevel::ProviderVerified,
            ),
        ];
        let mut digests = Vec::new();
        for (name, subject, origin, raw, assurance) in imports {
            let evidence = DelegatedEvidence {
                provider: "github".into(),
                subject,
                origin,
                assurance,
                collected_at: collect_time.clone(),
                digest: Digest::sha256_bytes(&raw),
                validity: EvidenceValidity::Valid,
                raw_evidence_ref: format!(".ai/evidence/external/sync-fixture-{name}.json"),
            };
            super::super::import_delegated_evidence(
                root,
                "WI-9997-post-merge-sync-fixture",
                &evidence,
                &raw,
                &runtime,
            )
            .expect("import delegated evidence");
            digests.push(evidence.digest);
        }
        {
            let sync = receipt.post_merge_sync.as_mut().unwrap();
            sync.source_evidence_digest = digests[0].clone();
            sync.sync_evidence_digest = digests[1].clone();
            sync.remote_evidence_digest = digests[2].clone();
        }
        super::validate_post_merge_sync_delegated_evidence(
            root,
            &receipt,
            receipt.post_merge_sync.as_ref().unwrap(),
        )
        .expect("structured provider facts must match both PR identities and exact ref state");

        let import_remote = |name: &str, raw: Vec<u8>, collected_at: String| {
            let evidence = DelegatedEvidence {
                provider: "github".into(),
                subject: remote_reference.clone(),
                origin: github_ref_origin(&remote_reference),
                assurance: AssuranceLevel::ProviderVerified,
                collected_at,
                digest: Digest::sha256_bytes(&raw),
                validity: EvidenceValidity::Valid,
                raw_evidence_ref: format!(".ai/evidence/external/sync-fixture-{name}.json"),
            };
            super::super::import_delegated_evidence(
                root,
                "WI-9997-post-merge-sync-fixture",
                &evidence,
                &raw,
                &runtime,
            )
            .expect("import remote observation fixture");
            evidence.digest
        };

        let mut permission_denied: serde_json::Value =
            serde_json::from_slice(&github_deleted_ref_body(
                "example/fixture",
                &remote_reference,
                "permission-404",
                "fixture-user",
                &collect_time,
            ))
            .unwrap();
        permission_denied["accessCheck"]["httpStatus"] = serde_json::json!(404);
        let permission_digest = import_remote(
            "permission-404",
            serde_json::to_vec(&permission_denied).unwrap(),
            collect_time.clone(),
        );
        let mut permission_receipt = receipt.clone();
        permission_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_evidence_digest = permission_digest;
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &permission_receipt,
                permission_receipt.post_merge_sync.as_ref().unwrap(),
            )
            .is_err(),
            "a permission-denied 404 cannot prove that an accessible exact ref is absent"
        );

        retained_root.timestamp = (chrono::Utc::now() - chrono::Duration::minutes(12))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        std::fs::write(
            &retained_root_path,
            serde_json::to_vec_pretty(&retained_root).unwrap(),
        )
        .unwrap();
        let stale_time = (chrono::Utc::now() - chrono::Duration::minutes(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut stale_replay: serde_json::Value = serde_json::from_slice(&github_deleted_ref_body(
            "example/fixture",
            &remote_reference,
            "observation-1",
            "fixture-user",
            &stale_time,
        ))
        .unwrap();
        stale_replay["accessCheck"]["refs"] = serde_json::json!([
            {"ref": format!("{remote_reference}/nested"), "object": {"sha": "child"}}
        ]);
        let stale_digest = import_remote(
            "stale-replay-rehashed",
            serde_json::to_vec(&stale_replay).unwrap(),
            stale_time,
        );
        let mut stale_receipt = receipt.clone();
        stale_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_evidence_digest = stale_digest;
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &stale_receipt,
                stale_receipt.post_merge_sync.as_ref().unwrap(),
            )
            .is_err(),
            "rehashing a replayed observation cannot refresh its timestamp"
        );

        let future_time = (chrono::Utc::now() + chrono::Duration::minutes(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let future_digest = import_remote(
            "future-observation",
            github_deleted_ref_body(
                "example/fixture",
                &remote_reference,
                "future-observation",
                "fixture-user",
                &future_time,
            ),
            future_time,
        );
        let mut future_receipt = receipt.clone();
        future_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_evidence_digest = future_digest;
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &future_receipt,
                future_receipt.post_merge_sync.as_ref().unwrap(),
            )
            .is_err(),
            "a future-dated provider observation cannot authorize deletion"
        );

        let arbitrary_pr = b"source PR metadata";
        let arbitrary_pr_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: post_merge_sync.source_pull_request.url.clone(),
            origin: github_pull_request_origin(&post_merge_sync.source_pull_request),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collect_time.clone(),
            digest: Digest::sha256_bytes(arbitrary_pr),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/sync-fixture-arbitrary-pr.json".into(),
        };
        super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &arbitrary_pr_evidence,
            arbitrary_pr,
            &runtime,
        )
        .expect("arbitrary bytes remain digest-bound but must not become semantic proof");
        let mut arbitrary_pr_receipt = receipt.clone();
        arbitrary_pr_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .source_evidence_digest = arbitrary_pr_evidence.digest;
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &arbitrary_pr_receipt,
                arbitrary_pr_receipt.post_merge_sync.as_ref().unwrap(),
            )
            .is_err(),
            "arbitrary provider-verified text must not assert a merged source PR"
        );

        let mut wrong_pr_value: serde_json::Value = serde_json::from_slice(
            &github_pull_request_body(&post_merge_sync.source_pull_request, "source"),
        )
        .unwrap();
        wrong_pr_value["head"]["sha"] = serde_json::json!("different-source-head");
        let wrong_pr_bytes = serde_json::to_vec(&wrong_pr_value).unwrap();
        let wrong_pr_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: post_merge_sync.source_pull_request.url.clone(),
            origin: github_pull_request_origin(&post_merge_sync.source_pull_request),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collect_time.clone(),
            digest: Digest::sha256_bytes(&wrong_pr_bytes),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/sync-fixture-wrong-source-head.json".into(),
        };
        super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &wrong_pr_evidence,
            &wrong_pr_bytes,
            &runtime,
        )
        .expect("wrong-head GitHub response remains raw imported evidence");
        let mut wrong_pr_receipt = receipt.clone();
        wrong_pr_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .source_evidence_digest = wrong_pr_evidence.digest;
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &wrong_pr_receipt,
                wrong_pr_receipt.post_merge_sync.as_ref().unwrap(),
            )
            .is_err(),
            "ProviderVerified metadata cannot override a mismatched PR head SHA in the raw body"
        );

        let arbitrary_remote = b"remote branch metadata";
        let arbitrary_remote_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: remote_reference.clone(),
            origin: github_ref_origin(&remote_reference),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collect_time.clone(),
            digest: Digest::sha256_bytes(arbitrary_remote),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/sync-fixture-arbitrary-remote.json".into(),
        };
        super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &arbitrary_remote_evidence,
            arbitrary_remote,
            &runtime,
        )
        .expect("arbitrary ref bytes remain digest-bound");
        let mut arbitrary_remote_receipt = receipt.clone();
        arbitrary_remote_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_evidence_digest = arbitrary_remote_evidence.digest;
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &arbitrary_remote_receipt,
                arbitrary_remote_receipt.post_merge_sync.as_ref().unwrap(),
            )
            .is_err(),
            "arbitrary provider-verified text must not assert an absent remote ref"
        );

        let present_remote = github_present_ref_body(&remote_reference, "head-1");
        let present_remote_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: remote_reference.clone(),
            origin: github_ref_origin(&remote_reference),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collect_time.clone(),
            digest: Digest::sha256_bytes(&present_remote),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/sync-fixture-present-remote.json".into(),
        };
        super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &present_remote_evidence,
            &present_remote,
            &runtime,
        )
        .expect("present ref observation imports as raw provider evidence");
        let mut deleted_from_present_receipt = receipt.clone();
        deleted_from_present_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_evidence_digest = present_remote_evidence.digest.clone();
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &deleted_from_present_receipt,
                deleted_from_present_receipt
                    .post_merge_sync
                    .as_ref()
                    .unwrap(),
            )
            .is_err(),
            "a present ref with any SHA must not authorize Deleted"
        );
        let wrong_sha = github_present_ref_body(&remote_reference, "wrong-sha");
        let wrong_sha_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: remote_reference.clone(),
            origin: github_ref_origin(&remote_reference),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collect_time.clone(),
            digest: Digest::sha256_bytes(&wrong_sha),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/sync-fixture-wrong-sha.json".into(),
        };
        super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &wrong_sha_evidence,
            &wrong_sha,
            &runtime,
        )
        .expect("wrong-SHA observation imports as raw provider evidence");
        let mut present_from_wrong_sha_receipt = receipt.clone();
        present_from_wrong_sha_receipt.result.disposition =
            ResourceFinalizationDisposition::Retained;
        present_from_wrong_sha_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_branch_state = PostMergeSyncRemoteBranchState::Present;
        present_from_wrong_sha_receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .remote_evidence_digest = wrong_sha_evidence.digest;
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &present_from_wrong_sha_receipt,
                present_from_wrong_sha_receipt
                    .post_merge_sync
                    .as_ref()
                    .unwrap(),
            )
            .is_err(),
            "Present must bind the exact expected branch head SHA"
        );

        let raw = b"self-declared source metadata";
        let evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: "https://github.com/example/fixture/pull/9001".into(),
            origin: "https://api.github.com/pulls/9001".into(),
            assurance: AssuranceLevel::SelfDeclared,
            collected_at: collect_time,
            digest: Digest::sha256_bytes(raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/sync-fixture-self-declared.json".into(),
        };
        let imported = super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &evidence,
            raw,
            &runtime,
        )
        .expect("import SelfDeclared evidence without changing its assurance");
        assert_eq!(imported.evidence.assurance, AssuranceLevel::SelfDeclared);
        receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .source_evidence_digest = evidence.digest;
        let sync = receipt.post_merge_sync.as_ref().unwrap().clone();
        assert!(
            super::validate_post_merge_sync_delegated_evidence(root, &receipt, &sync,).is_err(),
            "SelfDeclared evidence must not be promoted to provider-backed proof"
        );
    }

    #[test]
    fn schema_v4_requires_explicit_versioned_observation_selectors_and_keeps_v3_closed() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let mut receipt = deleted_receipt(
            "codex/v4-fixture",
            &fixture.path().join("removed"),
            &fixture.path().join(".git/worktrees/removed"),
            &fixture.path().join(".git"),
        );
        receipt.schema_version = 4;
        let sync = receipt.post_merge_sync.as_mut().unwrap();
        sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
        sync.documentation = Some(cockpit_protocol::PostMergeDocumentation::Projected);
        sync.source_pull_request.head_revision = "1".repeat(40);
        sync.source_pull_request.base_revision = "2".repeat(40);
        sync.source_pull_request.merge_commit = Some("3".repeat(40));
        sync.sync_pull_request.head_revision = "4".repeat(40);
        sync.sync_pull_request.base_revision = "5".repeat(40);
        sync.sync_pull_request.merge_commit = Some("6".repeat(40));
        sync.finish_revision = "7".repeat(40);
        sync.archive_revision = "8".repeat(40);
        sync.docs_revision = "4".repeat(40);
        sync.current_main_revision = "6".repeat(40);
        receipt.pull_request = sync.source_pull_request.clone();
        receipt.branch.head_revision = sync.sync_pull_request.head_revision.clone();
        receipt.worktree.head_revision = sync.sync_pull_request.head_revision.clone();
        let mut legacy_v3 = receipt.clone();
        legacy_v3.schema_version =
            cockpit_protocol::RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION;
        let legacy_json = serde_json::to_value(&legacy_v3).expect("legacy v3 receipt JSON");
        assert!(
            !legacy_json["postMergeSync"]
                .as_object()
                .unwrap()
                .contains_key("observationSelectors"),
            "legacy v3 output must not acquire a selector field"
        );
        let selector = |name: &[u8]| {
            serde_json::json!({
                "schemaVersion": 1,
                "observationDigest": Digest::sha256_bytes(name).to_string(),
                "receiptDigest": Digest::sha256_bytes(&[name, b"-receipt"].concat()).to_string()
            })
        };
        let selectors = serde_json::json!({
            "source": selector(b"source"),
            "sync": selector(b"sync"),
            "remote": selector(b"remote")
        });
        let mut value = serde_json::to_value(&receipt).expect("receipt JSON");
        value["schemaVersion"] = serde_json::json!(4);
        value["postMergeSync"]["observationSelectors"] = selectors;

        let parsed: ResourceFinalizationReceipt =
            serde_json::from_value(value.clone()).expect("schema-v4 selectors must parse");
        cockpit_protocol::validate_resource_finalization_receipt(&parsed)
            .expect("schema-v4 receipt with three versioned selectors is valid");

        let mut missing_selector_value = value.clone();
        missing_selector_value["postMergeSync"]
            .as_object_mut()
            .unwrap()
            .remove("observationSelectors");
        let missing_selectors: ResourceFinalizationReceipt =
            serde_json::from_value(missing_selector_value).expect("missing selector parses");
        assert!(
            cockpit_protocol::validate_resource_finalization_receipt(&missing_selectors).is_err(),
            "schema-v4 receipts must require all three exact selectors"
        );

        let mut unsupported_selector_value = value.clone();
        unsupported_selector_value["postMergeSync"]["observationSelectors"]["source"]["schemaVersion"] =
            serde_json::json!(2);
        let unsupported_selector: ResourceFinalizationReceipt =
            serde_json::from_value(unsupported_selector_value).expect("selector parses");
        assert!(
            cockpit_protocol::validate_resource_finalization_receipt(&unsupported_selector)
                .is_err(),
            "unsupported selector versions must fail closed"
        );

        value["schemaVersion"] = serde_json::json!(3);
        let legacy_with_selector: ResourceFinalizationReceipt =
            serde_json::from_value(value).expect("legacy shape remains readable for validation");
        assert!(
            cockpit_protocol::validate_resource_finalization_receipt(&legacy_with_selector)
                .is_err(),
            "v1-v3 receipts must not consume v4 selectors"
        );
    }

    #[test]
    fn schema_v4_deleted_transition_preserves_source_selectors_and_appends_remote_selector() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let mut retained = deleted_receipt(
            "codex/v4-transition-fixture",
            &fixture.path().join("removed"),
            &fixture.path().join(".git/worktrees/removed"),
            &fixture.path().join(".git"),
        );
        retained.schema_version =
            cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION;
        retained.result.disposition = ResourceFinalizationDisposition::Retained;
        retained.after = retained.before.clone();
        {
            let sync = retained.post_merge_sync.as_mut().unwrap();
            sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
            sync.documentation = Some(cockpit_protocol::PostMergeDocumentation::Projected);
            sync.source_pull_request.head_revision = "1".repeat(40);
            sync.source_pull_request.base_revision = "2".repeat(40);
            sync.source_pull_request.merge_commit = Some("3".repeat(40));
            sync.sync_pull_request.head_revision = "4".repeat(40);
            sync.sync_pull_request.base_revision = "5".repeat(40);
            sync.sync_pull_request.merge_commit = Some("6".repeat(40));
            sync.finish_revision = "7".repeat(40);
            sync.archive_revision = "8".repeat(40);
            sync.docs_revision = "4".repeat(40);
            sync.current_main_revision = "6".repeat(40);
            sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
            sync.observation_selectors = Some(PostMergeSyncEvidenceObservationSelectors {
                source: DelegatedEvidenceObservationSelector {
                    schema_version: 1,
                    observation_digest: Digest::sha256_bytes(b"source observation"),
                    receipt_digest: Digest::sha256_bytes(b"source receipt"),
                },
                sync: DelegatedEvidenceObservationSelector {
                    schema_version: 1,
                    observation_digest: Digest::sha256_bytes(b"sync observation"),
                    receipt_digest: Digest::sha256_bytes(b"sync receipt"),
                },
                remote: DelegatedEvidenceObservationSelector {
                    schema_version: 1,
                    observation_digest: Digest::sha256_bytes(b"remote present observation"),
                    receipt_digest: Digest::sha256_bytes(b"remote present receipt"),
                },
            });
            sync.remote_evidence_digest = Digest::sha256_bytes(b"remote present bytes");
        }
        retained.pull_request = retained
            .post_merge_sync
            .as_ref()
            .unwrap()
            .source_pull_request
            .clone();
        let sync_head = retained
            .post_merge_sync
            .as_ref()
            .unwrap()
            .sync_pull_request
            .head_revision
            .clone();
        retained.branch.head_revision = sync_head.clone();
        retained.worktree.head_revision = sync_head;

        let mut deleted = retained.clone();
        deleted.before = retained.after.clone();
        deleted.after.branch = ResourceFinalizationBranchState::Deleted;
        deleted.after.worktree = ResourceFinalizationWorktreeState::Removed;
        deleted.result.disposition = ResourceFinalizationDisposition::Deleted;
        let next_remote_digest = Digest::sha256_bytes(b"remote deleted bytes");
        let sync = deleted.post_merge_sync.as_mut().unwrap();
        sync.remote_branch_state = PostMergeSyncRemoteBranchState::Deleted;
        sync.remote_evidence_digest = next_remote_digest;
        sync.observation_selectors.as_mut().unwrap().remote =
            DelegatedEvidenceObservationSelector {
                schema_version: 1,
                observation_digest: Digest::sha256_bytes(b"remote deleted observation"),
                receipt_digest: Digest::sha256_bytes(b"remote deleted receipt"),
            };
        let predecessor_value = serde_json::to_value(&retained).expect("retained receipt JSON");
        let transition = ResourceFinalizationTransitionReceipt {
            schema_version: 1,
            transition_id: "transition-1".into(),
            sequence: 1,
            predecessor_receipt_digest: cockpit_protocol::digest_json(&predecessor_value)
                .expect("predecessor digest"),
            governance_append_revision: None,
            receipt: deleted,
        };

        cockpit_protocol::validate_resource_finalization_transition(&retained, &transition, 1)
            .expect("v4 transition preserves exact source/sync observations and appends remote");

        let mut changed_source = transition.clone();
        changed_source
            .receipt
            .post_merge_sync
            .as_mut()
            .unwrap()
            .observation_selectors
            .as_mut()
            .unwrap()
            .source
            .observation_digest = Digest::sha256_bytes(b"changed source selector");
        assert!(
            cockpit_protocol::validate_resource_finalization_transition(
                &retained,
                &changed_source,
                1
            )
            .is_err(),
            "a Deleted transition must not rewrite its source observation selector"
        );
    }

    #[test]
    fn schema_v4_uses_the_selected_corrected_observation_when_raw_digest_is_ambiguous() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(root)
                .status()
                .expect("git init")
                .success()
        );
        git(root, &["config", "user.name", "AI Cockpit Tests"]);
        git(root, &["config", "user.email", "tests@example.invalid"]);
        std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
        git(root, &["add", "tracked.txt"]);
        git(root, &["commit", "-q", "-m", "fixture baseline"]);
        super::super::attach(root).expect("attach fixture repository");
        super::super::start_work_item_with_options(
            root,
            "WI-9997-post-merge-sync-v4-fixture",
            "bind v4 post-merge evidence",
            "resolve exact observation selectors",
            &[".ai/**".into()],
            &crate::WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .expect("start Work Item for v4 evidence binding");
        let runtime = RuntimeContext {
            runtime_version: "test-runtime".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"test-runtime"),
        };
        let collected_at = (chrono::Utc::now() - chrono::Duration::seconds(10))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let remote_ref = "refs/heads/codex/v4-fixture";
        let mut receipt = deleted_receipt(
            "codex/v4-fixture",
            &root.join("target-worktree"),
            &root.join(".git/worktrees/target-worktree"),
            &root.join(".git"),
        );
        receipt.work_item_id = "WI-9997-post-merge-sync-v4-fixture".into();
        receipt.repository_id = super::super::repository_id(root).to_string();
        receipt.schema_version = 4;
        receipt.result.disposition = ResourceFinalizationDisposition::Retained;
        receipt.after = receipt.before.clone();
        receipt.timestamp = (chrono::Utc::now() + chrono::Duration::minutes(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let sync = receipt.post_merge_sync.as_mut().unwrap();
        sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
        sync.documentation = Some(cockpit_protocol::PostMergeDocumentation::Projected);
        sync.source_pull_request.head_revision = "1".repeat(40);
        sync.source_pull_request.base_revision = "2".repeat(40);
        sync.source_pull_request.merge_commit = Some("3".repeat(40));
        sync.sync_pull_request.head_revision = "4".repeat(40);
        sync.sync_pull_request.base_revision = "5".repeat(40);
        sync.sync_pull_request.merge_commit = Some("6".repeat(40));
        sync.finish_revision = "7".repeat(40);
        sync.archive_revision = "8".repeat(40);
        sync.docs_revision = "4".repeat(40);
        sync.current_main_revision = "6".repeat(40);
        sync.remote_branch_ref = remote_ref.into();
        sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
        receipt.pull_request = sync.source_pull_request.clone();
        receipt.branch.head_revision = sync.sync_pull_request.head_revision.clone();
        receipt.worktree.head_revision = sync.sync_pull_request.head_revision.clone();

        let source_identity = sync.source_pull_request.clone();
        let source_raw = github_pull_request_body(&source_identity, "source");
        let incorrect_source = DelegatedEvidence {
            provider: "github".into(),
            subject: source_identity.url.clone(),
            origin: "https://api.github.com/repos/example/fixture/issues/9001".into(),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collected_at.clone(),
            digest: Digest::sha256_bytes(&source_raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/v4-source.json".into(),
        };
        let incorrect_observation = super::super::import_delegated_evidence_observation(
            root,
            &receipt.work_item_id,
            &incorrect_source,
            &source_raw,
            &runtime,
        )
        .expect("retain the original incorrect source observation");
        let corrected_source = DelegatedEvidence {
            origin: github_pull_request_origin(&source_identity),
            ..incorrect_source.clone()
        };
        let corrected_observation = super::super::import_delegated_evidence_observation(
            root,
            &receipt.work_item_id,
            &corrected_source,
            &source_raw,
            &runtime,
        )
        .expect("append the corrected source with the same raw digest");
        assert_eq!(incorrect_source.digest, corrected_source.digest);
        assert_ne!(
            incorrect_observation.selector.observation_digest,
            corrected_observation.selector.observation_digest
        );

        let sync_identity = sync.sync_pull_request.clone();
        let sync_raw = github_pull_request_body(&sync_identity, &receipt.branch.name);
        let sync_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: sync_identity.url.clone(),
            origin: github_pull_request_origin(&sync_identity),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collected_at.clone(),
            digest: Digest::sha256_bytes(&sync_raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/v4-sync.json".into(),
        };
        let sync_observation = super::super::import_delegated_evidence_observation(
            root,
            &receipt.work_item_id,
            &sync_evidence,
            &sync_raw,
            &runtime,
        )
        .expect("append sync observation");
        let remote_raw = github_present_ref_body(remote_ref, &"4".repeat(40));
        let remote_evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: remote_ref.into(),
            origin: github_ref_origin(remote_ref),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collected_at.clone(),
            digest: Digest::sha256_bytes(&remote_raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: ".ai/evidence/external/v4-remote.json".into(),
        };
        let remote_observation = super::super::import_delegated_evidence_observation(
            root,
            &receipt.work_item_id,
            &remote_evidence,
            &remote_raw,
            &runtime,
        )
        .expect("append remote observation");

        let mut value = serde_json::to_value(&receipt).expect("v4 receipt JSON");
        value["postMergeSync"]["sourceEvidenceDigest"] =
            serde_json::json!(corrected_source.digest.to_string());
        value["postMergeSync"]["syncEvidenceDigest"] =
            serde_json::json!(sync_evidence.digest.to_string());
        value["postMergeSync"]["remoteEvidenceDigest"] =
            serde_json::json!(remote_evidence.digest.to_string());
        value["postMergeSync"]["observationSelectors"] = serde_json::json!({
            "source": corrected_observation.selector,
            "sync": sync_observation.selector,
            "remote": remote_observation.selector
        });
        let v4_receipt: ResourceFinalizationReceipt =
            serde_json::from_value(value.clone()).expect("schema-v4 selectors parse");
        cockpit_protocol::validate_resource_finalization_receipt(&v4_receipt)
            .expect("schema-v4 identity is valid");
        super::validate_post_merge_sync_delegated_evidence(
            root,
            &v4_receipt,
            v4_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .expect("schema-v4 evidence validation must use the corrected exact selector");

        value["postMergeSync"]["observationSelectors"]["source"] =
            serde_json::to_value(&incorrect_observation.selector).unwrap();
        let wrong_selector_receipt: ResourceFinalizationReceipt =
            serde_json::from_value(value).expect("wrong selector remains structurally valid");
        assert!(
            super::validate_post_merge_sync_delegated_evidence(
                root,
                &wrong_selector_receipt,
                wrong_selector_receipt.post_merge_sync.as_ref().unwrap(),
            )
            .is_err(),
            "the preserved incorrect observation cannot be selected as source proof"
        );
    }

    #[test]
    fn schema_v2_deleted_requires_branch_worktree_and_gitdir_absence() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path().join("control");
        let worktree = fixture.path().join("target-worktree");
        std::fs::create_dir_all(&root).expect("control checkout directory");
        let output = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .expect("git init starts");
        assert!(output.success());
        git(&root, &["config", "user.name", "AI Cockpit Tests"]);
        git(&root, &["config", "user.email", "tests@example.invalid"]);
        std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
        git(&root, &["add", "tracked.txt"]);
        git(&root, &["commit", "-q", "-m", "fixture baseline"]);
        git(&root, &["branch", "-M", "main"]);
        git(
            &root,
            &[
                "worktree",
                "add",
                "-b",
                "codex/sync-fixture-post-merge-proof",
                worktree.to_str().unwrap(),
                "HEAD",
            ],
        );
        let git_file = std::fs::read_to_string(worktree.join(".git")).unwrap();
        let worktree_git_dir = PathBuf::from(git_file.trim().strip_prefix("gitdir: ").unwrap());
        let common_dir = git(
            &root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        );
        git(
            &root,
            &["worktree", "remove", "--force", worktree.to_str().unwrap()],
        );
        git(
            &root,
            &["branch", "-D", "codex/sync-fixture-post-merge-proof"],
        );

        let receipt = deleted_receipt(
            "codex/sync-fixture-post-merge-proof",
            &worktree,
            &worktree_git_dir,
            Path::new(&common_dir),
        );
        assert!(local_resources_deleted(&root, &receipt).unwrap());

        std::fs::create_dir(&worktree).unwrap();
        assert!(!local_resources_deleted(&root, &receipt).unwrap());
        std::fs::remove_dir(&worktree).unwrap();

        std::fs::create_dir_all(&worktree_git_dir).unwrap();
        assert!(!local_resources_deleted(&root, &receipt).unwrap());
        std::fs::remove_dir_all(&worktree_git_dir).unwrap();

        git(
            &root,
            &["branch", "codex/sync-fixture-post-merge-proof", "HEAD"],
        );
        assert!(!local_resources_deleted(&root, &receipt).unwrap());
    }

    #[test]
    fn schema_v2_retained_requires_exact_local_worktree_identity() {
        let fixture = tempfile::tempdir().expect("fixture directory");
        let root = fixture.path().join("control");
        let worktree = fixture.path().join("target-worktree");
        std::fs::create_dir_all(&root).expect("control checkout directory");
        let output = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .expect("git init starts");
        assert!(output.success());
        git(&root, &["config", "user.name", "AI Cockpit Tests"]);
        git(&root, &["config", "user.email", "tests@example.invalid"]);
        std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
        git(&root, &["add", "tracked.txt"]);
        git(&root, &["commit", "-q", "-m", "fixture baseline"]);
        git(&root, &["branch", "-M", "main"]);
        let branch = "codex/sync-fixture-retained-proof";
        git(
            &root,
            &[
                "worktree",
                "add",
                "-b",
                branch,
                worktree.to_str().unwrap(),
                "HEAD",
            ],
        );
        let head = git(&worktree, &["rev-parse", "--verify", "HEAD"]);
        let git_file = std::fs::read_to_string(worktree.join(".git")).unwrap();
        let worktree_git_dir = PathBuf::from(git_file.trim().strip_prefix("gitdir: ").unwrap());
        let common_dir = super::git_common_dir(&root).unwrap();
        let mut receipt = deleted_receipt(branch, &worktree, &worktree_git_dir, &common_dir);
        receipt.branch.head_revision = head.clone();
        receipt.worktree.head_revision = head.clone();
        receipt.before.branch = ResourceFinalizationBranchState::Present;
        receipt.before.worktree = ResourceFinalizationWorktreeState::Clean;
        receipt.after.branch = ResourceFinalizationBranchState::Present;
        receipt.after.worktree = ResourceFinalizationWorktreeState::Clean;
        receipt.result.disposition = ResourceFinalizationDisposition::Retained;
        let sync = receipt.post_merge_sync.as_mut().unwrap();
        sync.sync_pull_request.head_revision = head;
        sync.docs_revision = sync.sync_pull_request.head_revision.clone();
        sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
        let sync = receipt.post_merge_sync.as_ref().unwrap().clone();
        validate_post_merge_sync_local_state(&root, &receipt, &sync)
            .expect("retained worktree identity should match the receipt");

        let mut wrong_git_dir = sync.clone();
        wrong_git_dir.worktree_git_dir = fixture.path().join("wrong-git-dir").display().to_string();
        assert!(validate_post_merge_sync_local_state(&root, &receipt, &wrong_git_dir).is_err());

        std::fs::write(worktree.join("untracked.txt"), "dirty\n").unwrap();
        assert!(validate_post_merge_sync_local_state(&root, &receipt, &sync).is_err());
    }
}

#[cfg(test)]
mod legacy_source_lock_tests {
    use super::{
        acquire_lifecycle_lock, record_resource_finalization, record_resource_finalization_locked,
    };
    use cockpit_core::Digest;
    use cockpit_protocol::RuntimeContext;
    use std::process::Command;

    #[test]
    fn different_work_item_locks_do_not_block_each_other() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&root)
            .output()
            .unwrap();
        crate::attach(&root).unwrap();
        let held = acquire_lifecycle_lock(&root, "WI-LOCK-A").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let other = acquire_lifecycle_lock(&root, "WI-LOCK-B");
            tx.send(other.is_ok()).unwrap();
        });
        let result = rx.recv_timeout(std::time::Duration::from_secs(5));
        drop(held);
        worker.join().unwrap();
        assert!(result.unwrap());
    }
    #[test]
    fn public_finalization_waits_for_the_same_work_item_lifecycle_lock() {
        let directory = tempfile::tempdir().unwrap();
        Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(directory.path())
            .output()
            .unwrap();
        crate::attach(directory.path()).unwrap();
        let root = directory.path().canonicalize().unwrap();
        let id = "WI-LEGACY-LOCK";
        let held = acquire_lifecycle_lock(&root, id).unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            let runtime = RuntimeContext {
                runtime_version: "fixture".into(),
                protocol_version: 1,
                runtime_digest: Digest::sha256_bytes(b"fixture"),
            };
            let result =
                record_resource_finalization(&root, id, &root.join("missing-input.json"), &runtime);
            done_tx.send(result.is_err()).unwrap();
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let returned_while_locked = done_rx
            .recv_timeout(std::time::Duration::from_millis(100))
            .is_ok();
        drop(held);
        if !returned_while_locked {
            assert!(
                done_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
            );
        }
        worker.join().unwrap();
        assert!(
            !returned_while_locked,
            "public finalization must acquire the same lifecycle lock before observing or publishing"
        );
    }
    #[test]
    fn held_finalization_core_rejects_a_different_work_item_guard() {
        let directory = tempfile::tempdir().unwrap();
        Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(directory.path())
            .output()
            .unwrap();
        crate::attach(directory.path()).unwrap();
        let canonical_root = directory.path().canonicalize().unwrap();
        let guard = acquire_lifecycle_lock(&canonical_root, "WI-LOCK-OWNER").unwrap();
        let runtime = RuntimeContext {
            runtime_version: "fixture".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"fixture"),
        };
        let error = record_resource_finalization_locked(
            directory.path(),
            "WI-OTHER",
            &directory.path().join("missing.json"),
            &runtime,
            &guard,
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("lifecycle_lock_subject_mismatch")
        );
    }
}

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

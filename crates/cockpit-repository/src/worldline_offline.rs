use crate::{
    ObserverError, assess_task_authorization,
    governance::{
        effective_project_rule::observe_configured_local_rule_transport,
        managed_project_effect::ConfiguredObjectPolicySession,
    },
    lifecycle_lock_guard, read_contract_document, read_json, validate_work_item_id,
    work_item_status_snapshot_with_runtime,
};
use cockpit_core::Digest;
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationRequest};
use std::{fs, path::Path};

const OPERATION: &str = "worldline.offline";

/// A read-only observation of one native WI. It is not an effect grant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfflineWorldlineAuthorityObservation {
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub status_digest: Digest,
    pub grant_id: Digest,
    pub agent_actor: String,
    pub base_commit: String,
    pub document: String,
    pub target_ref: String,
    pub rule_identity: Digest,
    pub local_rule_remote: String,
    pub local_rule_ref: String,
    pub local_rule_tip: String,
}

pub fn observe_offline_worldline_authority(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OfflineWorldlineAuthorityObservation, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let status = work_item_status_snapshot_with_runtime(root, work_item_id, runtime)?;
    let assessment = status
        .task_authorization
        .as_ref()
        .map(|grant| {
            assess_task_authorization(
                root,
                work_item_id,
                &TaskAuthorizationRequest {
                    schema_version: 1,
                    caller: TaskAuthorizationCaller {
                        schema_version: 1,
                        actor: grant.agent_actor.clone(),
                        authority_source: grant.authority_source.clone(),
                        assurance: grant.assurance,
                    },
                    action: "modify_source".into(),
                    paths: vec!["document.md".into()],
                    public_target: None,
                },
                runtime,
            )
            .map_err(|_| denied(root, "worldline_owner_review_missing"))
        })
        .transpose()?;
    lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        let metadata =
            fs::symlink_metadata(&contract_path).map_err(|source| ObserverError::Read {
                path: contract_path.clone(),
                source,
            })?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(denied(&contract_path, "worldline_contract_unavailable"));
        }
        let document = read_contract_document(&contract_path)?;
        let contract = document.contract;
        if contract.requested_operation.as_deref() != Some(OPERATION) {
            return Err(denied(&contract_path, "worldline_operation_not_declared"));
        }
        if contract.work_item_id != work_item_id
            || contract.repository_id != status.repository_id
            || status.work_item_id != work_item_id
            || status.source_digests.get("contract") != Some(&document.digest)
        {
            return Err(denied(&contract_path, "worldline_contract_changed"));
        }
        let summary_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.summary.json"));
        let summary_metadata =
            fs::symlink_metadata(&summary_path).map_err(|source| ObserverError::Read {
                path: summary_path.clone(),
                source,
            })?;
        if !summary_metadata.is_file() || summary_metadata.file_type().is_symlink() {
            return Err(denied(&summary_path, "worldline_checkpoint_unavailable"));
        }
        let summary = read_json(&summary_path)?;
        let summary_digest = cockpit_protocol::digest_json(&summary).map_err(|error| {
            denied(
                &summary_path,
                &format!("worldline_checkpoint_invalid: {error}"),
            )
        })?;
        if summary["checkpointContractDigest"] != document.digest.as_str()
            || summary["preflightContractDigest"] != document.digest.as_str()
            || summary["checkpointCount"] != 1
            || summary["workItemId"] != work_item_id
            || summary["repositoryId"] != status.repository_id
            || status.source_digests.get("summary") != Some(&summary_digest)
        {
            return Err(denied(&summary_path, "worldline_checkpoint_changed"));
        }
        if contract.authority != "authorized"
            || contract.state.as_deref() != Some("implementation_active")
            || status.lifecycle_phase != "checkpointed"
            || status.blocking
            || status.human_decision_required
        {
            return Err(denied(&contract_path, "worldline_start_not_admitted"));
        }
        if contract.scope != ["document.md"]
            || contract.base_revision != status.base_commit
            || contract.base_revision.len() != 40
            || !contract
                .base_revision
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(denied(&contract_path, "worldline_fixture_outside_scope"));
        }
        let policy = contract
            .task_authorization_policy()
            .map_err(|_| denied(&contract_path, "worldline_owner_review_missing"))?
            .ok_or_else(|| denied(&contract_path, "worldline_owner_review_missing"))?;
        let reviewed = status.task_authorization.as_ref().is_some_and(|grant| {
            grant.state == "active"
                && grant.grant_id.is_some()
                && grant.scope_digest.is_some()
                && grant.agent_actor == policy.agent_actor
                && grant.authority_source == policy.authority_source
        });
        if !reviewed
            || !policy
                .allowed_actions
                .iter()
                .any(|action| action == "modify_source")
            || !assessment.as_ref().is_some_and(|assessment| {
                assessment.authorized
                    && assessment.authority.as_ref() == status.task_authorization.as_ref()
            })
        {
            return Err(denied(&contract_path, "worldline_owner_review_missing"));
        }
        let grant = status
            .task_authorization
            .as_ref()
            .ok_or_else(|| denied(&contract_path, "worldline_owner_review_missing"))?;
        let grant_id = grant
            .grant_id
            .clone()
            .ok_or_else(|| denied(&contract_path, "worldline_owner_review_missing"))?;
        let repository = status
            .repository_id
            .parse::<Digest>()
            .map_err(|_| denied(&contract_path, "worldline_rule_unavailable"))?;
        let (_, transport) = observe_configured_local_rule_transport(root)
            .map_err(|_| denied(&contract_path, "worldline_rule_unavailable"))?;
        if transport.repository_id != status.repository_id {
            return Err(denied(&contract_path, "worldline_rule_unavailable"));
        }
        let session = ConfiguredObjectPolicySession::synchronize(root, &repository)
            .map_err(|_| denied(&contract_path, "worldline_rule_unavailable"))?;
        let target = session
            .configured_publication_target()
            .ok_or_else(|| denied(&contract_path, "worldline_rule_unavailable"))?;
        let identity = session
            .synchronized_identity()
            .ok_or_else(|| denied(&contract_path, "worldline_rule_unavailable"))?;
        let tip = session
            .synchronized_tip()
            .ok_or_else(|| denied(&contract_path, "worldline_rule_unavailable"))?;
        if target.repository != transport.endpoint.as_str()
            || target.base_branch != transport.full_ref
        {
            return Err(denied(&contract_path, "worldline_rule_unavailable"));
        }
        Ok(OfflineWorldlineAuthorityObservation {
            repository_id: contract.repository_id,
            work_item_id: work_item_id.into(),
            contract_digest: document.digest,
            status_digest: status.status_digest.clone(),
            grant_id,
            agent_actor: grant.agent_actor.clone(),
            base_commit: contract.base_revision,
            document: "document.md".into(),
            target_ref: format!("refs/worldline/offline/{work_item_id}"),
            rule_identity: identity,
            local_rule_remote: transport.url,
            local_rule_ref: transport.full_ref,
            local_rule_tip: tip,
        })
    })
}

fn denied(path: &Path, reason: &str) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: reason.into(),
    }
}

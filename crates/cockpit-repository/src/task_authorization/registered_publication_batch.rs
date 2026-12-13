use super::{ObserverError, RuntimeContext, error};
use crate::{coordination_store::CoordinationStore, tracked_development_base::project_checkout};
use cockpit_git::{GitRepository, GitTopologyKind};
use cockpit_protocol::{
    COLLABORATION_CAPABILITY, COLLABORATION_SCHEMA_VERSION,
    PUBLISH_CONFIGURED_PROJECT_RULES_ACTION, RuntimeCapabilityBinding,
    TaskAuthorizationBatchRequest, WorktreeRegistration,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(super) type PublicationMembers = BTreeMap<String, WorktreeRegistration>;

pub(super) fn registered_publication_members(
    primary: &Path,
    request: &TaskAuthorizationBatchRequest,
    runtime: &RuntimeContext,
) -> Result<Option<PublicationMembers>, ObserverError> {
    let publishes = |action: &String| action == PUBLISH_CONFIGURED_PROJECT_RULES_ACTION;
    if request.members.len() < 2
        || !request
            .members
            .iter()
            .any(|member| member.actions.iter().any(publishes))
    {
        return Ok(None);
    }
    let unavailable = || error(primary, "registered_publication_batch_member_unavailable");
    if request.members.len() > 64
        || request
            .members
            .iter()
            .any(|member| member.actions.len() != 1 || !member.actions.iter().any(publishes))
        || project_checkout(primary)? != primary
    {
        return Err(unavailable());
    }
    let git = GitRepository::discover(primary).map_err(|_| unavailable())?;
    let topology = git.topology().map_err(|_| unavailable())?;
    if topology.kind != GitTopologyKind::PrimaryWorktree || topology.worktree_path != primary {
        return Err(unavailable());
    }
    let binding = RuntimeCapabilityBinding {
        schema_version: COLLABORATION_SCHEMA_VERSION,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: COLLABORATION_CAPABILITY.into(),
    };
    let store = CoordinationStore::open_read_only(&git, binding).map_err(|_| unavailable())?;
    let mut members = BTreeMap::new();
    for member in &request.members {
        let registration = store
            .read_validated_publication_registration(&member.work_item_id)
            .map_err(|_| unavailable())?;
        if registration.repository_id.as_str() != request.repository_id
            || members
                .insert(member.work_item_id.clone(), registration)
                .is_some()
        {
            return Err(unavailable());
        }
    }
    if git.topology().map_err(|_| unavailable())? != topology {
        return Err(unavailable());
    }
    Ok(Some(members))
}

pub(super) fn registered_member_root(
    primary: &Path,
    registrations: Option<&PublicationMembers>,
    work_item: &str,
) -> Result<PathBuf, ObserverError> {
    let observed = registrations.map(|members| {
        members
            .get(work_item)
            .map(|member| PathBuf::from(&member.worktree_path))
    });
    super::batch_manifest_review_rule::registered_publication_root!(observed, primary.to_path_buf())
        .ok_or_else(|| error(primary, "registered_publication_batch_member_unavailable"))
}

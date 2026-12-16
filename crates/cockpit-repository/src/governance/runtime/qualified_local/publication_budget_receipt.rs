use super::{CurrentSubmissionTarget, FinalEffectAuthority};
use crate::{
    DeclaredVerificationPreflightInput, task_authorization::read_task_authorization_batch_receipt,
    tracked_development_base::project_checkout,
};
use cockpit_core::Digest;
use cockpit_git::{GitRepository, GitTopologyKind};
use cockpit_protocol::{PUBLISH_CONFIGURED_PROJECT_RULES_ACTION, TaskAuthorizationBatchDecision};

pub(super) fn verifies_original_budget_member(
    input: &DeclaredVerificationPreflightInput<'_>,
    target: &CurrentSubmissionTarget,
    scope: &FinalEffectAuthority,
) -> Option<()> {
    let budget = target.publication_budget.as_ref()?;
    let FinalEffectAuthority::CurrentDelegation(grant, scope_digest) = scope else {
        return None;
    };
    let root = input.root.canonicalize().ok()?;
    let source = GitRepository::discover(&root).ok()?;
    let source_topology = source.topology().ok()?;
    let primary = project_checkout(&root).ok()?;
    let primary_git = GitRepository::discover(&primary).ok()?;
    let primary_topology = primary_git.topology().ok()?;
    if source_topology.kind != GitTopologyKind::LinkedWorktree
        || primary_topology.kind != GitTopologyKind::PrimaryWorktree
        || source_topology.worktree_path != root
        || primary_topology.worktree_path != primary
        || source_topology.common_dir != primary_topology.common_dir
        || crate::repository_id(&primary) != target.opaque.repository
    {
        return None;
    }
    let receipt =
        read_task_authorization_batch_receipt(&primary, budget.original_manifest()?).ok()?;
    if receipt.review.decision != TaskAuthorizationBatchDecision::ConfirmReview
        || !budget
            .binds_original_receipt(target.opaque.repository.as_str(), &receipt.receipt_digest)
        || budget.grant_for(input.work_item_id) != Some(grant)
    {
        return None;
    }
    let original = receipt.manifest.members.iter().find(|member| {
        member.work_item_id == input.work_item_id
            && &member.parent_grant_id == grant
            && &member.scope_digest == scope_digest
            && member.public_target.as_ref() == Some(&target.owner_intent)
            && member
                .actions
                .iter()
                .any(|action| action == PUBLISH_CONFIGURED_PROJECT_RULES_ACTION)
    })?;
    let expires_at = chrono::DateTime::parse_from_rfc3339(&original.expires_at).ok()?;
    if expires_at <= chrono::Utc::now()
        || source.topology().ok()? != source_topology
        || primary_git.topology().ok()? != primary_topology
        || project_checkout(&root).ok()? != primary
    {
        return None;
    }
    Some(())
}

pub(super) fn verifies_active_capacity_member(
    input: &DeclaredVerificationPreflightInput<'_>,
    target: &CurrentSubmissionTarget,
    scope: &FinalEffectAuthority,
) -> Option<Digest> {
    let FinalEffectAuthority::CurrentDelegation(grant, scope_digest) = scope else {
        return None;
    };
    let root = input.root.canonicalize().ok()?;
    let source = GitRepository::discover(&root).ok()?;
    let layout = source.topology().ok()?;
    let primary = project_checkout(&root).ok()?;
    let observed = GitRepository::discover(&primary).ok()?.topology().ok()?;
    if observed.kind != GitTopologyKind::PrimaryWorktree
        || layout.kind != GitTopologyKind::LinkedWorktree
        || layout.common_dir != observed.common_dir
        || layout.worktree_path != root
        || target
            .publication_budget
            .as_ref()
            .is_none_or(|value| !value.is_capacity_only())
    {
        return None;
    }
    let capacity =
        crate::task_authorization::capacity_roster::observe_active_capacity(&primary).ok()??;
    if !capacity.same_active_target(
        &target.opaque.repository,
        &target.opaque.endpoint,
        &target.opaque.reference,
    ) {
        return None;
    }
    let receipt = capacity.read_bound_receipt(&primary)?;
    let member = receipt.manifest.members.iter().find(|member| {
        member.work_item_id == input.work_item_id
            && &member.parent_grant_id == grant
            && &member.scope_digest == scope_digest
            && member.public_target.as_ref() == Some(&target.owner_intent)
            && member
                .actions
                .iter()
                .any(|action| action == PUBLISH_CONFIGURED_PROJECT_RULES_ACTION)
    })?;
    let expires_at = chrono::DateTime::parse_from_rfc3339(&member.expires_at).ok()?;
    if expires_at <= chrono::Utc::now()
        || source.topology().ok()? != layout
        || project_checkout(&root).ok()? != primary
    {
        return None;
    }
    capacity.scope_digest()
}

use cockpit_core::Digest;
use serde::{Deserialize, Serialize};

use crate::{FinalizationEvidenceRequest, ResourceFinalizationPullRequestIdentity};

pub const PROVIDER: &str = "gitlab";

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitlabFinalizationMerge {
    pub url: String,
    pub project_id: u64,
    pub source_project_id: u64,
    pub iid: u64,
    pub branch: String,
    pub target_branch: String,
    pub reviewed_head: String,
    pub landing_base: String,
    pub landed_sha: String,
    pub target_tip: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GitlabFinalizationRefState {
    Present(String),
    ObservedAbsent,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GitlabFinalizationVisibility {
    CompleteExactRef,
    Unverified,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitlabFinalizationObservation {
    pub origin: String,
    pub source: GitlabFinalizationMerge,
    pub synchronization: GitlabFinalizationMerge,
    pub remote_project_id: u64,
    pub full_ref: String,
    pub principal: String,
    pub visibility: GitlabFinalizationVisibility,
    pub observed_at_millis: i64,
    pub state: GitlabFinalizationRefState,
}

pub trait GitlabFinalizationObserver {
    fn observe_finalization(
        &self,
        request: FinalizationEvidenceRequest<'_>,
        source: &ResourceFinalizationPullRequestIdentity,
        synchronization: &ResourceFinalizationPullRequestIdentity,
    ) -> Option<GitlabFinalizationObservation>;
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GitlabFinalizationRole {
    Source,
    Synchronization,
    Remote,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitlabFinalizationEvidence {
    pub schema_version: u32,
    pub role: GitlabFinalizationRole,
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub plan_digest: Digest,
    pub authorization_digest: Digest,
    pub observation: GitlabFinalizationObservation,
}

pub fn gitlab_merge_request_url(url: &str) -> Option<(&str, &str, u64)> {
    let (project_url, iid) = url.rsplit_once("/-/merge_requests/")?;
    let number: u64 = iid.parse().ok()?;
    if number == 0 || number.to_string() != iid {
        return None;
    }
    let endpoint = project_url.strip_prefix("https://")?;
    let (authority, project) = endpoint.split_once('/')?;
    if authority.is_empty()
        || !authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
        || !project.contains('/')
        || !project.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        })
    {
        return None;
    }
    let origin = project_url.get(..8 + authority.len())?;
    Some((origin, project, number))
}

pub fn plan_digest(
    receipt: &crate::ResourceFinalizationReceipt,
    sync: &crate::PostMergeSyncEvidence,
    disposition: &crate::ResourceFinalizationDisposition,
) -> Result<Digest, serde_json::Error> {
    crate::digest_json(&serde_json::json!({
        "domain": "ai-cockpit/gitlab-finalization/v1",
        "repositoryId": receipt.repository_id,
        "workItemId": receipt.work_item_id,
        "contractDigest": receipt.contract_digest,
        "context": receipt.resource_context,
        "disposition": disposition,
        "source": sync.source_pull_request,
        "synchronization": sync.sync_pull_request,
        "finish": sync.finish_revision,
        "archive": sync.archive_revision,
        "docs": sync.docs_revision,
        "lifecycleLayout": sync.lifecycle_layout,
        "documentation": sync.documentation,
        "remoteBranchRef": sync.remote_branch_ref,
        "branch": receipt.branch,
        "worktree": receipt.worktree,
        "gitCommonDir": sync.git_common_dir,
        "worktreeGitDir": sync.worktree_git_dir,
    }))
}

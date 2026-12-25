use cockpit_core::Digest;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU64;
use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceReleaseTarget {
    pub repository_id: NonZeroU64,
    pub default_branch: String,
    pub source_revision: String,
    pub source_tree: String,
    pub pull_request: NonZeroU64,
    pub required_workflow: NonZeroU64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceReleaseEvidence {
    pub target: SourceReleaseTarget,
    pub base_revision: String,
    pub reviewed_revision: String,
    pub tested_revision: String,
    pub required_ci_run: NonZeroU64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_binding: Option<ReleaseBranchBinding>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseBranchBinding {
    pub branch: String,
    pub candidate_revision: String,
    pub candidate_tree: String,
    pub workflow_revision: String,
    pub manifest_digest: Digest,
    pub run_id: NonZeroU64,
    pub run_attempt: NonZeroU64,
    pub actor: String,
}

impl SourceReleaseEvidence {
    pub fn candidate_revision(&self) -> &str {
        self.branch_binding
            .as_ref()
            .map_or(&self.target.source_revision, |binding| {
                &binding.candidate_revision
            })
    }

    pub fn candidate_tree(&self) -> &str {
        self.branch_binding
            .as_ref()
            .map_or(&self.target.source_tree, |binding| &binding.candidate_tree)
    }

    pub fn release_base_revision(&self) -> &str {
        if self.branch_binding.is_some() {
            &self.target.source_revision
        } else {
            &self.base_revision
        }
    }

    pub(crate) fn matches_plan(
        &self,
        repository: &str,
        source: &str,
        base: &str,
        tag: Option<&str>,
        allow_branch: bool,
    ) -> bool {
        if self.target.repository_id.to_string() != repository
            || self.target.default_branch.is_empty()
            || ![
                &self.target.source_revision,
                &self.target.source_tree,
                &self.base_revision,
                &self.reviewed_revision,
                &self.tested_revision,
            ]
            .into_iter()
            .all(|value| canonical_git_id(value))
        {
            return false;
        }
        match self.branch_binding.as_ref() {
            None => self.target.source_revision == source && self.base_revision == base,
            Some(binding) => {
                allow_branch
                    && tag.is_some_and(|tag| binding.branch == format!("release/{tag}"))
                    && binding.branch != self.target.default_branch
                    && binding.candidate_revision == source
                    && binding.workflow_revision == source
                    && self.target.source_revision == base
                    && canonical_git_id(&binding.candidate_revision)
                    && canonical_git_id(&binding.candidate_tree)
                    && canonical_git_id(&binding.workflow_revision)
                    && binding.run_attempt.get() == 1
                    && binding.manifest_digest.as_str().parse::<Digest>().is_ok()
                    && !binding.actor.is_empty()
                    && binding
                        .actor
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MergedSourceObservation {
    pub repository_id: NonZeroU64,
    pub head_repository_id: NonZeroU64,
    pub pull_request: NonZeroU64,
    pub base_branch: String,
    pub base_revision: String,
    pub reviewed_revision: String,
    pub merge_revision: String,
    pub merge_tree: String,
    pub merged: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceCiObservation {
    pub repository_id: NonZeroU64,
    pub workflow: NonZeroU64,
    pub run: NonZeroU64,
    pub pull_request: NonZeroU64,
    pub base_revision: String,
    pub reviewed_revision: String,
    pub tested_tree: String,
    pub event: String,
    pub status: String,
    pub conclusion: String,
}

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum SourceReleaseMismatch {
    #[error("source evidence contains an invalid Git identity")]
    InvalidGitIdentity,
    #[error("pull request and CI evidence must identify the same release repository")]
    Repository,
    #[error("pull request evidence does not identify the requested merge into the default branch")]
    MergedPullRequest,
    #[error("CI did not successfully verify the same pull request and source tree")]
    PullRequestCi,
}

fn canonical_git_id(value: &str) -> bool {
    cockpit_core::lower_hex::has_width(value, &[40]) && value.bytes().any(|byte| byte != b'0')
}

pub fn check_source_release_observations(
    target: &SourceReleaseTarget,
    merged: &MergedSourceObservation,
    ci: &SourceCiObservation,
) -> Result<(), SourceReleaseMismatch> {
    use SourceReleaseMismatch as Mismatch;

    if [
        &target.source_revision,
        &target.source_tree,
        &merged.base_revision,
        &merged.reviewed_revision,
        &merged.merge_revision,
        &merged.merge_tree,
        &ci.base_revision,
        &ci.reviewed_revision,
        &ci.tested_tree,
    ]
    .into_iter()
    .any(|value| !canonical_git_id(value))
    {
        return Err(Mismatch::InvalidGitIdentity);
    }
    if target.repository_id != merged.repository_id
        || target.repository_id != merged.head_repository_id
        || target.repository_id != ci.repository_id
    {
        return Err(Mismatch::Repository);
    }
    if !merged.merged
        || target.pull_request != merged.pull_request
        || target.default_branch.is_empty()
        || target.default_branch != merged.base_branch
        || target.source_revision != merged.merge_revision
        || target.source_tree != merged.merge_tree
    {
        return Err(Mismatch::MergedPullRequest);
    }
    if target.required_workflow != ci.workflow
        || target.pull_request != ci.pull_request
        || merged.base_revision != ci.base_revision
        || merged.reviewed_revision != ci.reviewed_revision
        || target.source_tree != ci.tested_tree
        || ci.event != "pull_request"
        || ci.status != "completed"
        || ci.conclusion != "success"
    {
        return Err(Mismatch::PullRequestCi);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(value: u64) -> NonZeroU64 {
        NonZeroU64::new(value).unwrap()
    }

    fn observations() -> (
        SourceReleaseTarget,
        MergedSourceObservation,
        SourceCiObservation,
    ) {
        let target = SourceReleaseTarget {
            repository_id: number(1),
            default_branch: "main".into(),
            source_revision: "a".repeat(40),
            source_tree: "b".repeat(40),
            pull_request: number(2),
            required_workflow: number(3),
        };
        let merged = MergedSourceObservation {
            repository_id: target.repository_id,
            head_repository_id: target.repository_id,
            pull_request: target.pull_request,
            base_branch: target.default_branch.clone(),
            base_revision: "c".repeat(40),
            reviewed_revision: "d".repeat(40),
            merge_revision: target.source_revision.clone(),
            merge_tree: target.source_tree.clone(),
            merged: true,
        };
        let ci = SourceCiObservation {
            repository_id: target.repository_id,
            workflow: target.required_workflow,
            run: number(4),
            pull_request: target.pull_request,
            base_revision: merged.base_revision.clone(),
            reviewed_revision: merged.reviewed_revision.clone(),
            tested_tree: target.source_tree.clone(),
            event: "pull_request".into(),
            status: "completed".into(),
            conclusion: "success".into(),
        };
        (target, merged, ci)
    }

    #[test]
    fn accepts_exact_merge_and_tested_tree() {
        let (target, merged, ci) = observations();
        assert_eq!(
            check_source_release_observations(&target, &merged, &ci),
            Ok(())
        );
    }

    #[test]
    fn rejects_foreign_fork_and_unmerged_or_wrong_branch() {
        let (target, merged, ci) = observations();
        let mut other = merged.clone();
        other.head_repository_id = number(99);
        assert_eq!(
            check_source_release_observations(&target, &other, &ci),
            Err(SourceReleaseMismatch::Repository)
        );
        other = merged.clone();
        other.merged = false;
        assert_eq!(
            check_source_release_observations(&target, &other, &ci),
            Err(SourceReleaseMismatch::MergedPullRequest)
        );
        other = merged;
        other.base_branch = "develop".into();
        assert_eq!(
            check_source_release_observations(&target, &other, &ci),
            Err(SourceReleaseMismatch::MergedPullRequest)
        );
    }

    #[test]
    fn rejects_stale_base_wrong_tree_wrong_workflow_or_unsuccessful_ci() {
        let (target, merged, ci) = observations();
        let mut other = ci.clone();
        other.base_revision = "e".repeat(40);
        assert_eq!(
            check_source_release_observations(&target, &merged, &other),
            Err(SourceReleaseMismatch::PullRequestCi)
        );
        other = ci.clone();
        other.tested_tree = "e".repeat(40);
        assert_eq!(
            check_source_release_observations(&target, &merged, &other),
            Err(SourceReleaseMismatch::PullRequestCi)
        );
        other = ci.clone();
        other.workflow = number(99);
        assert_eq!(
            check_source_release_observations(&target, &merged, &other),
            Err(SourceReleaseMismatch::PullRequestCi)
        );
        other = ci;
        other.conclusion = "skipped".into();
        assert_eq!(
            check_source_release_observations(&target, &merged, &other),
            Err(SourceReleaseMismatch::PullRequestCi)
        );
    }
}

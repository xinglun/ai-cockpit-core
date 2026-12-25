use cockpit_git::{GitError, GitRepository, with_observation_deadline};
use std::time::{Duration, Instant};

pub(super) const COMPOSITION_GIT_BUDGET: Duration = Duration::from_secs(3);

pub(super) fn with_composition_git_budget<T>(operation: impl FnOnce() -> T) -> T {
    with_observation_deadline(Instant::now() + COMPOSITION_GIT_BUDGET, operation)
}

pub(super) fn local_target(git: &GitRepository, branch: &str) -> Result<String, GitError> {
    git.exact_commit_ref_bounded(&format!("refs/heads/{branch}"), 1024)
}

mod rule;
pub(super) use rule::target_allows_start;

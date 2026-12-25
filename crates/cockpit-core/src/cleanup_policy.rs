#[path = "cleanup_policy_rule.rs"]
mod rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupPresence {
    Present,
    Removed,
    Retained,
    Uncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalCleanupStep {
    RemoveWorktree,
    RemoveBranch,
    Complete,
    WorktreeRetained,
    Hold,
}

pub fn next_local_cleanup(branch: CleanupPresence, worktree: CleanupPresence) -> LocalCleanupStep {
    rule::next_local_cleanup_rule!(branch, worktree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_branch_requires_the_worktree_to_be_observed_removed() {
        assert_eq!(
            next_local_cleanup(CleanupPresence::Present, CleanupPresence::Removed),
            LocalCleanupStep::RemoveBranch,
        );
        assert_eq!(
            next_local_cleanup(CleanupPresence::Present, CleanupPresence::Present),
            LocalCleanupStep::RemoveWorktree,
        );
        assert_eq!(
            next_local_cleanup(CleanupPresence::Present, CleanupPresence::Retained),
            LocalCleanupStep::WorktreeRetained,
        );
        assert_eq!(
            next_local_cleanup(CleanupPresence::Present, CleanupPresence::Uncertain),
            LocalCleanupStep::Hold,
        );
    }
}

macro_rules! next_local_cleanup_rule {
    ($branch:expr, $worktree:expr) => {
        match ($branch, $worktree) {
            (CleanupPresence::Present, CleanupPresence::Present) => {
                LocalCleanupStep::RemoveWorktree
            }
            (CleanupPresence::Present, CleanupPresence::Removed) => LocalCleanupStep::RemoveBranch,
            (CleanupPresence::Removed, CleanupPresence::Removed) => LocalCleanupStep::Complete,
            (CleanupPresence::Present, CleanupPresence::Retained) => {
                LocalCleanupStep::WorktreeRetained
            }
            _ => LocalCleanupStep::Hold,
        }
    };
}

pub(crate) use next_local_cleanup_rule;

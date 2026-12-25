use vstd::prelude::*;

#[path = "../../src/cleanup_policy_rule.rs"]
mod rule;
use rule::next_local_cleanup_rule;

verus! {
    enum CleanupPresence { Present, Removed, Retained, Uncertain }
    enum LocalCleanupStep { RemoveWorktree, RemoveBranch, Complete, WorktreeRetained, Hold }

    fn select_local_cleanup(branch: CleanupPresence, worktree: CleanupPresence) -> (step: LocalCleanupStep)
        ensures
            (step is RemoveWorktree) <==> branch is Present && worktree is Present,
            (step is RemoveBranch) <==> branch is Present && worktree is Removed,
            (step is Complete) <==> branch is Removed && worktree is Removed,
            (step is WorktreeRetained) <==> branch is Present && worktree is Retained,
            (step is Hold) <==> !((branch is Present && (worktree is Present || worktree is Removed || worktree is Retained)) || (branch is Removed && worktree is Removed)),
    {
        next_local_cleanup_rule!(branch, worktree)
    }

    #[cfg(cockpit_verus_negative)]
    fn uncertain_worktree_authorizes_branch_removal() {
        let step = select_local_cleanup(CleanupPresence::Present, CleanupPresence::Uncertain);
        proof { assert(step is RemoveBranch); }
    }
}

fn main() {}

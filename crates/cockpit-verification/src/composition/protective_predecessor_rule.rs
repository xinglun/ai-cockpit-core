macro_rules! keep_protective_predecessor {
    ($latest_is_no_worktree_refusal:expr, $preceding_effect_retains_cleanup:expr) => {
        $latest_is_no_worktree_refusal && $preceding_effect_retains_cleanup
    };
}

pub(crate) use keep_protective_predecessor;

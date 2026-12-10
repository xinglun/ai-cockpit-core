macro_rules! may_replay_published_candidate {
    ($checkpoint_matches:expr, $custody_matches:expr, $published_candidate_matches:expr) => {
        ($checkpoint_matches || $custody_matches) && $published_candidate_matches
    };
}

macro_rules! may_preserve_after_capture {
    ($contract_matches:expr, $summary_matches:expr, $worktree_matches:expr) => {
        $contract_matches && $summary_matches && $worktree_matches
    };
}

pub(crate) use {may_preserve_after_capture, may_replay_published_candidate};

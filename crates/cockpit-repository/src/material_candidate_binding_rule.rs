macro_rules! advanced_candidate_custody_matches {
    (
        $state:expr, $checkpointed:expr, $finish_ready:expr, $count:expr, $expected_count:expr,
        $checkpoint_at:expr, $custody_at:expr, $contract:expr, $expected_contract:expr,
        $prior_custody:expr, $observed_custody:expr $(,)?
    ) => {{
        let state = $state;
        (state == Some($checkpointed) || state == Some($finish_ready))
            && $count == $expected_count
            && $checkpoint_at == $custody_at
            && $contract == $expected_contract
            && match $prior_custody {
                Some(digest) => $observed_custody == Some(digest),
                None => false,
            }
    }};
}
pub(crate) use advanced_candidate_custody_matches;

macro_rules! may_replay_published_candidate {
    ($checkpoint_matches:expr, $custody_matches:expr, $published_candidate_matches:expr) => {
        ($checkpoint_matches || $custody_matches) && $published_candidate_matches
    };
}

macro_rules! may_preserve_after_capture {
    (
        $contract:expr, $expected_contract:expr, $summary:expr, $expected_summary:expr,
        $worktree:expr, $expected_worktree:expr $(,)?
    ) => {
        may_preserve_after_capture!(
            $contract == $expected_contract,
            $summary == $expected_summary,
            $worktree == $expected_worktree
        )
    };
    ($contract_matches:expr, $summary_matches:expr, $worktree_matches:expr) => {
        $contract_matches && $summary_matches && $worktree_matches
    };
}

pub(crate) use {may_preserve_after_capture, may_replay_published_candidate};

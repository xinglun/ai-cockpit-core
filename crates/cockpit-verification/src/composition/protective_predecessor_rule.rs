macro_rules! keep_protective_predecessor {
    ($latest_is_no_worktree_refusal:expr, $preceding_effect_retains_cleanup:expr) => {
        $latest_is_no_worktree_refusal && $preceding_effect_retains_cleanup
    };
}

pub(crate) use keep_protective_predecessor;

macro_rules! deferred_cleanup_attempt {
    ($disposition:expr, $failure:expr, $legacy_reason:expr) => {
        matches!($disposition, CompositionCleanupDisposition::Deferred)
            || matches!($failure, Some(reason) if reason == $legacy_reason)
    };
}

pub(crate) use deferred_cleanup_attempt;

macro_rules! refusal_reason_allowed {
    ($failure:expr) => {
        match $failure {
            Some(reason) => {
                required_checks_empty_reason(reason)
                    || invalid_composition_command_graph_reason(reason)
                    || unbound_runtime_environment_override_reason(reason)
                    || precondition_failed_reason(reason)
                    || unsafe_deferred_cleanup_retry_reason(reason)
            }
            None => false,
        }
    };
}

pub(crate) use refusal_reason_allowed;

macro_rules! no_worktree_refusal {
    ($schema:expr, $expected_schema:expr, $outcome:expr, $evidence_complete:expr,
     $passed:expr, $worktree_len:expr, $conflicts_len:expr, $records_len:expr, $spawned:expr,
     $node:expr, $group:expr, $group_identity:expr, $owner_signal:expr, $termination_unknown:expr,
     $disposition:expr, $cleanup:expr, $reason:expr) => {
        $schema == $expected_schema
            && matches!($outcome, CompositionExecutionOutcome::Failed)
            && $evidence_complete
            && !$passed
            && $worktree_len == 0
            && $conflicts_len == 0
            && $records_len == 0
            && $spawned == 0
            && $node.is_none()
            && $group.is_none()
            && $group_identity.is_none()
            && $owner_signal.is_none()
            && !$termination_unknown
            && matches!($disposition, CompositionCleanupDisposition::Cleaned)
            && matches!($cleanup, Some(cleanup) if !cleanup.attempted && cleanup.removed && cleanup.error.is_none())
            && refusal_reason_allowed!($reason)
    };
}

pub(crate) use no_worktree_refusal;

macro_rules! composite_key_after {
    ($candidate_time:expr, $candidate_id:expr, $current_time:expr, $current_id:expr, $id_after:expr) => {
        $candidate_time > $current_time
            || ($candidate_time == $current_time && ($id_after)($candidate_id, $current_id))
    };
}

macro_rules! composite_key_replaces {
    ($candidate:expr, $current:expr, $last_equal:expr, $time:expr, $id:expr, $id_after:expr, $id_equal:expr) => {{
        match $current {
            None => true,
            Some(current) => {
                let candidate = $candidate;
                composite_key_after!(
                    ($time)(candidate),
                    ($id)(candidate),
                    ($time)(current),
                    ($id)(current),
                    $id_after
                ) || ($last_equal
                    && ($time)(candidate) == ($time)(current)
                    && ($id_equal)(($id)(candidate), ($id)(current)))
            }
        }
    }};
}
pub(crate) use {composite_key_after, composite_key_replaces};

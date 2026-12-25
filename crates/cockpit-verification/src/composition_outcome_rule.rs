macro_rules! composition_execution_outcome {
    ($unresolved:expr, $passed:expr, $has_failure:expr) => {
        if $unresolved {
            CompositionExecutionOutcome::Unknown
        } else if $passed {
            CompositionExecutionOutcome::Passed
        } else if $has_failure {
            CompositionExecutionOutcome::Failed
        } else {
            CompositionExecutionOutcome::Unknown
        }
    };
}

pub(super) use composition_execution_outcome;

macro_rules! composition_outcome_after_owned_custody_loss {
    ($outcome:expr) => {
        match $outcome {
            CompositionExecutionOutcome::Failed => CompositionExecutionOutcome::Failed,
            CompositionExecutionOutcome::Passed | CompositionExecutionOutcome::Unknown => {
                CompositionExecutionOutcome::Unknown
            }
        }
    };
}

pub(super) use composition_outcome_after_owned_custody_loss;

macro_rules! composition_node_terminal_unknown {
    ($observed_failure:expr, $terminal_exit_present:expr, $may_have_started:expr, $explicit_unknown:expr, $success_with_cleanup_only:expr) => {
        !($observed_failure)
            && (($explicit_unknown)
                || (($may_have_started) && !($terminal_exit_present))
                || ($success_with_cleanup_only))
    };
}

pub(super) use composition_node_terminal_unknown;

macro_rules! composition_retain_process_custody {
    ($terminal_unknown:expr, $cleanup_unconfirmed:expr) => {
        ($terminal_unknown) || ($cleanup_unconfirmed)
    };
}

pub(super) use composition_retain_process_custody;

macro_rules! composition_runtime_result_unavailable {
    ($spawned:expr, $start_observed:expr, $timed_out:expr, $signal:expr, $exit_code:expr, $result:expr, $passed:expr, $cleanup_uncertain:expr) => {{
        let spawned = $spawned || $start_observed;
        let exit_code = $exit_code;
        let cleanup_uncertain = $cleanup_uncertain;
        composition_node_terminal_unknown!(
            $timed_out || $signal.is_some() || matches!(exit_code, Some(code) if code != 0),
            exit_code.is_some(),
            spawned,
            (spawned && matches!($result, Some(ObservedCommandResult::Unknown)))
                || (!spawned && cleanup_uncertain),
            matches!(exit_code, Some(0)) && !$passed && cleanup_uncertain
        )
    }};
}

pub(super) use composition_runtime_result_unavailable;

macro_rules! composition_terminal_result_missing {
    ($spawned:expr, $timed_out:expr, $exit_code:expr, $signal:expr) => {
        $spawned && !$timed_out && $exit_code.is_none() && $signal.is_none()
    };
}

pub(super) use composition_terminal_result_missing;

macro_rules! composition_custody_loss_state {
    ($previous:expr, $previous_complete:expr) => {{
        let outcome = composition_outcome_after_owned_custody_loss!($previous);
        let complete = if matches!(outcome, CompositionExecutionOutcome::Unknown) {
            false
        } else {
            $previous_complete
        };
        (outcome, complete)
    }};
}

pub(super) use composition_custody_loss_state;

macro_rules! composition_ascii_prefix {
    ($value:expr, $prefix:expr; $($index:expr),+) => {{
        let value = $value;
        let prefix = $prefix;
        value.len() >= prefix.len()
            && prefix.len() == [$($index),+].len()
            $(&& value[$index] == prefix[$index])+
    }};
}

pub(super) use composition_ascii_prefix;

macro_rules! required_checks_empty_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        reason.len() == b"required_checks_empty".len() && composition_ascii_prefix!(reason, b"required_checks_empty"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20)
    }};
}

pub(super) use required_checks_empty_reason_bytes;

macro_rules! invalid_composition_command_graph_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        reason.len() == b"invalid_composition_command_graph".len() && composition_ascii_prefix!(reason, b"invalid_composition_command_graph"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32)
    }};
}

pub(super) use invalid_composition_command_graph_reason_bytes;

macro_rules! unbound_runtime_environment_override_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        reason.len() == b"unbound_runtime_environment_override".len() && composition_ascii_prefix!(reason, b"unbound_runtime_environment_override"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35)
    }};
}

pub(super) use unbound_runtime_environment_override_reason_bytes;

macro_rules! precondition_failed_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        composition_ascii_prefix!(reason, b"precondition_failed:"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19)
    }};
}

pub(super) use precondition_failed_reason_bytes;

macro_rules! unsafe_deferred_cleanup_retry_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        composition_ascii_prefix!(reason, b"unsafe_deferred_cleanup_retry:"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29)
    }};
}

pub(super) use unsafe_deferred_cleanup_retry_reason_bytes;

macro_rules! in_progress_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        reason.len() == b"in_progress".len() && composition_ascii_prefix!(reason, b"in_progress"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10)
    }};
}

pub(super) use in_progress_reason_bytes;

macro_rules! verifier_process_state_unknown_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        composition_ascii_prefix!(reason, b"verifier_process_state_unknown:"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30)
    }};
}

pub(super) use verifier_process_state_unknown_reason_bytes;

macro_rules! composition_execution_result_unknown_reason_bytes {
    ($reason:expr) => {{
        let reason = $reason;
        composition_ascii_prefix!(reason, b"composition_execution_result_unknown:"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36)
    }};
}

pub(super) use composition_execution_result_unknown_reason_bytes;

macro_rules! composition_unknown_failure_reason {
    ($failure:expr) => {
        match $failure {
            Some(reason) => {
                in_progress_reason(reason)
                    || verifier_process_state_unknown_reason(reason)
                    || composition_execution_result_unknown_reason(reason)
            }
            None => false,
        }
    };
}

pub(super) use composition_unknown_failure_reason;

macro_rules! unresolved_active_composition_node {
    ($node:expr, $group:expr, $identity:expr, $terminal:expr) => {
        ($node.is_some() || $group.is_some() || $identity.is_some()) && !$terminal
    };
}

pub(super) use unresolved_active_composition_node;

macro_rules! exact_terminal_composition_node {
    ($active:expr, $terminal:expr, $reused:expr, $spawned:expr, $timed_out:expr, $exit:expr, $signal:expr) => {
        matches!($active, Some(active) if active == $terminal)
            && !$reused
            && !composition_terminal_result_missing!($spawned, $timed_out, $exit, $signal)
    };
}

pub(super) use exact_terminal_composition_node;

macro_rules! composition_outcome_from_observations {
    ($owner_signal:expr, $active_unresolved:expr, $failure:expr, $missing:expr, $passed:expr) => {{
        let failure = $failure;
        let outcome = composition_execution_outcome!(
            $owner_signal.is_some()
                || $active_unresolved
                || composition_unknown_failure_reason!(failure)
                || $missing,
            $passed,
            failure.is_some()
        );
        let complete = !matches!(outcome, CompositionExecutionOutcome::Unknown);
        (outcome, complete)
    }};
}

pub(super) use composition_outcome_from_observations;

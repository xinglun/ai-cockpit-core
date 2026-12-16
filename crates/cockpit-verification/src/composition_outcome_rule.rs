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

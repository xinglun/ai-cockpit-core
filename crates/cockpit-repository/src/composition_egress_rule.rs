macro_rules! composition_invocation_state {
    ($known_refusal:expr, $completed:expr, $verified_execution_success:expr, $known_failure:expr) => {
        if $known_refusal {
            CompositionInvocationState::BlockedBeforeExecution
        } else if $completed {
            CompositionInvocationState::Passed
        } else if $verified_execution_success {
            CompositionInvocationState::ExecutionPassedCleanupPending
        } else if $known_failure {
            CompositionInvocationState::ExecutionFailed
        } else {
            CompositionInvocationState::ExecutionUnknown
        }
    };
}

pub(super) use composition_invocation_state;

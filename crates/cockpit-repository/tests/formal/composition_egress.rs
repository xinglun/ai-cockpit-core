use vstd::prelude::*;

#[path = "../../src/composition_egress_rule.rs"]
mod rule;

use rule::composition_invocation_state;

verus! {
    enum CompositionInvocationState {
        BlockedBeforeExecution,
        Passed,
        ExecutionPassedCleanupPending,
        ExecutionFailed,
        ExecutionUnknown,
    }

    fn recorded_execution_and_invocation_refusal_stay_distinct(
        known_refusal: bool,
        completed: bool,
        verified_execution_success: bool,
        known_failure: bool,
    ) -> (state: CompositionInvocationState)
        ensures
            matches!(state, CompositionInvocationState::BlockedBeforeExecution) <==> known_refusal,
            matches!(state, CompositionInvocationState::ExecutionPassedCleanupPending)
                <==> (!known_refusal && !completed && verified_execution_success),
            matches!(state, CompositionInvocationState::ExecutionUnknown)
                <==> (!known_refusal && !completed && !verified_execution_success && !known_failure),
            matches!(state, CompositionInvocationState::Passed) <==> (!known_refusal && completed),
            matches!(state, CompositionInvocationState::ExecutionFailed)
                <==> (!known_refusal && !completed && !verified_execution_success && known_failure),
    {
        composition_invocation_state!(known_refusal, completed, verified_execution_success, known_failure)
    }

    #[cfg(cockpit_verus_negative)]
    fn deferred_cleanup_can_be_reported_as_a_refused_invocation() {
        let state = recorded_execution_and_invocation_refusal_stay_distinct(false, false, true, false);
        proof {
            assert(matches!(state, CompositionInvocationState::BlockedBeforeExecution));
        }
    }
}

fn main() {}

use vstd::prelude::*;

#[allow(unused_macros)]

#[path = "../../src/composition_outcome_rule.rs"]
mod rule;

use rule::composition_execution_outcome;

verus! {
    enum CompositionExecutionOutcome {
        Unknown,
        Passed,
        Failed,
    }

    fn classify(
        unresolved: bool,
        passed: bool,
        has_failure: bool,
    ) -> (outcome: CompositionExecutionOutcome)
        ensures
            outcome is Passed <==> !unresolved && passed,
            outcome is Failed <==> !unresolved && !passed && has_failure,
            outcome is Unknown <==> unresolved || (!passed && !has_failure),
    {
        composition_execution_outcome!(unresolved, passed, has_failure)
    }

    #[cfg(cockpit_verus_negative)]
    fn unresolved_attempt_can_become_passed() {
        let outcome = classify(true, true, false);
        proof {
            assert(outcome is Passed);
        }
    }
}

fn main() {}

use vstd::prelude::*;

#[allow(unused_macros)]

#[path = "../../src/composition_outcome_rule.rs"]
mod rule;

use rule::{composition_execution_outcome, composition_outcome_after_owned_custody_loss};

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

    fn after_owned_custody_loss(
        prior: CompositionExecutionOutcome,
    ) -> (outcome: CompositionExecutionOutcome)
        ensures
            !(outcome is Passed),
            (outcome is Failed) <==> (prior is Failed),
            (outcome is Unknown) <==> !(prior is Failed),
    {
        composition_outcome_after_owned_custody_loss!(prior)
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

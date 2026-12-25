use vstd::prelude::*;

#[path = "../../../../tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/impact_observation_rule.rs"]
mod rule;

use rule::observed_impact_or_failure;

verus! {
    fn classify_exact_impact_observation(
        capture_failure: Option<u8>,
        exact_facts: Option<u8>,
    ) -> (observation: Result<Option<u8>, u8>)
        ensures
            match capture_failure {
                Some(error) => observation == Err(error),
                None => observation == Ok(exact_facts),
            },
    {
        observed_impact_or_failure!(capture_failure, exact_facts)
    }

    fn exact_impact_payload_and_capture_error_are_preserved<F, E>(
        capture_failure: Option<E>,
        exact_facts: Option<F>,
    ) -> (observation: Result<Option<F>, E>)
        ensures
            match capture_failure {
                Some(error) => observation == Err(error),
                None => observation == Ok(exact_facts),
            },
    {
        observed_impact_or_failure!(capture_failure, exact_facts)
    }

    #[cfg(cockpit_verus_negative_impact_payload)]
    fn successful_capture_cannot_substitute_different_tested_facts() {
        let facts = (7u64, 8u64);
        let observation = exact_impact_payload_and_capture_error_are_preserved(None::<u8>, Some(facts));
        proof { assert(observation == Ok(Some((7u64, 9u64)))); }
    }

    #[cfg(cockpit_verus_negative)]
    fn timed_out_git_cannot_supply_unaffected_evidence() {
        let observation = classify_exact_impact_observation(Some(1), Some(2));
        proof {
            assert(observation == Ok(Some(2u8)));
        }
    }
}

fn main() {}

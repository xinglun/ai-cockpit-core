use vstd::prelude::*;

#[path = "../../src/lifecycle/checkpoint/prepared_idle_rule.rs"]
mod rule;

use rule::{prepared_checkpoint_idle_transition, prepared_retry_status_holds, unchanged_checkpoint_failure_limit};

verus! {
    fn bounded_prepared_checkpoint_failures(unchanged_failures: u8) -> (result: (bool, u8))
        ensures
            result.0 <==> unchanged_failures >= unchanged_checkpoint_failure_limit!() - 1,
            1 <= result.1 <= unchanged_checkpoint_failure_limit!(),
            result.1 == if unchanged_failures >= unchanged_checkpoint_failure_limit!() {
                unchanged_checkpoint_failure_limit!()
            } else {
                (unchanged_failures + 1) as u8
            },
            unchanged_failures < unchanged_checkpoint_failure_limit!() ==>
                unchanged_checkpoint_failure_limit!() - result.1
                    < unchanged_checkpoint_failure_limit!() - unchanged_failures,
            unchanged_failures >= unchanged_checkpoint_failure_limit!() ==>
                result == (true, unchanged_checkpoint_failure_limit!()),
    {
        prepared_checkpoint_idle_transition!(unchanged_failures)
    }

    fn exhausted_prepared_retry_stays_held_on_status(unchanged_failures: u8) -> (hold: bool)
        requires 1 <= unchanged_failures <= unchanged_checkpoint_failure_limit!(),
        ensures hold <==> unchanged_failures == unchanged_checkpoint_failure_limit!(),
    {
        prepared_retry_status_holds!(unchanged_failures)
    }

    #[cfg(cockpit_verus_negative_prepared_retry_status)]
    fn refreshing_status_cannot_offer_an_exhausted_prepared_retry() {
        let hold = exhausted_prepared_retry_stays_held_on_status(unchanged_checkpoint_failure_limit!());
        proof { assert(!hold); }
    }

    #[cfg(cockpit_verus_negative)]
    fn unchanged_exhausted_checkpoint_cannot_retry() {
        let result = bounded_prepared_checkpoint_failures(unchanged_checkpoint_failure_limit!());
        proof { assert(!result.0); }
    }

    #[cfg(cockpit_verus_negative_prepared_retry_budget)]
    fn repeated_observation_cannot_restore_spent_budget() {
        let result = bounded_prepared_checkpoint_failures(1);
        proof { assert(result.1 == 1); }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../src/lifecycle/start_cleanup_rule.rs"]
mod rule;

use rule::may_schedule_start_cleanup;

verus! {
    fn cleanup_schedule_decision(prepare: bool, checkpointed: bool) -> (schedule: bool)
        ensures
            !prepare ==> schedule,
            prepare ==> schedule == checkpointed,
    {
        may_schedule_start_cleanup!(prepare, checkpointed)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_prepared_start_can_schedule_before_checkpoint() {
        let scheduled = cleanup_schedule_decision(true, false);
        proof {
            assert(scheduled);
        }
    }
}

fn main() {}

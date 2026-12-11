use vstd::prelude::*;

#[path = "../../../cockpit-git/src/observation_budget_rule.rs"]
mod observation_budget_rule;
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

    fn expired_observation_cannot_spawn(has_time_remaining: bool) -> (can_spawn: bool)
        ensures can_spawn == has_time_remaining,
    {
        observation_budget_rule::observation_may_spawn!(has_time_remaining)
    }

    #[cfg(cockpit_verus_cleanup_budget_negative)]
    fn expired_observation_can_spawn() {
        let can_spawn = expired_observation_cannot_spawn(false);
        proof {
            assert(can_spawn);
        }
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

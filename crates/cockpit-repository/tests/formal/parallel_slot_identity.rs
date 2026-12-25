use vstd::prelude::*;

#[path = "../../src/parallel_slot_rule.rs"]
mod rule;

use rule::{may_release_parallel_slot, parallel_slot_obstacle};

verus! {
    enum ParallelSlotObstacle {
        CapacityMismatch,
        AlreadyOwned,
        None,
    }

    fn inspect_occupied_slot(
        current_capacity: u32,
        requested_capacity: u32,
        same_owner: bool,
    ) -> (outcome: ParallelSlotObstacle)
        ensures
            (outcome is CapacityMismatch) <==> current_capacity != requested_capacity,
            (outcome is AlreadyOwned) <==> current_capacity == requested_capacity && same_owner,
            (outcome is None) <==> current_capacity == requested_capacity && !same_owner,
    {
        parallel_slot_obstacle!(current_capacity, requested_capacity, same_owner)
    }

    fn may_release(same_owner: bool, same_lease: bool) -> (allowed: bool)
        ensures allowed <==> same_owner && same_lease,
    {
        may_release_parallel_slot!(same_owner, same_lease)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_delayed_release_can_remove_a_replacement_lease() {
        let allowed = may_release(true, false);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}

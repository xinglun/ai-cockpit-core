use vstd::prelude::*;

#[path = "../../src/coordination_registration_route_rule.rs"]
mod rule;

use rule::registration_update_route;

verus! {
    fn exact_replay_or_strictly_new_generation(
        same: bool,
        stored_generation: u64,
        requested_generation: u64,
    ) -> (route: (bool, bool))
        ensures
            route.0 == same,
            route.1 <==> (!same && requested_generation > stored_generation),
            !(route.0 && route.1),
    {
        registration_update_route!(same, stored_generation, requested_generation)
    }

    #[cfg(cockpit_verus_negative)]
    fn different_registration_cannot_replace_same_generation() {
        let route = exact_replay_or_strictly_new_generation(false, 2, 2);
        proof {
            assert(route.1);
        }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../src/composition/node_dispatch/launch_rule.rs"]
mod rule;

use rule::may_spawn_with_custody;

verus! {
    fn admits_process_start(exact_pending: bool, occupied: bool) -> (allowed: bool)
        ensures
            allowed ==> exact_pending && !occupied,
            exact_pending && !occupied ==> allowed,
    {
        may_spawn_with_custody!(exact_pending, occupied)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_lost_custody_record_can_start_a_process() {
        let allowed = admits_process_start(false, false);
        proof {
            assert(allowed);
        }
    }
}

fn main() {}

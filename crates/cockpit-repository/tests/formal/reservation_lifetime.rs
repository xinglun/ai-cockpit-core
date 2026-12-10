use vstd::prelude::*;

#[path = "../../src/reservation_lifetime_rule.rs"]
mod rule;

use rule::{reservation_claim_route, reservation_release_writes};

verus! {
    fn claim_route(
        record_present: bool,
        exact_live_replay: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 == !record_present,
            route.1 == (record_present && exact_live_replay),
    {
        reservation_claim_route!(record_present, exact_live_replay)
    }

    fn release_writes(
        current_exact_binding: bool,
        admitted: bool,
        is_live: bool,
    ) -> (write: bool)
        ensures
            write == (current_exact_binding && admitted && is_live),
    {
        reservation_release_writes!(current_exact_binding, admitted, is_live)
    }

    fn committed_release_cannot_reopen_the_id() {
        let write = release_writes(true, true, true);
        let route = claim_route(write, false);
        let delayed_release_writes = release_writes(true, true, false);
        proof {
            assert(write && !route.0 && !route.1 && !delayed_release_writes);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn consumed_id_is_reusable() {
        let route = claim_route(true, false);
        proof {
            assert(route.0);
        }
    }
}

fn main() {}

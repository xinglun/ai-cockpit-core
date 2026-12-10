use vstd::prelude::*;

#[path = "../../src/lifecycle/successor_projection_member_rule.rs"]
mod rule;

use rule::successor_projection_member_route;

verus! {
    fn member_route(projected: bool, before: bool) -> (route: (bool, bool))
        ensures
            route.0 == projected,
            route.1 == (!projected && before),
            !(route.0 && route.1),
    {
        successor_projection_member_route!(projected, before)
    }

    fn successor_projection_resumes_without_replacing_a_foreign_member() {
        let applied = member_route(true, false);
        let exact_before = member_route(false, true);
        let foreign = member_route(false, false);
        proof {
            assert(applied.0 && !applied.1);
            assert(!exact_before.0 && exact_before.1);
            assert(!foreign.0 && !foreign.1);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_foreign_successor_member_is_overwritten() {
        let foreign = member_route(false, false);
        proof {
            assert(foreign.1);
        }
    }
}

fn main() {}

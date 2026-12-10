use vstd::prelude::*;

#[path = "../../src/lifecycle/selected_lineage_record_rule.rs"]
mod rule;

use rule::selected_lineage_record_route;

verus! {
    fn record_route(canonical_exists: bool, canonical_exact: bool) -> (route: (bool, bool))
        ensures
            route.0 == !canonical_exists,
            route.1 == (canonical_exists && canonical_exact),
            (!route.0 && !route.1) == (canonical_exists && !canonical_exact),
    {
        selected_lineage_record_route!(canonical_exists, canonical_exact)
    }

    fn existing_selected_lineage_is_never_replaced_by_the_record_route() {
        let first = record_route(false, false);
        let exact = record_route(true, true);
        let different = record_route(true, false);
        proof {
            assert(first.0 && !first.1);
            assert(!exact.0 && exact.1);
            assert(!different.0 && !different.1);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn distinct_selected_lineage_can_target_the_existing_canonical_record() {
        let different = record_route(true, false);
        proof {
            assert(different.0);
        }
    }
}

fn main() {}

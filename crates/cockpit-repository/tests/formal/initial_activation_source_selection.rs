use vstd::prelude::*;

#[path = "../../src/lifecycle/activation_source_rule.rs"]
mod rule;

use rule::activation_source_route;

verus! {
    enum ActivationSourceRoute {
        Keep,
        SetInitial,
        Refuse,
    }

    fn select_initial_sources(
        has_incoming: bool,
        exact_sequence: bool,
        recorded_empty_array: bool,
    ) -> (route: ActivationSourceRoute)
        ensures
            (route is Keep) <==> (!has_incoming || exact_sequence),
            (route is SetInitial) <==> (
                has_incoming && !exact_sequence && recorded_empty_array
            ),
            (route is Refuse) <==> (
                has_incoming && !exact_sequence && !recorded_empty_array
            ),
    {
        activation_source_route!(has_incoming, exact_sequence, recorded_empty_array)
    }

    #[cfg(cockpit_verus_negative)]
    fn incoming_append_cannot_replace_an_existing_source_sequence() {
        let route = select_initial_sources(true, false, false);
        proof {
            assert(route is SetInitial);
        }
    }
}

fn main() {}

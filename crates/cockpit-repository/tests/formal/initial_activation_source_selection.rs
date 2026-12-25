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

    spec fn seq_equal(left: Seq<u64>, right: Seq<u64>) -> bool { left == right }

    spec fn seq_empty(sequence: Seq<u64>) -> bool { sequence.len() == 0 }

    proof fn initial_sources_are_bound_to_the_recorded_sequence(
        incoming: Seq<u64>, recorded: Option<Seq<u64>>,
    ) {
        let route = activation_source_route!(incoming, recorded, seq_equal, seq_empty);
        assert((route is Keep) <==> (incoming.len() == 0 || recorded == Some(incoming)));
        let recorded_empty = match recorded {
            Some(sequence) => sequence.len() == 0,
            None => false,
        };
        assert((route is SetInitial) <==> (incoming.len() != 0 && recorded_empty));
        assert((route is Refuse) <==> (incoming.len() != 0 && recorded != Some(incoming)
            && !recorded_empty));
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

use vstd::prelude::*;

#[path = "../../src/collaboration/composition_registered_scope/rule.rs"]
mod rule;
use rule::registered_composition_scope_is_current;

verus! {
    fn current_composition_has_exact_known_generation_scope(
        recorded: bool,
        observed: bool,
        exact: bool,
    ) -> (current: bool)
        ensures current <==> (recorded && observed && exact),
    {
        registered_composition_scope_is_current!(recorded, observed, exact)
    }


    spec fn exact_scope_observation(left: (u64, Map<u64, u64>), right: (u64, Map<u64, u64>)) -> bool {
        left.0 == right.0 && left.1 =~= right.1
    }

    proof fn typed_scope_requires_exact_owner_and_participant_generations(
        recorded: Option<(u64, Map<u64, u64>)>,
        observed: Option<(u64, Map<u64, u64>)>,
    )
        ensures
            registered_composition_scope_is_current!(
                recorded => observed, left, right => exact_scope_observation(left, right)
            ) == match (recorded, observed) {
                (Some(left), Some(right)) => left.0 == right.0 && left.1 =~= right.1,
                _ => false,
            },
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn obsolete_participant_generation_is_not_current() {
        assert(registered_composition_scope_is_current!(true, true, false));
    }

    #[cfg(cockpit_verus_negative_unbound_composition_scope)]
    proof fn old_unbound_scope_is_not_current() {
        assert(registered_composition_scope_is_current!(false, true, true));
    }
}

use vstd::prelude::*;

#[path = "../../src/historical_material_finalization_rule.rs"]
mod rule;
use rule::hold_historical_material_finalization;

verus! {
    fn historical_finalization_guidance_is_held_only_for_unverifiable_archives(
        archived: bool,
        closed: bool,
        unsupported: bool,
    ) -> (hold: bool)
        ensures
            hold <==> (archived && !closed && unsupported),
            !unsupported ==> !hold,
            closed ==> !hold,
    {
        hold_historical_material_finalization!(archived, closed, unsupported)
    }

    #[cfg(cockpit_verus_negative)]
    fn unsupported_archive_may_not_receive_finalization_mutation_guidance() {
        let hold = historical_finalization_guidance_is_held_only_for_unverifiable_archives(true, false, true);
        proof {
            assert(!hold);
        }
    }
}

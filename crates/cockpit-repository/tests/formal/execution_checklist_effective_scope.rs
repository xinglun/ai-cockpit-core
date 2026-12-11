use vstd::prelude::*;

#[path = "../../src/execution_checklist_preparation_rule.rs"]
mod rule;

use rule::scope_affects_preparation;

verus! {
    fn scope_selection_preserves_possible_unexcluded_impact(
        possible_intersection: bool,
        proven_excluded: bool,
    ) -> (selected: bool)
        ensures
            selected <==> possible_intersection && !proven_excluded,
    {
        scope_affects_preparation!(possible_intersection, proven_excluded)
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_exclusion_cannot_drop_possible_impact() {
        let selected = scope_selection_preserves_possible_unexcluded_impact(true, false);
        proof {
            assert(!selected);
        }
    }
}

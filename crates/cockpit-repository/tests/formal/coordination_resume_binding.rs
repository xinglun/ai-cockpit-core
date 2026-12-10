use vstd::prelude::*;

#[path = "../../src/collaboration/coordination_resume_rule.rs"]
mod rule;

use rule::selected_for_resume;

verus! {
    fn select_exact_safely_paused_resume(
        target_matches: bool,
        generation_matches: bool,
        safely_paused: bool,
    ) -> (selected: bool)
        ensures
            selected <==> (target_matches && generation_matches && safely_paused),
            !generation_matches || !target_matches || !safely_paused ==> !selected,
    {
        selected_for_resume!(target_matches, generation_matches, safely_paused)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_generation_cannot_select_a_resume_write() {
        let selected = select_exact_safely_paused_resume(true, false, true);
        proof {
            assert(selected);
        }
    }
}

fn main() {}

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

    struct ResumeRequestObservation {
        target_work_item_id: u64,
        target_generation: u64,
        state: u8,
    }

    proof fn typed_resume_selection_requires_exact_target_generation_and_paused_state(
        request: ResumeRequestObservation, target: u64, generation: u64, paused_state: u8,
    )
        ensures
            selected_for_resume!(request => target, generation, paused_state)
                <==> (request.target_work_item_id == target
                    && request.target_generation == generation
                    && request.state == paused_state),
    {}

    #[cfg(cockpit_verus_negative)]
    fn stale_generation_cannot_select_a_resume_write() {
        let selected = select_exact_safely_paused_resume(true, false, true);
        proof {
            assert(selected);
        }
    }
}

fn main() {}

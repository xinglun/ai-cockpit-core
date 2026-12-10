use vstd::prelude::*;

#[path = "../../src/material_candidate_binding_rule.rs"]
mod rule;

use rule::may_replay_published_candidate;

verus! {
    fn published_replay(
        checkpoint_matches: bool,
        custody_matches: bool,
        published_candidate_matches: bool,
    ) -> (replay: bool)
        ensures
            replay <==> ((checkpoint_matches || custody_matches) && published_candidate_matches),
            !published_candidate_matches ==> !replay,
            (!checkpoint_matches && !custody_matches) ==> !replay,
    {
        may_replay_published_candidate!(
            checkpoint_matches,
            custody_matches,
            published_candidate_matches
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_published_candidate_must_not_replay() {
        let replay = published_replay(true, true, false);
        proof {
            assert(replay);
        }
    }
}

use vstd::prelude::*;

#[path = "../../src/repository_facade/exact_close_replay_rule.rs"]
mod rule;

use rule::may_replay_exact_close;

verus! {
    fn replay_exact_close(
        same_decision: bool, exact_archive: bool, valid_receipt: bool, _projection_present: bool,
    ) -> (replay: bool)
        ensures replay == (same_decision && exact_archive && valid_receipt)
    {
        may_replay_exact_close!(same_decision, exact_archive, valid_receipt)
    }

    #[cfg(cockpit_verus_negative)]
    fn projection_cannot_substitute_for_the_original_archive() {
        let replay = replay_exact_close(true, false, true, true);
        proof {
            assert(replay);
        }
    }
}

fn main() {}

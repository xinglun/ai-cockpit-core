use vstd::prelude::*;

#[path = "../../src/scope_path_classification.rs"]
mod rule;

use rule::scope_path_blockers;

verus! {
    fn classify(included: bool, exclusion: Option<bool>) -> (blockers: (bool, bool))
        ensures
            blockers.0 == !included,
            blockers.1 == (exclusion != Some(false)),
            (!blockers.0 && !blockers.1) <==> (included && exclusion == Some(false)),
            exclusion.is_none() ==> blockers.1,
    {
        scope_path_blockers!(included, exclusion)
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_exclusion_can_pass() {
        let blockers = classify(true, None);
        proof {
            assert(!blockers.0 && !blockers.1);
        }
    }
}

fn main() {}

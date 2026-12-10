use vstd::prelude::*;

#[path = "../../src/legacy_closeout_extension_record_rule.rs"]
mod rule;

use rule::legacy_extension_record_admission;

verus! {
    fn exact_extension_admission(
        fresh: bool,
        sidecar: bool,
        transition: bool,
    ) -> (choice: (bool, bool))
        ensures
            choice.0 == (sidecar && transition),
            fresh ==> (choice.1 == (!sidecar && !transition)),
            !fresh ==> (choice.1 == (sidecar != transition)),
            choice.0 ==> !choice.1,
    {
        legacy_extension_record_admission!(fresh, sidecar, transition)
    }

    #[cfg(cockpit_verus_negative)]
    fn no_surviving_obligation_cannot_admit_extension_resume() {
        let choice = exact_extension_admission(false, false, false);
        proof {
            assert(choice.1);
        }
    }
}

fn main() {}

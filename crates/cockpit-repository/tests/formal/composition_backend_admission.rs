use vstd::prelude::*;

#[path = "../../src/collaboration/composition_supervision/backend_rule.rs"]
mod rule;

use rule::supports_full_composition_supervision;

verus! {
    fn composition_backend_admission(unix: bool, linux: bool) -> (supports: bool)
        ensures
            supports == (!unix || linux),
            unix && !linux ==> !supports,
    {
        supports_full_composition_supervision!(unix, linux)
    }

    #[cfg(cockpit_verus_negative)]
    fn non_linux_unix_can_launch_composition_supervision() {
        let supports = composition_backend_admission(true, false);
        proof {
            assert(supports);
        }
    }
}

fn main() {}

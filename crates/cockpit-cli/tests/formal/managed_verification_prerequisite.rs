use vstd::prelude::*;

#[path = "../../src/managed_verification_prerequisite_rule.rs"]
mod rule;

use rule::{admit_prerequisite_observation, permit_automatic_managed_preflight};

verus! {
    fn prerequisite_requires_time_and_complete_observation(
        inside_shared_deadline: bool,
        complete_native_observation: bool,
    ) -> (admitted: bool)
        ensures admitted <==> (inside_shared_deadline && complete_native_observation)
    {
        admit_prerequisite_observation!(inside_shared_deadline, complete_native_observation)
    }

    fn a_prepared_hold_overrides_explicit_preflight_permission(
        ready: bool, explicit_preflight: bool, paused: bool,
    ) -> (allowed: bool)
        ensures allowed <==> (!ready && explicit_preflight && !paused),
    {
        permit_automatic_managed_preflight!(ready, explicit_preflight, paused)
    }

    #[cfg(cockpit_verus_negative_managed_preflight_hold)]
    fn an_explicitly_retryable_hold_cannot_launch_automatic_preflight() {
        let admitted = a_prepared_hold_overrides_explicit_preflight_permission(false, true, true);
        proof { assert(admitted); }
    }

    #[cfg(cockpit_verus_negative)]
    fn expired_prerequisite_cannot_admit_verification() {
        let admitted = prerequisite_requires_time_and_complete_observation(false, true);
        proof {
            assert(admitted);
        }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../src/managed_verification_prerequisite_rule.rs"]
mod rule;

use rule::admit_prerequisite_observation;

verus! {
    fn prerequisite_requires_time_and_complete_observation(
        inside_shared_deadline: bool,
        complete_native_observation: bool,
    ) -> (admitted: bool)
        ensures admitted <==> (inside_shared_deadline && complete_native_observation)
    {
        admit_prerequisite_observation!(inside_shared_deadline, complete_native_observation)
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

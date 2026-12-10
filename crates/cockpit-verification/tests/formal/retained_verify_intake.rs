use vstd::prelude::*;

#[path = "../../../cockpit-interface/src/recovery_workflow/retained_record_rule.rs"]
mod rule;

verus! {
    fn exact_recording_intake_never_falls_through_to_execution(
        requested: bool,
        enrolled: bool,
    ) -> (record_only: Result<bool, ()>)
        ensures
            !requested ==> record_only == Ok(false),
            requested && enrolled ==> record_only == Ok(true),
            requested && !enrolled ==> record_only == Err(()),
    {
        retained_record_route!(requested, enrolled)
    }

    #[cfg(cockpit_verus_negative)]
    fn missing_recording_enrollment_cannot_run_standard_verification() {
        let route = exact_recording_intake_never_falls_through_to_execution(true, false);
        proof {
            assert(route == Ok(false));
        }
    }
}

fn main() {}

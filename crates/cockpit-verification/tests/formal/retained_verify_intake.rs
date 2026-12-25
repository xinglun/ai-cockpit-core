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

    fn record_only_route_preserves_exact_requested_attempt<T>(
        requested: Option<T>, enrolled: bool,
    ) -> (route: Result<Option<T>, ()>)
        ensures
            requested.is_none() ==> route == Ok(None),
            requested.is_some() && enrolled ==> route == Ok(requested),
            requested.is_some() && !enrolled ==> route == Err(()),
    {
        retained_record_exact_request!(requested, enrolled)
    }

    #[cfg(cockpit_verus_negative_retained_attempt)]
    fn recording_intake_cannot_substitute_a_different_attempt() {
        let route = record_only_route_preserves_exact_requested_attempt(Some(7u64), true);
        proof { assert(route == Ok(Some(8u64))); }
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

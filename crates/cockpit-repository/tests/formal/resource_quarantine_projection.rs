use vstd::prelude::*;

#[path = "../../src/resource_quarantine_projection_rule.rs"]
mod rule;

use rule::resource_reservation_quarantine_projection;

verus! {
    fn quarantine_reporting_keeps_only_current_repository_generation(
        same_repository: bool,
        registration_generation: Option<u64>,
        held_generation: u64,
    ) -> (report: (Option<u64>, bool))
        ensures
            report.0 == (if same_repository { registration_generation } else { None }),
            report.1 == (report.0 != Some(held_generation)),
    {
        resource_reservation_quarantine_projection!(
            same_repository,
            registration_generation,
            held_generation
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_occupation_is_not_reported() {
        let report = quarantine_reporting_keeps_only_current_repository_generation(
            true, Some(2), 1,
        );
        proof {
            assert(!report.1);
        }
    }
}

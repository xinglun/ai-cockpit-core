use vstd::prelude::*;

#[path = "../../src/environment_drift_record_rule.rs"]
mod rule;

use rule::{environment_drift_history_matches, environment_drift_record_route};

verus! {
    fn record_route(
        repository_matches: bool,
        generation_matches: bool,
        work_item_matches: bool,
        observed_equals_predecessor: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 == !observed_equals_predecessor,
            route.1 == (
                observed_equals_predecessor
                && repository_matches && generation_matches && work_item_matches
            ),
            !(route.0 && route.1),
            (!repository_matches || !generation_matches || !work_item_matches) ==> !route.1,
    {
        let has_previous = environment_drift_history_matches!(
            repository_matches,
            generation_matches,
            work_item_matches
        );
        environment_drift_record_route!(observed_equals_predecessor, has_previous)
    }

    #[cfg(cockpit_verus_negative)]
    fn unchanged_environment_must_not_append_another_event() {
        let route = record_route(true, true, true, true);
        proof {
            assert(route.0);
        }
    }
}

fn main() {}

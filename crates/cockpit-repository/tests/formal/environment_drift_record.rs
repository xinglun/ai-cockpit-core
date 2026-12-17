use vstd::prelude::*;

#[path = "../../src/environment_drift_record_rule.rs"]
mod rule;

use rule::{
    environment_drift_history_matches, environment_drift_record_route,
    environment_drift_scope_allows_record,
};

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

    fn locked_provider_history_does_not_discard_eligible_events(
        binding_matches_event_repository: bool,
        matches_registration_repository: bool,
        generation_matches: bool,
        work_item_matches: bool,
    ) -> (candidate: bool)
        ensures
            candidate == (binding_matches_event_repository && generation_matches && work_item_matches),
            (binding_matches_event_repository && matches_registration_repository
                && generation_matches && work_item_matches) ==> candidate,
    {
        environment_drift_history_matches!(
            binding_matches_event_repository,
            generation_matches,
            work_item_matches
        )
    }

    fn scoped_drift_write_requires_the_same_fresh_registration(
        requires_exact_current: bool,
        observed_matches_current: bool,
    ) -> (allowed: bool)
        ensures
            allowed == (!requires_exact_current || observed_matches_current),
            (requires_exact_current && !observed_matches_current) ==> !allowed,
    {
        environment_drift_scope_allows_record!(requires_exact_current, observed_matches_current)
    }

    #[cfg(cockpit_verus_negative_locked_provider_drift_write)]
    fn changed_provider_registration_cannot_append_drift() {
        let allowed = scoped_drift_write_requires_the_same_fresh_registration(true, false);
        proof {
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative_locked_provider_drift_filter)]
    fn foreign_provider_history_must_not_enter_the_locked_lane() {
        let candidate = locked_provider_history_does_not_discard_eligible_events(true, true, true, false);
        proof {
            assert(candidate);
        }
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

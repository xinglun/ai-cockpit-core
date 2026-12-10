use vstd::prelude::*;

#[path = "../../src/coordination_recovery_binding_rule.rs"]
mod rule;

use rule::exact_impact_recovery_binding;

verus! {
    fn exact_event_and_current_consumer_required_for_recovery(
        event_matches: bool,
        provider_matches: bool,
        consumer_matches: bool,
        provider_repository_matches: bool,
        consumer_repository_matches: bool,
        event_generation: u64,
        current_provider_generation: u64,
        requested_consumer_generation: u64,
        current_consumer_generation: u64,
    ) -> (allowed: bool)
        ensures
            allowed <==> (
                event_matches && provider_matches && consumer_matches
                    && provider_repository_matches && consumer_repository_matches
                    && event_generation <= current_provider_generation
                    && requested_consumer_generation == current_consumer_generation
            ),
    {
        exact_impact_recovery_binding!(
            event_matches,
            provider_matches,
            consumer_matches,
            provider_repository_matches,
            consumer_repository_matches,
            event_generation <= current_provider_generation,
            requested_consumer_generation == current_consumer_generation
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn mismatched_event_cannot_write_recovery() {
        let allowed = exact_event_and_current_consumer_required_for_recovery(
            false, true, true, true, true, 2, 3, 4, 4,
        );
        proof {
            assert(allowed);
        }
    }
}

fn main() {}

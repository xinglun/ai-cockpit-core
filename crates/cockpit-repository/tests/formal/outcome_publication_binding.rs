use vstd::prelude::*;

#[path = "../../src/outcome_publication_binding_rule.rs"]
mod rule;

use rule::outcome_provider_binding;

verus! {
    enum OutcomeProviderBinding {
        Exact,
        ForeignRepository,
        StaleGeneration,
    }

    fn select_outcome_provider_binding(
        repository_matches: bool,
        current_generation: bool,
    ) -> (binding: OutcomeProviderBinding)
        ensures
            (binding is Exact) <==> (repository_matches && current_generation),
            (binding is ForeignRepository) <==> !repository_matches,
            (binding is StaleGeneration) <==> (repository_matches && !current_generation),
    {
        outcome_provider_binding!(repository_matches, current_generation)
    }

    fn outcome_provider_binding_compares_registration_and_event_identity(
        registered_repository: u128,
        event_repository: u128,
        registered_generation: u64,
        event_generation: u64,
    ) -> (binding: OutcomeProviderBinding)
        ensures
            (binding is Exact) <==> (registered_repository == event_repository
                && registered_generation == event_generation),
            (binding is ForeignRepository) <==> (registered_repository != event_repository),
            (binding is StaleGeneration) <==> (registered_repository == event_repository
                && registered_generation != event_generation),
    {
        outcome_provider_binding!(registered_repository, event_repository, registered_generation, event_generation)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_foreign_repository_must_not_publish_for_a_matching_generation() {
        let binding = select_outcome_provider_binding(false, true);
        proof {
            assert(binding is Exact);
        }
    }
}

fn main() {}

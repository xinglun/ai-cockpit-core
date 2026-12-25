pub(super) enum OutcomeProviderBinding {
    Exact,
    ForeignRepository,
    StaleGeneration,
}

macro_rules! outcome_provider_binding {
    ($registered_repository:expr, $event_repository:expr, $registered_generation:expr, $event_generation:expr $(,)?) => {
        outcome_provider_binding!(
            $registered_repository == $event_repository,
            $registered_generation == $event_generation
        )
    };
    ($repository_matches:expr, $current_generation:expr) => {
        if !$repository_matches {
            OutcomeProviderBinding::ForeignRepository
        } else if !$current_generation {
            OutcomeProviderBinding::StaleGeneration
        } else {
            OutcomeProviderBinding::Exact
        }
    };
}

pub(super) use outcome_provider_binding;

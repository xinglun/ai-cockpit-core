pub(super) enum OutcomeProviderBinding {
    Exact,
    ForeignRepository,
    StaleGeneration,
}

macro_rules! outcome_provider_binding {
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

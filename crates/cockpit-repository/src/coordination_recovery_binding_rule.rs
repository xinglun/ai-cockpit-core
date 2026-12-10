macro_rules! exact_impact_recovery_binding {
    (
        $event_matches:expr,
        $provider_matches:expr,
        $consumer_matches:expr,
        $provider_repository_matches:expr,
        $consumer_repository_matches:expr,
        $provider_covers_event:expr,
        $consumer_is_current:expr
    ) => {
        $event_matches
            && $provider_matches
            && $consumer_matches
            && $provider_repository_matches
            && $consumer_repository_matches
            && $provider_covers_event
            && $consumer_is_current
    };
}

pub(super) use exact_impact_recovery_binding;

macro_rules! activation_response_source_matches {
    ($request_matches:expr, $response_matches:expr, $actor_matches:expr, $time_matches:expr) => {
        $request_matches && $response_matches && $actor_matches && $time_matches
    };
}

macro_rules! activation_recovery_publication_matches {
    ($request_current:expr, $raw_inputs_current:expr, $source_current:expr) => {
        $request_current && $raw_inputs_current && $source_current
    };
}

pub(super) use {activation_recovery_publication_matches, activation_response_source_matches};

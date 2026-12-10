macro_rules! may_acknowledge_current_request {
    ($request_matches:expr, $target_matches:expr, $repository_matches:expr, $current_generation:expr, $still_requested:expr) => {
        $request_matches
            && $target_matches
            && $repository_matches
            && $current_generation
            && $still_requested
    };
}

pub(super) use may_acknowledge_current_request;

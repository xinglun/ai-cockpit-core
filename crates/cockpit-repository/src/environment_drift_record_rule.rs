macro_rules! environment_drift_history_matches {
    ($eq:ident, $event:expr, $binding:expr => $registration:expr) => {
        $eq!($binding.repository_id, $registration.repository_id)
            && $binding.provider_generation == $registration.generation
            && $eq!($event.work_item_id, $registration.work_item_id)
    };
}

macro_rules! environment_drift_record_route {
    ($eq:ident, $previous_digest:expr => $observed_digest:expr, $previous:expr) => {{
        let same_digest = $eq!($previous_digest, $observed_digest);
        (!same_digest, same_digest && $previous.is_some())
    }};
}

macro_rules! environment_drift_native_eq {
    ($left:expr, $right:expr) => {
        $left == $right
    };
}

pub(crate) use environment_drift_native_eq;

macro_rules! environment_drift_latest_history {
    ($previous:expr, $candidate:expr, $prior:ident, $next:ident => $prefer_next:expr) => {{
        let $next = $candidate;
        match $previous {
            Some($prior) if !$prefer_next => Some($prior),
            _ => Some($next),
        }
    }};
    ($previous:expr, $candidate:expr) => {
        environment_drift_latest_history!(
            $previous,
            $candidate,
            prior,
            next => next.1.sequence >= prior.1.sequence
        )
    };
}

pub(crate) use {
    environment_drift_history_matches, environment_drift_latest_history,
    environment_drift_record_route,
};

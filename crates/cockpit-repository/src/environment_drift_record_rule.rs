macro_rules! environment_drift_history_matches {
    ($repository_matches:expr, $generation_matches:expr, $work_item_matches:expr) => {
        $repository_matches && $generation_matches && $work_item_matches
    };
}

macro_rules! environment_drift_record_route {
    ($same_digest:expr, $has_previous:expr) => {
        (!$same_digest, $same_digest && $has_previous)
    };
}

pub(crate) use {environment_drift_history_matches, environment_drift_record_route};

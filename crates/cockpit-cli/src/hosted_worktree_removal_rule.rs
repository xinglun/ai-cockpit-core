macro_rules! hosted_removal_route {
    ($exact_intent:expr, $registered:expr, $target_absent:expr) => {
        (
            $exact_intent && $registered,
            $exact_intent && !$registered && $target_absent,
        )
    };
}

macro_rules! recorded_snapshot_matches {
    ($recorded_absent:expr, $recorded_exact:expr) => {
        $recorded_absent || $recorded_exact
    };
}

pub(super) use {hosted_removal_route, recorded_snapshot_matches};

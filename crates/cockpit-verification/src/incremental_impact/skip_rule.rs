macro_rules! may_accept_unchanged_native_gate {
    ($quality_route:expr, $independently_verified:expr, $is_selected:expr) => {
        $quality_route && $independently_verified && !$is_selected
    };
}

pub(super) use may_accept_unchanged_native_gate;

macro_rules! matches_hosted_impact_route {
    ($pr_event:expr, $pr_stage:expr, $push_event:expr, $merge_stage:expr) => {
        ($pr_event && $pr_stage) || ($push_event && $merge_stage)
    };
}

pub(super) use matches_hosted_impact_route;

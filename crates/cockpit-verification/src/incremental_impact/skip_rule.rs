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

macro_rules! may_use_hosted_workspace_subset {
    ($source_quality_route:expr, $exact_ordinary_gate:expr, $same_tested_scope:expr) => {
        $source_quality_route && $exact_ordinary_gate && $same_tested_scope
    };
}

pub(super) use may_use_hosted_workspace_subset;

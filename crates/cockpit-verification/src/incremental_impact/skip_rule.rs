macro_rules! may_accept_unchanged_native_gate {
    ($quality_route:expr, $independently_verified:expr, $is_selected:expr) => {
        $quality_route && $independently_verified && !$is_selected
    };
}

pub(super) use may_accept_unchanged_native_gate;

macro_rules! matches_hosted_impact_route {
    ($event:expr, $stage:expr, $equal:expr) => {
        matches_hosted_impact_route!(
            ($equal)($event, "pull_request"),
            ($equal)($stage, "pull_request"),
            ($equal)($event, "push"),
            ($equal)($stage, "merge")
        )
    };
    ($pr_event:expr, $pr_stage:expr, $push_event:expr, $merge_stage:expr) => {
        ($pr_event && $pr_stage) || ($push_event && $merge_stage)
    };
}

pub(super) use matches_hosted_impact_route;

macro_rules! hosted_impact_quality_stage {
    ($stage:expr, $equal:expr) => {
        ($equal)($stage, "pull_request") || ($equal)($stage, "merge")
    };
}

pub(super) use hosted_impact_quality_stage;

macro_rules! may_use_hosted_workspace_subset {
    ($stage:expr, $path:expr, $digest:expr, $current:expr, $expected:expr, $equal:expr, $stage_equal:expr, observed) => {
        may_use_hosted_workspace_subset!(hosted_impact_quality_stage!($stage, $stage_equal), $path.is_none() && $digest.is_none(), match $current { Ok(current) => ($equal)(current, $expected), Err(_) => false })
    };
    ($stage:expr, $path:expr, $digest:expr, $risk:expr, $stage_equal:expr, source) => {
        may_use_hosted_workspace_subset!($stage, $path.is_none() && $digest.is_none() && matches!($risk, Some(risk) if risk == "low" || risk == "medium" || risk == "normal"), true, $stage_equal, stage)
    };
    ($stage:expr, $exact_ordinary_gate:expr, $same_tested_scope:expr, $stage_equal:expr, stage) => {
        may_use_hosted_workspace_subset!(hosted_impact_quality_stage!($stage, $stage_equal), $exact_ordinary_gate, $same_tested_scope)
    };
    ($source_quality_route:expr, $exact_ordinary_gate:expr, $same_tested_scope:expr) => {
        $source_quality_route && $exact_ordinary_gate && $same_tested_scope
    };
}

pub(super) use may_use_hosted_workspace_subset;

macro_rules! unchanged_native_witness {
    ($quality_route:expr, $observed:expr, $id:expr, $contains:expr) => {
        match $observed {
            Some((ids, witness)) => {
                unchanged_native_witness!($quality_route, !($contains)(ids, $id), Some(witness))
            }
            None => None,
        }
    };
    ($quality_route:expr, $is_selected:expr, $witness:expr) => {{
        let witness = $witness;
        if may_accept_unchanged_native_gate!($quality_route, witness.is_some(), $is_selected) {
            witness
        } else {
            None
        }
    }};
}

pub(super) use unchanged_native_witness;

macro_rules! present_hosted_identity {
    ($value:expr, $nonempty:expr) => {
        match $value {
            Some(value) => ($nonempty)(value),
            None => false,
        }
    };
}

pub(super) use present_hosted_identity;

macro_rules! exact_hosted_identity {
    ($observed:expr, $expected:expr, $nonempty:expr, $equal:expr) => {
        match ($observed, $expected) {
            (Some(observed), Some(expected)) => {
                ($nonempty)(observed) && ($nonempty)(expected) && ($equal)(observed, expected)
            }
            _ => false,
        }
    };
}

pub(super) use exact_hosted_identity;

macro_rules! hosted_impact_revision_binding {
    ($event:expr, $stage:expr, $observed_base:expr, $expected_base:expr, $tested:expr, $head:expr, $source_head:expr, $tested_manifest:expr, $manifest:expr, $tested_tree:expr, $receipt_digest:expr, $route_equal:expr, $nonempty:expr, $equal:expr, route) => {
        matches_hosted_impact_route!($event, $stage, $route_equal)
            && hosted_impact_revision_binding!(
                ($route_equal)($event, "push") && ($route_equal)($stage, "merge"),
                $observed_base,
                $expected_base,
                $tested,
                $head,
                $source_head,
                $tested_manifest,
                $manifest,
                $tested_tree,
                $receipt_digest,
                $nonempty,
                $equal
            )
    };
    ($matching_push:expr, $observed_base:expr, $expected_base:expr, $tested:expr, $head:expr, $source_head:expr, $tested_manifest:expr, $manifest:expr, $tested_tree:expr, $receipt_digest:expr, $nonempty:expr, $equal:expr) => {{
        let tested = $tested;
        let head = $head;
        present_hosted_identity!(tested, $nonempty)
            && present_hosted_identity!($tested_tree, $nonempty)
            && present_hosted_identity!($receipt_digest, $nonempty)
            && exact_hosted_identity!($source_head, head, $nonempty, $equal)
            && exact_hosted_identity!($tested_manifest, $manifest, $nonempty, $equal)
            && (!$matching_push
                || (exact_hosted_identity!($observed_base, $expected_base, $nonempty, $equal)
                    && exact_hosted_identity!(tested, head, $nonempty, $equal)))
    }};
}

pub(super) use hosted_impact_revision_binding;

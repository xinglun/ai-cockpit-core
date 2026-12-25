macro_rules! exact_native_eq {
    ($left:expr, $right:expr) => {
        $left == $right
    };
}

pub(crate) use exact_native_eq;

macro_rules! may_report_gate_omission {
    ($eq:ident, $current_impact:expr, $mode:expr => $incremental:expr,
        $selected:expr, $gate:expr, $contains:expr) => {
        $current_impact.is_ok() && $eq!($mode, $incremental) && !($contains)($selected, $gate)
    };
}

pub(super) use may_report_gate_omission;

macro_rules! may_accept_prelaunch_refusal {
    (
        compare: $eq:ident,
        schema: $schema:expr, gate: $gate:expr => $expected_gate:expr,
        direct_status: $direct_status:expr,
        refusal: $refusal:expr => $expected_refusal:expr,
        native_exit: $native_exit:expr, capture_complete: $capture_complete:expr,
        capture_null: $capture_null:expr, timed_out: $timed_out:expr,
        spawned: $spawned:expr, cleanup_uncertain: $cleanup_uncertain:expr $(,)?
    ) => {
        $schema == Some(1)
            && $eq!($gate, Some($expected_gate))
            && $direct_status == Some(2)
            && $eq!($refusal, Some($expected_refusal))
            && $native_exit == Some(2)
            && $capture_complete == Some(false)
            && $capture_null
            && $timed_out == Some(false)
            && $spawned == Some(false)
            && $cleanup_uncertain == Some(false)
    };
}

pub(super) use may_accept_prelaunch_refusal;

macro_rules! same_candidate_impact {
    (
        compare: $eq:ident,
        base: $base:expr => $expected_base:expr,
        head: $head:expr => $expected_head:expr,
        route: $route:expr => $expected_route:expr,
        receipt: $receipt:expr => $expected_receipt:expr $(,)?
    ) => {
        $eq!($base, $expected_base)
            && $eq!($head, $expected_head)
            && $eq!($route, $expected_route)
            && $eq!($receipt, $expected_receipt)
    };
}

pub(super) use same_candidate_impact;

macro_rules! selected_gate_membership {
    ($impact:expr, |$current:ident| $impact_required:expr, $impact_order:expr,
        $route_required:expr, $route_order:expr) => {
        match $impact {
            Some($current) => $impact_required && $impact_order,
            None => $route_required && $route_order,
        }
    };
}

pub(crate) use selected_gate_membership;

macro_rules! must_report_native_evidence_gap {
    ($selected:expr, $requires_native:expr, $has_bound_native_result:expr) => {
        $selected && $requires_native && !$has_bound_native_result
    };
}

pub(crate) use must_report_native_evidence_gap;

macro_rules! selected_preflight_gate_is_pending {
    ($selected:expr, $verified_locally:expr, $requires_native:expr) => {
        $selected && (!$verified_locally || $requires_native)
    };
}

pub(crate) use selected_preflight_gate_is_pending;

macro_rules! local_behavior_requirement_satisfied {
    ($runnable:expr, $verified:expr) => {
        !$runnable || $verified
    };
}

pub(crate) use local_behavior_requirement_satisfied;

macro_rules! may_accept_local_behavior_handoff {
    ($all_inputs_mapped:expr, $all_selected_executed:expr) => {
        $all_inputs_mapped && $all_selected_executed
    };
}

pub(crate) use may_accept_local_behavior_handoff;

macro_rules! local_behavior_observation {
    ($runnable:expr, $verified:expr) => {
        if !$runnable {
            (true, false)
        } else {
            (false, $verified)
        }
    };
}

pub(crate) use local_behavior_observation;

macro_rules! permits_authoritative_completion {
    ($diagnose_from:expr, $start:expr) => {
        $diagnose_from.is_none() && $start == 0
    };
}

pub(crate) use permits_authoritative_completion;

macro_rules! may_report_verified_candidate_evidence {
    (
        compare: $eq:ident,
        plan: $probe_plan:expr, diagnostic: $diagnose_from:expr,
        source: $source_after:expr => $source_before:expr,
        policy: $policy_observation:expr => $expected_policy:expr,
        behavior: $behavior_ready:expr, commands: $required_commands:expr => $verified_commands:expr,
        subset: $subset:expr, awaiting_native: $awaiting_native:expr, native_gaps: $native_gap_count:expr $(,)?
    ) => {
        $probe_plan.is_none()
            && $diagnose_from.is_none()
            && $eq!($source_after, $source_before)
            && $eq!($policy_observation, Some($expected_policy))
            && $behavior_ready
            && ($subset)($required_commands, $verified_commands)
            && !$awaiting_native
            && $native_gap_count == 0
    };
}

pub(crate) use may_report_verified_candidate_evidence;

#[cfg_attr(not(target_os = "linux"), allow(unused_macros))]
macro_rules! requires_bound_hosted_candidate_plan {
    ($deadline:expr, $provider_checkout:expr) => {
        $deadline.is_some() || $provider_checkout
    };
}

#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
pub(crate) use requires_bound_hosted_candidate_plan;

macro_rules! exact_shared_ci_pr_source {
    ($eq:ident, $parent_count:expr, $expected_count:expr, $base:expr, $expected_base:expr,
        $source:expr, $expected_source:expr) => {
        $eq!($parent_count, $expected_count)
            && $eq!($base, Some($expected_base))
            && $eq!($source, Some($expected_source))
    };
}

pub(crate) use exact_shared_ci_pr_source;

macro_rules! shared_behavior_capture_allows_success {
    ($stdout_warnings:expr, $stderr_warnings:expr) => {
        $stdout_warnings == Some(0) && $stderr_warnings == 0
    };
}
pub(crate) use shared_behavior_capture_allows_success;

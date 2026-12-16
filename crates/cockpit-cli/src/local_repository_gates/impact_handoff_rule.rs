macro_rules! may_report_gate_omission {
    ($current_impact:expr, $incremental:expr, $gate_selected:expr) => {
        $current_impact && $incremental && !$gate_selected
    };
}

pub(super) use may_report_gate_omission;

macro_rules! may_accept_prelaunch_refusal {
    ($exact_terminal:expr, $no_workload:expr, $cleanup_known_absent:expr) => {
        $exact_terminal && $no_workload && $cleanup_known_absent
    };
}

pub(super) use may_accept_prelaunch_refusal;

macro_rules! same_candidate_impact {
    ($same_base:expr, $same_head:expr, $same_route:expr, $same_validated_receipt:expr) => {
        $same_base && $same_head && $same_route && $same_validated_receipt
    };
}

pub(super) use same_candidate_impact;

macro_rules! selected_gate_membership {
    ($current_impact_membership:expr, $route_membership:expr) => {
        match $current_impact_membership {
            Some(selected) => selected,
            None => $route_membership,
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
    ($fresh:expr, $no_pending_prefix:expr) => {
        $fresh && $no_pending_prefix
    };
}

pub(crate) use permits_authoritative_completion;

macro_rules! may_report_verified_candidate_evidence {
    ($full_execution:expr, $exact_source:expr, $committed_policy_passed:expr,
        $all_executed:expr, $native_complete:expr) => {
        $full_execution
            && $exact_source
            && $committed_policy_passed
            && $all_executed
            && $native_complete
    };
}

pub(crate) use may_report_verified_candidate_evidence;

#[cfg_attr(not(target_os = "linux"), allow(unused_macros))]
macro_rules! requires_bound_hosted_candidate_plan {
    ($bound_step:expr, $provider_checkout:expr) => {
        $bound_step || $provider_checkout
    };
}

#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
pub(crate) use requires_bound_hosted_candidate_plan;

macro_rules! exact_shared_ci_pr_source {
    ($two_parents:expr, $base_matches:expr, $source_matches:expr) => {
        $two_parents && $base_matches && $source_matches
    };
}

pub(crate) use exact_shared_ci_pr_source;

macro_rules! shared_behavior_capture_allows_success {
    ($complete:expr, $stdout_clean:expr, $stderr_clean:expr) => {
        $complete && $stdout_clean && $stderr_clean
    };
}
pub(crate) use shared_behavior_capture_allows_success;

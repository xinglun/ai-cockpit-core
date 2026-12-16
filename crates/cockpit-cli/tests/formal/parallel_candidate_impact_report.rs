use vstd::prelude::*;

#[path = "../../src/local_repository_gates/impact_handoff_rule.rs"]
mod rule;
use rule::requires_bound_hosted_candidate_plan;
use rule::{local_behavior_observation, may_accept_prelaunch_refusal, may_report_gate_omission, same_candidate_impact, selected_gate_membership, must_report_native_evidence_gap, selected_preflight_gate_is_pending, may_accept_local_behavior_handoff, permits_authoritative_completion, may_report_verified_candidate_evidence};

#[path = "../../../cockpit-verification/src/workflow_structure/execution_inventory/admission.rs"]
mod workflow_inventory;

#[path = "../../../cockpit-verification/src/retirement_policy/admission.rs"]
mod retirement_admission;

#[path = "../../../../tests/ci/gate-plan-artifact/src/mac_cleanup_admission.rs"]
mod mac_cleanup;

use rule::{exact_shared_ci_pr_source, shared_behavior_capture_allows_success};

verus! {

    fn exact_shared_ci_pr_source_requires_both_ordered_parents(
        two_parents: bool, base_matches: bool, source_matches: bool,
    ) -> (admitted: bool)
        ensures admitted <==> two_parents && base_matches && source_matches,
    {
        exact_shared_ci_pr_source!(two_parents, base_matches, source_matches)
    }

    #[cfg(cockpit_verus_shared_ci_source_identity_negative)]
    fn matching_pr_source_alone_cannot_authorize_a_shared_scan() {
        let admitted = exact_shared_ci_pr_source_requires_both_ordered_parents(true, false, true);
        proof { assert(admitted); }
    }

    fn hosted_candidate_plan_requires_a_bound_route(
        bound_step: bool,
        provider_checkout: bool,
    ) -> (required: bool)
        ensures
            required <==> bound_step || provider_checkout,
            !bound_step && !provider_checkout ==> !required,
    {
        requires_bound_hosted_candidate_plan!(bound_step, provider_checkout)
    }

    #[cfg(cockpit_verus_hosted_candidate_plan_scope_negative)]
    fn unrelated_nested_checkout_cannot_require_provider_candidate_plan() {
        let required = hosted_candidate_plan_requires_a_bound_route(false, false);
        proof { assert(required); }
    }

    fn diagnostic_candidate_completion_requires_fresh_and_no_pending_prefix(fresh: bool, no_pending: bool) -> (ready: bool)
        ensures ready <==> fresh && no_pending
    {
        permits_authoritative_completion!(fresh, no_pending)
    }

    #[cfg(cockpit_verus_diagnostic_completion_negative)]
    fn diagnostic_candidate_cannot_authorize_handoff() {
        let ready = diagnostic_candidate_completion_requires_fresh_and_no_pending_prefix(false, true);
        proof { assert(ready); }
    }

    fn candidate_preflight_requires_full_execution_and_exact_complete_evidence(
        full_execution: bool,
        exact_source: bool,
        committed_policy_passed: bool,
        all_executed: bool,
        native_complete: bool,
    ) -> (ready: bool)
        ensures
            ready <==> full_execution && exact_source && committed_policy_passed && all_executed && native_complete,
            !full_execution || !exact_source || !committed_policy_passed || !all_executed || !native_complete ==> !ready,
    {
        may_report_verified_candidate_evidence!(full_execution, exact_source, committed_policy_passed, all_executed, native_complete)
    }

    #[cfg(cockpit_verus_short_candidate_preflight_negative)]
    fn a_descriptive_plan_cannot_authorize_even_with_no_pending_checks() {
        let descriptive = candidate_preflight_requires_full_execution_and_exact_complete_evidence(
            false, true, true, true, true
        );
        let without_source_policy = candidate_preflight_requires_full_execution_and_exact_complete_evidence(
            true, true, false, true, true
        );
        let ready = descriptive || without_source_policy;
        proof { assert(ready); }
    }

    fn shared_behavior_needs_complete_clean_capture(
        complete: bool, stdout_clean: bool, stderr_clean: bool,
    ) -> (admitted: bool)
        ensures admitted <==> complete && stdout_clean && stderr_clean
    {
        shared_behavior_capture_allows_success!(complete, stdout_clean, stderr_clean)
    }

    #[cfg(cockpit_verus_shared_behavior_warning_negative)]
    fn dirty_or_incomplete_capture_cannot_pass_shared_behavior() {
        let missing = shared_behavior_needs_complete_clean_capture(false, true, true);
        let stdout_warning = shared_behavior_needs_complete_clean_capture(true, false, true);
        let stderr_warning = shared_behavior_needs_complete_clean_capture(true, true, false);
        proof { assert(missing || stdout_warning || stderr_warning); }
    }

    fn mac_cleanup_requires_current_exact_executable(regular: bool, scope: bool, bytes: bool) -> (reuse: bool)
        ensures reuse <==> regular && scope && bytes
    {
        mac_cleanup::mac_cleanup_cli_may_reuse!(regular, scope, bytes)
    }

    #[cfg(cockpit_verus_mac_cleanup_negative)]
    fn stale_changed_and_missing_mac_cleanup_cli_cannot_be_reused() {
        let stale = mac_cleanup_requires_current_exact_executable(true, false, true);
        let changed = mac_cleanup_requires_current_exact_executable(true, true, false);
        let missing = mac_cleanup_requires_current_exact_executable(false, true, true);
        proof { assert(stale || changed || missing); }
    }

    fn workflow_inventory_requires_current_registration(registered: bool, matches: bool) -> (assigned: bool)
        ensures
            assigned <==> registered && matches,
            !registered || !matches ==> !assigned,
    {
        workflow_inventory::workflow_step_is_assigned!(registered, matches)
    }

    fn native_test_registration_preserves_candidate_route(native: bool, test: bool, behavior: bool) -> (ready: bool)
        ensures
            ready <==> !native || !test || behavior,
            native && test && !behavior ==> !ready,
    {
        workflow_inventory::native_test_has_candidate_route!(native, test, behavior)
    }

    fn workflow_inventory_requires_zero_findings(findings: usize) -> (ready: bool)
        ensures
            ready <==> findings == 0,
    {
        workflow_inventory::workflow_inventory_has_no_findings!(findings)
    }

    #[cfg(cockpit_verus_workflow_inventory_negative)]
    fn workflow_inventory_cannot_assign_missing_or_changed_step() {
        let missing = workflow_inventory_requires_current_registration(false, true);
        let changed = workflow_inventory_requires_current_registration(true, false);
        let missing_native_route = native_test_registration_preserves_candidate_route(true, true, false);
        let accepts_findings = workflow_inventory_requires_zero_findings(3);
        proof { assert(missing || changed || missing_native_route || accepts_findings); }
    }

    fn retirement_requires_baseline_scope_and_exact_current_evidence(
        declarations: usize, baseline_scope: bool, exact_receipts: usize,
    ) -> (ready: bool)
        ensures
            ready <==> declarations == 1 && baseline_scope && exact_receipts == 1,
    {
        retirement_admission::prepared_retirement_may_admit!(declarations, baseline_scope)
            && retirement_admission::retirement_receipt_is_complete!(exact_receipts)
    }

    #[cfg(cockpit_verus_candidate_retirement_negative)]
    fn missing_ambiguous_or_self_approved_retirement_can_pass() {
        let missing = retirement_requires_baseline_scope_and_exact_current_evidence(0, true, 1);
        let self_approved = retirement_requires_baseline_scope_and_exact_current_evidence(1, false, 1);
        let stale = retirement_requires_baseline_scope_and_exact_current_evidence(1, true, 0);
        let duplicate = retirement_requires_baseline_scope_and_exact_current_evidence(1, true, 2);
        proof { assert(missing || self_approved || stale || duplicate); }
    }

    fn omission_requires_current_unselected_impact(current: bool, incremental: bool, selected: bool) -> (omitted: bool)
        ensures
            omitted <==> current && incremental && !selected,
            !current || !incremental || selected ==> !omitted,
    {
        may_report_gate_omission!(current, incremental, selected)
    }

    fn recorded_prelaunch_refusal_requires_exact_no_spawn_and_no_cleanup(exact: bool, no_spawn: bool, no_cleanup: bool) -> (accepted: bool)
        ensures
            accepted <==> exact && no_spawn && no_cleanup,
            !exact || !no_spawn || !no_cleanup ==> !accepted,
    {
        may_accept_prelaunch_refusal!(exact, no_spawn, no_cleanup)
    }

    fn batch_revalidation_requires_the_original_receipt_and_base(same_base: bool, same_head: bool, same_route: bool, same_receipt: bool) -> (current: bool)
        ensures
            current <==> same_base && same_head && same_route && same_receipt,
            !same_base || !same_head || !same_route || !same_receipt ==> !current,
    {
        same_candidate_impact!(same_base, same_head, same_route, same_receipt)
    }

    fn native_gate_uses_current_impact_instead_of_route_membership(impact: Option<bool>, route_selected: bool) -> (selected: bool)
        ensures
            impact == Some(true) ==> selected,
            impact == Some(false) ==> !selected,
            impact.is_none() ==> selected == route_selected,
    {
        selected_gate_membership!(impact, route_selected)
    }

    fn candidate_evidence_gap_projection_requires_a_bound_native_result_to_be_clear(
        selected: bool, requires_native: bool, bound_native_result: bool,
    ) -> (reported: bool)
        ensures
            reported <==> selected && requires_native && !bound_native_result,
            !selected ==> !reported,
    {
        must_report_native_evidence_gap!(selected, requires_native, bound_native_result)
    }

    fn selected_preflight_evidence_cannot_disappear(
        selected: bool, verified_locally: bool, requires_native: bool,
    ) -> (pending: bool)
        ensures
            selected && !verified_locally ==> pending,
            selected && requires_native ==> pending,
            !selected || (verified_locally && !requires_native) ==> !pending,
    {
        selected_preflight_gate_is_pending!(selected, verified_locally, requires_native)
    }

    fn local_behavior_handoff_requires_mapping_and_actual_execution(mapped: bool, executed: bool) -> (ready: bool)
        ensures
            ready <==> mapped && executed,
            !mapped || !executed ==> !ready,
    {
        may_accept_local_behavior_handoff!(mapped, executed)
    }

    fn candidate_behavior_observation_requires_native_match_and_execution(
        runnable: bool, verified_id: bool,
    ) -> (state: (bool, bool))
        ensures
            state.0 <==> !runnable,
            state.1 <==> runnable && verified_id,
            !runnable ==> !state.1,
            runnable && !verified_id ==> !state.0 && !state.1,
    {
        local_behavior_observation!(runnable, verified_id)
    }

    #[cfg(cockpit_verus_candidate_behavior_native_negative)]
    fn an_execution_id_cannot_clear_the_wrong_native_host() {
        let state = candidate_behavior_observation_requires_native_match_and_execution(false, true);
        proof { assert(state.1); }
    }

    #[cfg(cockpit_verus_candidate_behavior_handoff_negative)]
    fn unregistered_input_cannot_be_certified_by_running_another_regression() {
        let ready = local_behavior_handoff_requires_mapping_and_actual_execution(false, true);
        proof { assert(ready); }
    }

    #[cfg(cockpit_verus_candidate_preflight_complete_negative)]
    fn selected_undeclared_gate_cannot_disappear() {
        let pending = selected_preflight_evidence_cannot_disappear(true, false, false);
        proof { assert(!pending); }
    }

    #[cfg(cockpit_verus_native_preflight_evidence_negative)]
    fn selected_native_gap_cannot_be_hidden_without_a_bound_native_result() {
        let reported = candidate_evidence_gap_projection_requires_a_bound_native_result_to_be_clear(true, true, false);
        proof { assert(!reported); }
    }

    #[cfg(cockpit_verus_native_gate_membership_negative)]
    fn prior_route_cannot_launch_an_unselected_impact_gate() {
        let selected = native_gate_uses_current_impact_instead_of_route_membership(Some(false), true);
        proof { assert(selected); }
    }

    #[cfg(cockpit_verus_batch_receipt_negative)]
    fn another_valid_receipt_cannot_stand_in_for_the_original_batch() {
        let same_head_other_base = batch_revalidation_requires_the_original_receipt_and_base(false, true, false, false);
        let same_head_and_route_other_receipt = batch_revalidation_requires_the_original_receipt_and_base(true, true, true, false);
        proof { assert(same_head_other_base || same_head_and_route_other_receipt); }
    }

    #[cfg(cockpit_verus_prelaunch_negative)]
    fn missing_native_prelaunch_record_can_prove_no_spawn() {
        let accepted = recorded_prelaunch_refusal_requires_exact_no_spawn_and_no_cleanup(false, true, true);
        proof { assert(accepted); }
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_candidate_can_claim_an_omitted_gate() {
        let omitted = omission_requires_current_unselected_impact(false, true, false);
        proof { assert(omitted); }
    }
}

fn main() {}

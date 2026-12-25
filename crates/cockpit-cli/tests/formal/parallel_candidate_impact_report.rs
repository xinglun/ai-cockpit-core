use vstd::prelude::*;

#[path = "../../src/local_repository_gates/impact_handoff_rule.rs"]
mod rule;
use rule::requires_bound_hosted_candidate_plan;
use rule::{local_behavior_observation, local_behavior_requirement_satisfied, may_accept_prelaunch_refusal, may_report_gate_omission, same_candidate_impact, selected_gate_membership, must_report_native_evidence_gap, selected_preflight_gate_is_pending, may_accept_local_behavior_handoff, permits_authoritative_completion, may_report_verified_candidate_evidence};

#[path = "../../../cockpit-verification/src/workflow_structure/execution_inventory/admission.rs"]
mod workflow_inventory;

#[path = "../../../cockpit-verification/src/retirement_policy/admission.rs"]
mod retirement_admission;

#[path = "../../../../tests/ci/gate-plan-artifact/src/mac_cleanup_admission.rs"]
mod mac_cleanup;

use rule::{exact_shared_ci_pr_source, shared_behavior_capture_allows_success};

macro_rules! exact_spec_eq {
    ($left:expr, $right:expr) => { spec_eq($left, $right) };
}

verus! {

    proof fn exact_shared_ci_pr_source_requires_both_ordered_parents(
        parents: Seq<Seq<u8>>, expected_base: Seq<u8>, expected_source: Seq<u8>,
    ) -> (admitted: bool)
        ensures
            admitted <==> parents.len() == 2 && parents[0] == expected_base
                && parents[1] == expected_source,
    {
        let expected_count: nat = 2;
        let base = if parents.len() > 0 { Some(parents[0]) } else { None };
        let source = if parents.len() > 1 { Some(parents[1]) } else { None };
        exact_shared_ci_pr_source!(
            exact_spec_eq, parents.len(), expected_count, base, expected_base, source, expected_source
        )
    }

    #[cfg(cockpit_verus_shared_ci_source_identity_negative)]
    proof fn matching_pr_source_alone_cannot_authorize_a_shared_scan() {
        let admitted = exact_shared_ci_pr_source_requires_both_ordered_parents(seq![seq![b'x'], seq![b'h']], seq![b'b'], seq![b'h']);
        assert(admitted);
    }

    fn hosted_candidate_plan_requires_a_bound_route(
        deadline: Option<u64>,
        provider_checkout: bool,
    ) -> (required: bool)
        ensures
            required <==> deadline.is_some() || provider_checkout,
            deadline.is_none() && !provider_checkout ==> !required,
    {
        requires_bound_hosted_candidate_plan!(deadline, provider_checkout)
    }

    #[cfg(cockpit_verus_hosted_candidate_plan_scope_negative)]
    fn unrelated_nested_checkout_cannot_require_provider_candidate_plan() {
        let required = hosted_candidate_plan_requires_a_bound_route(None, false);
        proof { assert(required); }
    }

    fn diagnostic_candidate_completion_requires_fresh_and_no_pending_prefix(
        diagnose_from: Option<u64>, start: usize,
    ) -> (ready: bool)
        ensures ready <==> diagnose_from.is_none() && start == 0
    {
        permits_authoritative_completion!(diagnose_from, start)
    }

    #[cfg(cockpit_verus_diagnostic_completion_negative)]
    fn diagnostic_candidate_cannot_authorize_handoff() {
        let ready = diagnostic_candidate_completion_requires_fresh_and_no_pending_prefix(Some(1), 0);
        proof { assert(ready); }
    }

    ghost struct CandidateSource {
        base: Seq<u8>,
        head: Seq<u8>,
        changes: Seq<(Seq<u8>, ChangeKind)>,
    }

    spec fn commands_subset(required: Set<Seq<u8>>, verified: Set<Seq<u8>>) -> bool {
        required.subset_of(verified)
    }

    proof fn candidate_preflight_requires_full_execution_and_exact_complete_evidence(
        probe_plan: Option<bool>,
        diagnose_from: Option<Seq<u8>>,
        before: CandidateSource,
        after: CandidateSource,
        policy_observation: Option<(Seq<u8>, Seq<u8>)>,
        expected_policy: (Seq<u8>, Seq<u8>),
        behavior_ready: bool,
        required_commands: Set<Seq<u8>>,
        verified_commands: Set<Seq<u8>>,
        awaiting_native: bool,
        native_gap_count: usize,
    ) -> (ready: bool)
        ensures
            ready <==> probe_plan.is_none() && diagnose_from.is_none() && before == after
                && policy_observation == Some(expected_policy) && behavior_ready
                && required_commands.subset_of(verified_commands)
                && !awaiting_native && native_gap_count == 0,
    {
        may_report_verified_candidate_evidence!(
            compare: exact_spec_eq,
            plan: probe_plan, diagnostic: diagnose_from,
            source: after => before,
            policy: policy_observation => expected_policy,
            behavior: behavior_ready, commands: required_commands => verified_commands,
            subset: commands_subset,
            awaiting_native: awaiting_native, native_gaps: native_gap_count,
        )
    }

    #[cfg(cockpit_verus_short_candidate_preflight_negative)]
    proof fn a_descriptive_plan_cannot_authorize_even_with_no_pending_checks() {
        let required = Set::empty().insert(seq![b'g']);
        let base = seq![b'b'];
        let head = seq![b'h'];
        let source = CandidateSource { base, head, changes: Seq::empty() };
        let descriptive = candidate_preflight_requires_full_execution_and_exact_complete_evidence(
            Some(true), None, source, source, Some((base, head)), (base, head), true,
            required, required, false, 0,
        );
        let without_source_policy = candidate_preflight_requires_full_execution_and_exact_complete_evidence(
            None, None, source, source, None, (base, head), true,
            required, required, false, 0,
        );
        let ready = descriptive || without_source_policy;
        assert(ready);
    }

    fn shared_behavior_needs_complete_clean_capture(
        stdout_warnings: Option<usize>, stderr_warnings: usize,
    ) -> (admitted: bool)
        ensures admitted <==> stdout_warnings == Some(0) && stderr_warnings == 0
    {
        shared_behavior_capture_allows_success!(stdout_warnings, stderr_warnings)
    }

    #[cfg(cockpit_verus_shared_behavior_warning_negative)]
    fn dirty_or_incomplete_capture_cannot_pass_shared_behavior() {
        let missing = shared_behavior_needs_complete_clean_capture(None, 0);
        let stdout_warning = shared_behavior_needs_complete_clean_capture(Some(1), 0);
        let stderr_warning = shared_behavior_needs_complete_clean_capture(Some(0), 1);
        proof { assert(missing || stdout_warning || stderr_warning); }
    }

    proof fn mac_cleanup_requires_current_exact_executable(
        regular: bool,
        original_scope: Seq<Seq<u8>>,
        actual_scope: Seq<Seq<u8>>,
        original_sha: Seq<u8>,
        actual_sha: Seq<u8>,
    ) -> (reuse: bool)
        ensures reuse <==> regular && original_scope == actual_scope && original_sha == actual_sha
    {
        mac_cleanup::mac_cleanup_cli_may_reuse!(
            exact_spec_eq, regular, original_scope => actual_scope, original_sha => actual_sha
        )
    }

    #[cfg(cockpit_verus_mac_cleanup_negative)]
    proof fn stale_changed_and_missing_mac_cleanup_cli_cannot_be_reused() {
        let scope = seq![seq![1u8]];
        let other_scope = seq![seq![2u8]];
        let sha = seq![3u8];
        let other_sha = seq![4u8];
        let stale = mac_cleanup_requires_current_exact_executable(true, scope, other_scope, sha, sha);
        let changed = mac_cleanup_requires_current_exact_executable(true, scope, scope, sha, other_sha);
        let missing = mac_cleanup_requires_current_exact_executable(false, scope, scope, sha, sha);
        assert(stale || changed || missing);
    }

    proof fn workflow_inventory_requires_current_registration(
        registered_digest: Option<u64>, actual_digest: u64,
    ) -> (assigned: bool)
        ensures
            assigned <==> registered_digest == Some(actual_digest),
            registered_digest.is_none() ==> !assigned,
    {
        workflow_inventory::workflow_step_is_assigned!(
            registered_digest.is_some(), registered_digest == Some(actual_digest)
        )
    }

    enum CandidatePreflightRoute {
        Behavior,
        Other,
    }

    proof fn native_test_registration_preserves_candidate_route(
        native_requirements: usize,
        command: Seq<Seq<u8>>,
        preflight_route: Option<CandidatePreflightRoute>,
    ) -> (ready: bool)
        ensures
            ready <==> native_requirements == 0 || command.len() < 2
                || command[0] != seq![b'c', b'a', b'r', b'g', b'o']
                || command[1] != seq![b't', b'e', b's', b't']
                || preflight_route == Some(CandidatePreflightRoute::Behavior),
    {
        let cargo_test = command.len() >= 2
            && command[0] == seq![b'c', b'a', b'r', b'g', b'o']
            && command[1] == seq![b't', b'e', b's', b't'];
        workflow_inventory::native_test_has_candidate_route!(
            native_requirements != 0, cargo_test,
            matches!(preflight_route, Some(CandidatePreflightRoute::Behavior))
        )
    }

    proof fn workflow_inventory_requires_zero_findings(findings: usize) -> (ready: bool)
        ensures
            ready <==> findings == 0,
    {
        workflow_inventory::workflow_inventory_has_no_findings!(findings)
    }

    #[cfg(cockpit_verus_workflow_inventory_negative)]
    proof fn workflow_inventory_cannot_assign_missing_or_changed_step() {
        let missing = workflow_inventory_requires_current_registration(None, 1);
        let changed = workflow_inventory_requires_current_registration(Some(2), 1);
        let command = seq![seq![b'c', b'a', b'r', b'g', b'o'], seq![b't', b'e', b's', b't']];
        let missing_native_route = native_test_registration_preserves_candidate_route(1, command, None);
        let accepts_findings = workflow_inventory_requires_zero_findings(3);
        assert(missing || changed || missing_native_route || accepts_findings);
    }

    proof fn retirement_requires_baseline_scope_and_exact_current_evidence(
        declarations: usize,
        baseline_successors: Set<u64>,
        successor: u64,
        exact_receipts: usize,
    ) -> (ready: bool)
        ensures
            ready <==> declarations == 1 && baseline_successors.contains(successor)
                && exact_receipts == 1,
    {
        retirement_admission::prepared_retirement_may_admit!(
            declarations, baseline_successors.contains(successor)
        ) && retirement_admission::retirement_receipt_is_complete!(exact_receipts)
    }

    #[cfg(cockpit_verus_candidate_retirement_negative)]
    proof fn missing_ambiguous_or_self_approved_retirement_can_pass() {
        let baseline = Set::empty().insert(1u64);
        let missing = retirement_requires_baseline_scope_and_exact_current_evidence(0, baseline, 1, 1);
        let self_approved = retirement_requires_baseline_scope_and_exact_current_evidence(1, Set::empty(), 1, 1);
        let stale = retirement_requires_baseline_scope_and_exact_current_evidence(1, baseline, 1, 0);
        let duplicate = retirement_requires_baseline_scope_and_exact_current_evidence(1, baseline, 1, 2);
        assert(missing || self_approved || stale || duplicate);
    }

    enum SelectionMode { Full, Incremental }
    enum ChangeKind { Added, Modified, Deleted, Renamed, Unknown }

    ghost struct ImpactReceipt {
        schema_version: u32,
        kind: Seq<u8>,
        route_receipt_digest: Seq<u8>,
        manifest_digest: Seq<u8>,
        base_revision: Seq<u8>,
        head_revision: Seq<u8>,
        changed_paths: Seq<(Seq<u8>, ChangeKind)>,
        final_candidate: bool,
        mode: SelectionMode,
        selected_gate_ids: Seq<Seq<u8>>,
        execution_order: Seq<Seq<u8>>,
        reason: Seq<u8>,
        receipt_digest: Seq<u8>,
    }

    spec fn gate_member(selected: Set<Seq<u8>>, gate: Seq<u8>) -> bool {
        selected.contains(gate)
    }

    proof fn omission_requires_current_unselected_impact(
        current: Result<(), u8>, mode: SelectionMode, gate: Seq<u8>, selected: Set<Seq<u8>>,
    ) -> (omitted: bool)
        ensures
            omitted <==> current.is_ok() && mode is Incremental && !selected.contains(gate),
            !current.is_ok() || !(mode is Incremental) || selected.contains(gate) ==> !omitted,
    {
        may_report_gate_omission!(exact_spec_eq, current, mode => SelectionMode::Incremental, selected, gate, gate_member)
    }

    ghost struct PrelaunchRecord {
        schema: Option<u64>,
        gate: Option<Seq<u8>>,
        refusal: Option<Seq<u8>>,
        native_exit: Option<i64>,
        capture_complete: Option<bool>,
        capture_null: bool,
        timed_out: Option<bool>,
        spawned: Option<bool>,
        cleanup_uncertain: Option<bool>,
    }

    proof fn recorded_prelaunch_refusal_requires_exact_no_spawn_and_no_cleanup(
        record: Option<PrelaunchRecord>, expected_gate: Seq<u8>, direct_status: Option<i32>,
    ) -> (accepted: bool)
        ensures accepted <==> match record {
            Some(native) => native.schema == Some(1) && native.gate == Some(expected_gate)
                && direct_status == Some(2)
                && native.refusal == Some(seq![b'i', b'm', b'p', b'a', b'c', b't', b'_', b's', b'n', b'a', b'p', b's', b'h', b'o', b't', b'_', b's', b't', b'a', b'l', b'e'])
                && native.native_exit == Some(2) && native.capture_complete == Some(false)
                && native.capture_null && native.timed_out == Some(false)
                && native.spawned == Some(false) && native.cleanup_uncertain == Some(false),
            None => false,
        },
    {
        match record {
            Some(native) => may_accept_prelaunch_refusal!(
                compare: exact_spec_eq,
                schema: native.schema, gate: native.gate => expected_gate, direct_status: direct_status,
                refusal: native.refusal => seq![b'i', b'm', b'p', b'a', b'c', b't', b'_', b's', b'n', b'a', b'p', b's', b'h', b'o', b't', b'_', b's', b't', b'a', b'l', b'e'],
                native_exit: native.native_exit, capture_complete: native.capture_complete,
                capture_null: native.capture_null, timed_out: native.timed_out,
                spawned: native.spawned, cleanup_uncertain: native.cleanup_uncertain,
            ),
            None => false,
        }
    }

    proof fn batch_revalidation_requires_the_original_receipt_and_base(
        observed: (Seq<u8>, Seq<u8>, Seq<u8>, ImpactReceipt),
        expected: (Seq<u8>, Seq<u8>, Seq<u8>, ImpactReceipt),
    ) -> (current: bool)
        ensures current <==> observed == expected,
    {
        same_candidate_impact!(
            compare: exact_spec_eq,
            base: observed.0 => expected.0,
            head: observed.1 => expected.1,
            route: observed.2 => expected.2,
            receipt: observed.3 => expected.3,
        )
    }

    spec fn specimen_impact(receipt_digest: Seq<u8>) -> ImpactReceipt {
        ImpactReceipt {
            schema_version: 2, kind: seq![b'i'], route_receipt_digest: seq![b'r'],
            manifest_digest: seq![b'm'], base_revision: seq![b'b'], head_revision: seq![b'h'],
            changed_paths: Seq::empty(), final_candidate: false, mode: SelectionMode::Incremental,
            selected_gate_ids: Seq::empty(), execution_order: Seq::empty(),
            reason: Seq::empty(), receipt_digest,
        }
    }

    proof fn native_gate_uses_current_impact_instead_of_route_membership(
        gate: Seq<u8>,
        impact: Option<(Set<Seq<u8>>, Set<Seq<u8>>)>,
        route_required: Set<Seq<u8>>,
        route_order: Set<Seq<u8>>,
    ) -> (selected: bool)
        ensures
            selected <==> match impact {
                Some((required, order)) => required.contains(gate) && order.contains(gate),
                None => route_required.contains(gate) && route_order.contains(gate),
            },
    {
        selected_gate_membership!(
            impact,
            |current| current.0.contains(gate),
            current.1.contains(gate),
            route_required.contains(gate),
            route_order.contains(gate)
        )
    }

    proof fn candidate_evidence_gap_projection_requires_a_bound_native_result_to_be_clear(
        gate: Seq<u8>,
        selected: Set<Seq<u8>>,
        native_requirements: usize,
        bound_native_results: Set<Seq<u8>>,
    ) -> (reported: bool)
        ensures
            reported <==> selected.contains(gate) && native_requirements != 0
                && !bound_native_results.contains(gate),
            !selected.contains(gate) ==> !reported,
    {
        must_report_native_evidence_gap!(
            selected.contains(gate), native_requirements != 0, bound_native_results.contains(gate)
        )
    }

    proof fn selected_preflight_evidence_cannot_disappear(
        gate: Seq<u8>,
        selected: Set<Seq<u8>>,
        verified_locally: Set<Seq<u8>>,
        requires_native: Set<Seq<u8>>,
    ) -> (pending: bool)
        ensures
            pending <==> selected.contains(gate)
                && (!verified_locally.contains(gate) || requires_native.contains(gate)),
    {
        selected_preflight_gate_is_pending!(
            selected.contains(gate), verified_locally.contains(gate), requires_native.contains(gate)
        )
    }

    proof fn local_behavior_handoff_requires_mapping_and_actual_execution(
        required_changed_inputs: Set<Seq<u8>>,
        mapped_inputs: Set<Seq<u8>>,
        runnable_obligations: Set<Seq<u8>>,
        verified_executions: Set<Seq<u8>>,
    ) -> (ready: bool)
        ensures
            ready <==> required_changed_inputs.subset_of(mapped_inputs)
                && runnable_obligations.subset_of(verified_executions),
            ready ==> forall|id: Seq<u8>| runnable_obligations.contains(id)
                ==> verified_executions.contains(id),
    {
        let all_runnable_verified = forall|id: Seq<u8>|
            local_behavior_requirement_satisfied!(
                runnable_obligations.contains(id), verified_executions.contains(id)
            );
        may_accept_local_behavior_handoff!(
            required_changed_inputs.subset_of(mapped_inputs),
            all_runnable_verified
        )
    }

    proof fn candidate_behavior_observation_requires_native_match_and_execution(
        required_os: Option<Seq<u8>>,
        required_target: Option<Seq<u8>>,
        observed_os: Seq<u8>,
        observed_target: Option<Seq<u8>>,
        id: Seq<u8>,
        verified_ids: Set<Seq<u8>>,
    ) -> (state: (bool, bool))
        ensures
            state.0 <==> !(required_os.is_none() || required_os == Some(observed_os))
                || !(required_target.is_none() || required_target == observed_target),
            state.1 <==> (required_os.is_none() || required_os == Some(observed_os))
                && (required_target.is_none() || required_target == observed_target)
                && verified_ids.contains(id),
            !(state.0 && state.1),
    {
        let runnable = (required_os.is_none() || required_os == Some(observed_os))
            && (required_target.is_none() || required_target == observed_target);
        local_behavior_observation!(runnable, verified_ids.contains(id))
    }

    #[cfg(cockpit_verus_candidate_behavior_native_negative)]
    proof fn an_execution_id_cannot_clear_the_wrong_native_host() {
        let state = candidate_behavior_observation_requires_native_match_and_execution(
            Some(seq![b'l']), Some(seq![b'x']), seq![b'm'], None, seq![b'g'], Set::empty().insert(seq![b'g']),
        );
        assert(state.1);
    }

    #[cfg(cockpit_verus_candidate_behavior_handoff_negative)]
    proof fn unregistered_input_cannot_be_certified_by_running_another_regression() {
        let changed = Set::empty().insert(seq![1u8]);
        let other_regression = Set::empty().insert(seq![2u8]);
        let ready = local_behavior_handoff_requires_mapping_and_actual_execution(
            changed, Set::empty(), other_regression, other_regression,
        );
        assert(ready);
    }

    #[cfg(cockpit_verus_candidate_preflight_complete_negative)]
    proof fn selected_undeclared_gate_cannot_disappear() {
        let pending = selected_preflight_evidence_cannot_disappear(
            seq![b'g'], Set::empty().insert(seq![b'g']), Set::empty(), Set::empty(),
        );
        assert(!pending);
    }

    #[cfg(cockpit_verus_native_preflight_evidence_negative)]
    proof fn selected_native_gap_cannot_be_hidden_without_a_bound_native_result() {
        let reported = candidate_evidence_gap_projection_requires_a_bound_native_result_to_be_clear(
            seq![b'g'], Set::empty().insert(seq![b'g']), 1, Set::empty(),
        );
        assert(!reported);
    }

    #[cfg(cockpit_verus_native_gate_membership_negative)]
    proof fn prior_route_cannot_launch_an_unselected_impact_gate() {
        let selected = native_gate_uses_current_impact_instead_of_route_membership(
            seq![b'g'], Some((Set::empty(), Set::empty())),
            Set::empty().insert(seq![b'g']), Set::empty().insert(seq![b'g']),
        );
        assert(selected);
    }

    #[cfg(cockpit_verus_batch_receipt_negative)]
    proof fn another_valid_receipt_cannot_stand_in_for_the_original_batch() {
        let base = seq![b'b'];
        let head = seq![b'h'];
        let route = seq![b'r'];
        let receipt = specimen_impact(seq![b'1']);
        let other = specimen_impact(seq![b'2']);
        let same_head_other_base = batch_revalidation_requires_the_original_receipt_and_base(
            (seq![b'x'], head, route, receipt), (base, head, route, receipt)
        );
        let same_head_and_route_other_receipt = batch_revalidation_requires_the_original_receipt_and_base(
            (base, head, route, other), (base, head, route, receipt)
        );
        assert(same_head_other_base || same_head_and_route_other_receipt);
    }

    #[cfg(cockpit_verus_prelaunch_negative)]
    proof fn missing_native_prelaunch_record_can_prove_no_spawn() {
        let accepted = recorded_prelaunch_refusal_requires_exact_no_spawn_and_no_cleanup(None, seq![b'g'], Some(2));
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn stale_candidate_can_claim_an_omitted_gate() {
        let omitted = omission_requires_current_unselected_impact(Err(1), SelectionMode::Incremental, seq![b'g'], Set::empty());
        assert(omitted);
    }
}

fn main() {}

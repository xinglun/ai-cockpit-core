use vstd::prelude::*;

#[path = "../../src/scenario_coverage_record_rule.rs"]
mod rule;

use rule::{scenario_coverage_record_blocks, scenario_material_requirements, scenario_projection_names_exact, scenario_required_contract_mismatch, scenario_required_plan_missing, scenario_unverified_blocks_completion};

verus! {
    spec fn unverified_status() -> Seq<u8> {
        seq![b'u',b'n',b'v',b'e',b'r',b'i',b'f',b'i',b'e',b'd']
    }

    spec fn verified_status() -> Seq<u8> {
        seq![b'v',b'e',b'r',b'i',b'f',b'i',b'e',b'd']
    }

    spec fn error_severity() -> Seq<u8> { seq![b'e',b'r',b'r',b'o',b'r'] }
    spec fn unverified_required_code() -> Seq<u8> {
        seq![b'r',b'e',b'q',b'u',b'i',b'r',b'e',b'd',b'_',b's',b'c',b'e',b'n',b'a',b'r',b'i',b'o',b'_',b'u',b'n',b'v',b'e',b'r',b'i',b'f' ,b'i',b'e',b'd']
    }

    spec fn same_raw_tag(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }

    proof fn blocks_completion(high_risk: bool, required: bool, status: Seq<u8>) -> (result: bool)
        ensures result <==> high_risk && required && status == unverified_status(),
    {
        scenario_unverified_blocks_completion!(high_risk, required, status, unverified_status(), same_raw_tag)
    }

    proof fn pending_required_scene_blocks_high_risk_completion() {
        let blocked = blocks_completion(true, true, unverified_status());
        let ordinary = blocks_completion(false, true, unverified_status());
        let verified = blocks_completion(true, true, verified_status());
        assert(blocked && !ordinary && !verified);
    }

    #[cfg(cockpit_verus_negative_scenario_completion)]
    proof fn an_unverified_required_scene_cannot_complete_high_risk() {
        let blocked = blocks_completion(true, true, unverified_status());
        assert(!blocked);
    }

    proof fn blocks_scenario_coverage_record(
        severity: Seq<u8>,
        unknown_plan_count: u64,
        code: Seq<u8>,
    ) -> (blocks: bool)
        ensures
            severity != error_severity() ==> !blocks,
            severity == error_severity() && code != unverified_required_code() ==> blocks,
            severity == error_severity() && code == unverified_required_code() ==> (blocks == (unknown_plan_count != 0)),
    {
        scenario_coverage_record_blocks!(severity, unknown_plan_count, code, error_severity(), unverified_required_code(), same_raw_tag)
    }

    proof fn only_the_unverified_required_status_has_the_plan_exception() {
        let planned = blocks_scenario_coverage_record(error_severity(), 0, unverified_required_code());
        let unplanned = blocks_scenario_coverage_record(error_severity(), 1, unverified_required_code());
        let invalid = blocks_scenario_coverage_record(error_severity(), 0, seq![1u8]);
        assert(!planned && unplanned && invalid);
    }

    proof fn records_required_flag_drift(declared: Option<bool>, projected: Option<bool>) -> (mismatch: bool)
        ensures mismatch == match (declared, projected) {
            (Some(declared), Some(projected)) => declared != projected,
            _ => false,
        },
    {
        scenario_required_contract_mismatch!(declared, projected)
    }

    spec fn same_scenario_names(declared: Seq<Seq<u8>>, projected: Seq<Seq<u8>>) -> bool {
        declared == projected
    }

    proof fn exact_scenario_projection_has_the_same_names_and_row_count(
        declared: Seq<Seq<u8>>, projected_distinct: Seq<Seq<u8>>, projected_rows: nat,
    ) -> (exact: bool)
        ensures exact <==> declared == projected_distinct && projected_rows == declared.len(),
    {
        scenario_projection_names_exact!(
            declared, projected_distinct, projected_rows, declared.len(), same_scenario_names
        )
    }

    spec fn normalized_nonempty(value: Option<Seq<u8>>) -> bool {
        match value { Some(bytes) => bytes.len() > 0, None => false }
    }

    proof fn required_pending_scenario_needs_both_actual_plan_fields(
        status: Seq<u8>, required: bool, expected: Option<Seq<u8>>, plan: Option<Seq<u8>>,
    ) -> (missing: bool)
        ensures missing <==> status == unverified_status() && required &&
            !(normalized_nonempty(expected) && normalized_nonempty(plan)),
    {
        scenario_required_plan_missing!(status, unverified_status(), required, expected, plan, normalized_nonempty, same_raw_tag)
    }

    spec fn not_applicable_status() -> Seq<u8> {
        seq![b'n',b'o',b't',b'_',b'a',b'p',b'p',b'l',b'i',b'c',b'a',b'b',b'l',b'e']
    }

    spec fn valid_normalized_evidence(items: Seq<Seq<u8>>) -> bool {
        items.len() > 0 && forall|index: int| 0 <= index < items.len() ==> items[index].len() > 0
    }

    proof fn verified_and_inapplicable_status_require_actual_material(
        status: Seq<u8>, evidence: Option<Seq<Seq<u8>>>, reason: Option<Seq<u8>>,
    ) -> (missing: (bool, bool))
        ensures
            missing.0 <==> status == verified_status() && !match evidence {
                Some(items) => valid_normalized_evidence(items), None => false,
            },
            missing.1 <==> status == not_applicable_status() && !normalized_nonempty(reason),
    {
        scenario_material_requirements!(
            status, verified_status(), not_applicable_status(), evidence, reason,
            valid_normalized_evidence, normalized_nonempty, same_raw_tag
        )
    }

    #[cfg(cockpit_verus_negative_scenario_missing_material)]
    proof fn empty_evidence_or_reason_cannot_support_terminal_status() {
        let missing_evidence = verified_and_inapplicable_status_require_actual_material(
            verified_status(), Some(seq![Seq::<u8>::empty()]), None,
        );
        let missing_reason = verified_and_inapplicable_status_require_actual_material(
            not_applicable_status(), None, None,
        );
        assert(!missing_evidence.0 || !missing_reason.1);
    }

    #[cfg(cockpit_verus_negative_scenario_duplicate_projection)]
    proof fn duplicate_summary_rows_cannot_match_the_exact_contract_projection() {
        let declared = seq![seq![b'a'],seq![b'b']];
        let exact = exact_scenario_projection_has_the_same_names_and_row_count(declared, declared, 3);
        assert(exact);
    }

    #[cfg(cockpit_verus_negative_scenario_missing_plan_field)]
    proof fn missing_verification_plan_cannot_count_as_a_planned_required_scenario() {
        let missing = required_pending_scenario_needs_both_actual_plan_fields(
            unverified_status(), true, Some(seq![1u8]), None,
        );
        assert(!missing);
    }

    proof fn neither_direction_of_required_flag_drift_is_excused_by_a_ready_plan() {
        let downgrade = records_required_flag_drift(Some(true), Some(false));
        let upgrade = records_required_flag_drift(Some(false), Some(true));
        let exact_required = records_required_flag_drift(Some(true), Some(true));
        let exact_optional = records_required_flag_drift(Some(false), Some(false));
        let blocks_downgrade = if downgrade { blocks_scenario_coverage_record(error_severity(), 0, seq![1u8]) } else { false };
        let blocks_upgrade = if upgrade { blocks_scenario_coverage_record(error_severity(), 0, seq![1u8]) } else { false };
        assert(blocks_downgrade && blocks_upgrade);
        assert(!exact_required && !exact_optional);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn a_required_scenario_cannot_become_optional() {
        let drift = records_required_flag_drift(Some(true), Some(false));
        assert(!drift);
    }

    #[cfg(cockpit_verus_negative_scenario_plan)]
    proof fn a_ready_plan_cannot_excuse_other_errors() {
        let blocks = blocks_scenario_coverage_record(error_severity(), 0, seq![1u8]);
        assert(!blocks);
    }
}

fn main() {}

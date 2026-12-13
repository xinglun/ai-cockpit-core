use vstd::prelude::*;

#[path = "../../src/scenario_coverage_record_rule.rs"]
mod rule;

use rule::{scenario_coverage_record_blocks, scenario_required_contract_mismatch, scenario_unverified_blocks_completion};

verus! {
    fn blocks_completion(high_risk: bool, required: bool, unverified: bool) -> (result: bool)
        ensures result <==> high_risk && required && unverified,
    {
        scenario_unverified_blocks_completion!(high_risk, required, unverified)
    }

    fn pending_required_scene_blocks_high_risk_completion() {
        let blocked = blocks_completion(true, true, true);
        let ordinary = blocks_completion(false, true, true);
        let verified = blocks_completion(true, true, false);
        proof { assert(blocked && !ordinary && !verified); }
    }

    #[cfg(cockpit_verus_negative_scenario_completion)]
    fn an_unverified_required_scene_cannot_complete_high_risk() {
        let blocked = blocks_completion(true, true, true);
        proof { assert(!blocked); }
    }

    fn blocks_scenario_coverage_record(
        is_error: bool,
        plan_is_ready: bool,
        is_unverified_required: bool,
    ) -> (blocks: bool)
        ensures
            !is_error ==> !blocks,
            is_error && !is_unverified_required ==> blocks,
            is_error && is_unverified_required ==> (blocks == !plan_is_ready),
    {
        scenario_coverage_record_blocks!(is_error, plan_is_ready, is_unverified_required)
    }

    fn only_the_unverified_required_status_has_the_plan_exception() {
        let planned = blocks_scenario_coverage_record(true, true, true);
        let unplanned = blocks_scenario_coverage_record(true, false, true);
        let invalid = blocks_scenario_coverage_record(true, true, false);
        proof {
            assert(!planned && unplanned && invalid);
        }
    }

    fn records_required_flag_drift(declared: bool, projected: bool) -> (mismatch: bool)
        ensures mismatch == (declared != projected),
    {
        scenario_required_contract_mismatch!(declared, projected)
    }

    fn neither_direction_of_required_flag_drift_is_excused_by_a_ready_plan() {
        let downgrade = records_required_flag_drift(true, false);
        let upgrade = records_required_flag_drift(false, true);
        let exact_required = records_required_flag_drift(true, true);
        let exact_optional = records_required_flag_drift(false, false);
        let blocks_downgrade = blocks_scenario_coverage_record(downgrade, true, false);
        let blocks_upgrade = blocks_scenario_coverage_record(upgrade, true, false);
        proof {
            assert(blocks_downgrade && blocks_upgrade);
            assert(!exact_required && !exact_optional);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_required_scenario_cannot_become_optional() {
        let drift = records_required_flag_drift(true, false);
        proof {
            assert(!drift);
        }
    }

    #[cfg(cockpit_verus_negative_scenario_plan)]
    fn a_ready_plan_cannot_excuse_other_errors() {
        let blocks = blocks_scenario_coverage_record(true, true, false);
        proof {
            assert(!blocks);
        }
    }
}

fn main() {}

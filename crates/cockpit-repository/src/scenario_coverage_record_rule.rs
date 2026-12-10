macro_rules! scenario_coverage_record_blocks {
    ($is_error:expr, $plan_is_ready:expr, $is_unverified_required:expr) => {
        $is_error && !($plan_is_ready && $is_unverified_required)
    };
}

macro_rules! scenario_required_contract_mismatch {
    ($declared:expr, $projected:expr) => {
        $declared != $projected
    };
}

pub(super) use {scenario_coverage_record_blocks, scenario_required_contract_mismatch};

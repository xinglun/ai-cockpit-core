macro_rules! scenario_coverage_record_blocks {
    ($severity:expr, $plan_unknown_count:expr, $code:expr, $error:expr, $unverified_required:expr, $equal:expr) => {
        ($equal)($severity, $error)
            && !($plan_unknown_count == 0 && ($equal)($code, $unverified_required))
    };
}

macro_rules! scenario_required_contract_mismatch {
    ($declared:expr, $projected:expr) => {
        match ($declared, $projected) {
            (Some(declared), Some(projected)) => declared != projected,
            _ => false,
        }
    };
}

macro_rules! scenario_unverified_blocks_completion {
    ($high_risk:expr, $required:expr, $status:expr, $unverified:expr, $equal:expr) => {
        $high_risk && $required && ($equal)($status, $unverified)
    };
}

macro_rules! scenario_projection_names_exact {
    ($declared:expr, $projected:expr, $projected_count:expr, $declared_count:expr, $equal_names:expr) => {
        $projected_count == $declared_count && ($equal_names)($declared, $projected)
    };
}

macro_rules! scenario_required_plan_missing {
    ($status:expr, $unverified:expr, $required:expr, $expected:expr, $plan:expr, $nonempty:expr, $equal:expr) => {
        ($equal)($status, $unverified)
            && $required
            && !(($nonempty)($expected) && ($nonempty)($plan))
    };
}

macro_rules! scenario_material_requirements {
    ($status:expr, $verified:expr, $not_applicable:expr, $evidence:expr, $reason:expr, $valid_evidence:expr, $nonempty:expr, $equal:expr) => {{
        let status = $status;
        (
            ($equal)(status, $verified)
                && !match $evidence {
                    Some(items) => ($valid_evidence)(items),
                    None => false,
                },
            ($equal)(status, $not_applicable) && !($nonempty)($reason),
        )
    }};
}

pub(super) use {
    scenario_coverage_record_blocks, scenario_material_requirements,
    scenario_projection_names_exact, scenario_required_contract_mismatch,
    scenario_required_plan_missing, scenario_unverified_blocks_completion,
};

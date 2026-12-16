macro_rules! workflow_step_is_assigned {
    ($registered:expr, $matches:expr) => {
        $registered && $matches
    };
}

pub(crate) use workflow_step_is_assigned;

macro_rules! native_test_has_candidate_route {
    ($native:expr, $test:expr, $candidate_behavior:expr) => {
        !$native || !$test || $candidate_behavior
    };
}

pub(crate) use native_test_has_candidate_route;

macro_rules! workflow_inventory_has_no_findings {
    ($finding_count:expr) => {
        $finding_count == 0
    };
}

pub(crate) use workflow_inventory_has_no_findings;

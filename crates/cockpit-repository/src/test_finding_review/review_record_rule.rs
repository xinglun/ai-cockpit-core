macro_rules! test_finding_plan_is_reviewable {
    ($reviewed_plan:expr, $current_plan:expr, $schema_version:expr, $findings:expr, $ineligible:expr) => {
        $reviewed_plan == $current_plan && $schema_version == 1 && $findings > 0 && $ineligible == 0
    };
}

pub(super) use test_finding_plan_is_reviewable;

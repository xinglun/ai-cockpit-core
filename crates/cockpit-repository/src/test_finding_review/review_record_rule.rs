macro_rules! test_finding_plan_is_reviewable {
    ($exact_plan:expr, $supported:expr, $has_finding:expr, $all_eligible:expr) => {
        $exact_plan && $supported && $has_finding && $all_eligible
    };
}

pub(super) use test_finding_plan_is_reviewable;

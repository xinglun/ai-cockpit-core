macro_rules! plan_check {
    ($matched:expr, $selected:expr, $prerequisites_passed:expr, $host_applicable:expr) => {
        if !$matched {
            OwedPlan::NotOwed
        } else if !$host_applicable {
            OwedPlan::NotRun
        } else if $selected {
            OwedPlan::LeftToPackageRun
        } else if $prerequisites_passed {
            OwedPlan::RunExact
        } else {
            OwedPlan::NotRun
        }
    };
}

macro_rules! judge_check {
    (
        $target_present:expr,
        $prerequisites_proven:expr,
        $started:expr,
        $command_succeeded:expr,
        $names:expr,
        $all_passed:path
    ) => {
        if !$target_present {
            CheckVerdict::Failed
        } else if !$started {
            CheckVerdict::NotRun
        } else if $prerequisites_proven && $command_succeeded && $all_passed($names) {
            CheckVerdict::Covered
        } else {
            CheckVerdict::Failed
        }
    };
}

pub(super) use {judge_check, plan_check};

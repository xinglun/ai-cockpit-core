macro_rules! same_prepared_subject {
    (
        $file:expr, $expected_file:expr, $model:expr, $expected_model:expr,
        $work_item:expr, $expected_work_item:expr, $repository:expr, $expected_repository:expr $(,)?
    ) => {
        same_prepared_subject!(
            $file == $expected_file && $model == $expected_model,
            $work_item == $expected_work_item,
            $repository == $expected_repository
        )
    };
    ($contract_exact:expr, $work_item_current:expr, $repository_current:expr) => {
        $contract_exact && $work_item_current && $repository_current
    };
}

pub(crate) use same_prepared_subject;

macro_rules! same_configured_review_gate {
    (
        $repository:expr, $expected_repository:expr, $work_item:expr, $expected_work_item:expr,
        $contract:expr, $expected_contract:expr, $endpoint:expr, $expected_endpoint:expr,
        $parent:expr, $expected_parent:expr, $rule:expr, $expected_rule:expr, $current:expr $(,)?
    ) => {
        same_configured_review_gate!(
            $repository == $expected_repository
                && $work_item == $expected_work_item
                && $contract == $expected_contract,
            $endpoint == $expected_endpoint && $parent == $expected_parent,
            $rule == $expected_rule,
            $current
        )
    };
    ($subject:expr, $destination:expr, $rule:expr, $current:expr) => {
        $subject && $destination && $rule && $current
    };
}
pub(crate) use same_configured_review_gate;

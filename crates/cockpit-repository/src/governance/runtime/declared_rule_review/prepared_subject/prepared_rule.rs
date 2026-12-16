macro_rules! same_prepared_subject {
    ($contract_exact:expr, $work_item_current:expr, $repository_current:expr) => {
        $contract_exact && $work_item_current && $repository_current
    };
}

pub(crate) use same_prepared_subject;

macro_rules! same_configured_review_gate {
    ($subject:expr, $destination:expr, $rule:expr, $current:expr) => {
        $subject && $destination && $rule && $current
    };
}
pub(crate) use same_configured_review_gate;

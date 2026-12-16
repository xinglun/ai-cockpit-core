macro_rules! prepared_retirement_may_admit {
    ($baseline_declarations:expr, $baseline_feature_owns_successor:expr) => {
        $baseline_declarations == 1 && $baseline_feature_owns_successor
    };
}

pub(crate) use prepared_retirement_may_admit;

macro_rules! retirement_receipt_is_complete {
    ($exact_receipts:expr) => {
        $exact_receipts == 1
    };
}

pub(crate) use retirement_receipt_is_complete;

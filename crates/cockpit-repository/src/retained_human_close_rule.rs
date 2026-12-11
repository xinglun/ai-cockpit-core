macro_rules! retained_cleanup_may_request_human_close {
    ($retained:expr, $merged:expr, $present:expr, $exact_receipt:expr) => {
        $retained && $merged && $present && $exact_receipt
    };
}

pub(crate) use retained_cleanup_may_request_human_close;

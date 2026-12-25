macro_rules! retained_cleanup_may_request_human_close {
    ($retained:expr, $merged:expr, $present:expr, $receipt_present:expr) => {
        $retained && $merged && $present && $receipt_present
    };
}

macro_rules! retained_cleanup_close_citation_admitted {
    ($confirmed:expr, $expected:expr, $receipt:ident => $cited:expr) => {
        match $expected {
            Some($receipt) => $confirmed && $cited,
            None => false,
        }
    };
}

pub(crate) use {
    retained_cleanup_close_citation_admitted, retained_cleanup_may_request_human_close,
};

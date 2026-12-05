pub(super) enum ReceiptReplacement {
    Completed,
    NonMonotonic,
    Replace,
}

macro_rules! receipt_replacement {
    ($completed:expr, $recorded_attempt:expr, $requested_attempt:expr) => {
        if $completed {
            ReceiptReplacement::Completed
        } else if $requested_attempt <= $recorded_attempt {
            ReceiptReplacement::NonMonotonic
        } else {
            ReceiptReplacement::Replace
        }
    };
}

pub(super) use receipt_replacement;

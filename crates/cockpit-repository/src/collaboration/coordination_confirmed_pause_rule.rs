macro_rules! pause_after_exact_stop_receipt {
    ($validated:expr, $receipt:ident => $record:expr) => {
        match $validated {
            Ok($receipt) => $record,
            Err(error) => Err(error),
        }
    };
}

macro_rules! may_record_pause_for_current_owner {
    ($exact_attempt:expr, $current_owner:expr) => {
        $exact_attempt && $current_owner
    };
}

pub(super) use {may_record_pause_for_current_owner, pause_after_exact_stop_receipt};

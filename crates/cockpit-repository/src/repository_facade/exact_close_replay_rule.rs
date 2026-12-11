macro_rules! may_replay_exact_close {
    ($same_decision:expr, $archive_bound:expr, $valid_receipt:expr) => {
        $same_decision && $archive_bound && $valid_receipt
    };
}

pub(super) use may_replay_exact_close;

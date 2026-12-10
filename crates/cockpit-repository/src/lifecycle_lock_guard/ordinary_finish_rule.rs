macro_rules! unbound_finish_record_present {
    ($plan:expr, $terminal:expr) => {
        ($plan) || ($terminal)
    };
}

macro_rules! old_finish_write_route {
    ($terminal:expr, $complete:expr, $resume:expr, $admitted:expr) => {
        match ($terminal, $complete, $resume, $admitted) {
            (false, true, false, _) => OldFinishWrite::RetireCommittedIntent,
            (false, true, true, _) => OldFinishWrite::ReadCommitted,
            (false, false, true, true) => OldFinishWrite::CommitPendingSummary,
            _ => OldFinishWrite::Hold,
        }
    };
}

pub(super) use {old_finish_write_route, unbound_finish_record_present};

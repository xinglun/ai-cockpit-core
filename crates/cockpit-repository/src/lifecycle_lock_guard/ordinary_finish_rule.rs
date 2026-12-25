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

macro_rules! finish_prefix_step {
    ($gap:expr, $current:expr, $projected:expr, $observed_before:expr, $expected_before:expr) => {{
        let gap = $gap;
        let after = $current == Some($projected);
        let before = $observed_before == $expected_before;
        if before || (!gap && after) {
            Some((gap || !after, after))
        } else {
            None
        }
    }};
}

pub(super) use {finish_prefix_step, old_finish_write_route, unbound_finish_record_present};

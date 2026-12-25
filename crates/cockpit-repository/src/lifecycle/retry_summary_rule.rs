macro_rules! work_item_retry_summary_route {
    ($checkpointed:expr, $finish_ready:expr, $finish_retry_admitted:expr) => {{
        let reset_finish = $finish_ready && $finish_retry_admitted;
        ($checkpointed || reset_finish, reset_finish)
    }};
}

pub(crate) use work_item_retry_summary_route;

macro_rules! finish_gate_prefix {
    ($gate:expr) => {{
        match $gate {
            Some(gate) => {
                gate.len() >= 7
                    && gate[0] == b'f'
                    && gate[1] == b'i'
                    && gate[2] == b'n'
                    && gate[3] == b'i'
                    && gate[4] == b's'
                    && gate[5] == b'h'
                    && gate[6] == b'.'
            }
            None => false,
        }
    }};
}

macro_rules! retry_preflight_non_red {
    ($preflight:expr) => {{
        match $preflight {
            Some(value) => {
                (value.len() == 5
                    && value[0] == b'g'
                    && value[1] == b'r'
                    && value[2] == b'e'
                    && value[3] == b'e'
                    && value[4] == b'n')
                    || (value.len() == 6
                        && value[0] == b'y'
                        && value[1] == b'e'
                        && value[2] == b'l'
                        && value[3] == b'l'
                        && value[4] == b'o'
                        && value[5] == b'w')
            }
            None => false,
        }
    }};
}

macro_rules! typed_work_item_retry_summary_route {
    ($state:expr, $count:expr, $preflight:expr, $failed_gate:expr) => {{
        let checkpointed = matches!($state, Some(ActiveWorkItemSummaryState::Checkpointed));
        let finish_ready = matches!($state, Some(ActiveWorkItemSummaryState::FinishReady));
        let finish_retry_admitted = finish_ready
            && $count == Some(1u64)
            && (retry_preflight_non_red!($preflight) || finish_gate_prefix!($failed_gate));
        work_item_retry_summary_route!(checkpointed, finish_ready, finish_retry_admitted)
    }};
}

pub(crate) use finish_gate_prefix;
pub(crate) use retry_preflight_non_red;
pub(crate) use typed_work_item_retry_summary_route;

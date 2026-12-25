macro_rules! may_read_live_close_usage {
    ($has_finish_snapshot:expr, $is_quarantined:expr) => {
        !$has_finish_snapshot && !$is_quarantined
    };
}

pub(super) use may_read_live_close_usage;

macro_rules! must_validate_live_archive_usage {
    ($bound:expr, $advisory:expr) => {
        !($bound && $advisory)
    };
}

pub(super) use must_validate_live_archive_usage;

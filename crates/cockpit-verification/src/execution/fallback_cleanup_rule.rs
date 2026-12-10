macro_rules! fallback_cleanup_unconfirmed {
    ($direct_reaped:expr, $pipe_unconfirmed:expr, $stopped:expr, $managed_recheck:expr) => {
        !$direct_reaped || $pipe_unconfirmed || ($stopped && !$managed_recheck)
    };
}

pub(super) use fallback_cleanup_unconfirmed;

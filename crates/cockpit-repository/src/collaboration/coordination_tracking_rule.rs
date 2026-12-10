macro_rules! may_track_bound_composition {
    ($current_registration:expr, $running_or_unconfirmed:expr, $needs_tracking:expr) => {
        $current_registration && $running_or_unconfirmed && $needs_tracking
    };
}

pub(super) use may_track_bound_composition;

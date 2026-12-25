macro_rules! head_drift_blocks_current_action {
    ($dependent:expr, $shared_declaration:expr, $shared_reservation:expr) => {
        $dependent || $shared_declaration || $shared_reservation
    };
}

pub(super) use head_drift_blocks_current_action;

macro_rules! registration_scope_allows_action {
    ($unowned_or_unknown:expr, $blocking_impact:expr) => {
        !$unowned_or_unknown && !$blocking_impact
    };
}

pub(super) use registration_scope_allows_action;

macro_rules! may_accept_unchanged_native_gate {
    ($quality_route:expr, $independently_verified:expr, $is_selected:expr) => {
        $quality_route && $independently_verified && !$is_selected
    };
}

pub(super) use may_accept_unchanged_native_gate;

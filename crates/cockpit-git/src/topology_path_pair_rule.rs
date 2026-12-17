macro_rules! topology_path_pair_route {
    ($capture_ok:expr, $known_exit:expr, $time_remaining:expr, $complete_success_pair:expr, $contradictory_root:expr) => {
        if !$capture_ok || !$known_exit || !$time_remaining {
            0u8
        } else if $contradictory_root {
            3u8
        } else if $complete_success_pair {
            1u8
        } else {
            2u8
        }
    };
}

pub(crate) use topology_path_pair_route;

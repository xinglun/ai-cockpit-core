macro_rules! linux_fanout_lane_matches {
    ($version:expr, $role:expr, $identity:expr) => {
        $version && $role && $identity
    };
}

macro_rules! protected_host_write_matches {
    ($actor:expr, $endpoint:expr, $authority:expr, $old:expr) => {
        $actor && $endpoint && $authority && $old
    };
}
pub(super) use protected_host_write_matches;

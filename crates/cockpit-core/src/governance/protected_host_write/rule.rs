macro_rules! protected_host_write_matches {
    ($actor:expr, $endpoint:expr, $authority:expr, $old:expr) => {
        $actor && $endpoint && $authority && $old
    };
}
pub(super) use protected_host_write_matches;

macro_rules! protected_host_write_exact_inputs {
    (
        $executor_canonical:expr, $ordinary_canonical:expr, $current_actor:expr,
        $executor:expr, $ordinary:expr, $endpoint_canonical:expr,
        $expected_endpoint:expr, $locked_endpoint:expr, $expected_epoch:expr, $locked_epoch:expr,
        $snapshot_canonical:expr, $expected_snapshot:expr, $locked_snapshot:expr,
        $previous_canonical:expr, $expected_previous:expr, $locked_previous:expr
    ) => {
        protected_host_write_matches!(
            $executor_canonical
                && $ordinary_canonical
                && $executor != $ordinary
                && $current_actor == $executor,
            $endpoint_canonical && $expected_endpoint == $locked_endpoint,
            $expected_epoch != 0
                && $snapshot_canonical
                && $expected_epoch == $locked_epoch
                && $expected_snapshot == $locked_snapshot,
            $previous_canonical && $expected_previous == $locked_previous
        )
    };
}
pub(super) use protected_host_write_exact_inputs;

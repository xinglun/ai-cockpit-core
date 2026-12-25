macro_rules! linux_fanout_lane_matches {
    ($schema:expr, $observed_nonce:expr, $expected_nonce:expr, $observed_digest:expr, $expected_digest:expr, $equal:expr) => {
        $schema == 1
            && ($equal)($observed_nonce, $expected_nonce)
            && ($equal)($observed_digest, $expected_digest)
    };
}

macro_rules! linux_fanout_execution_matches {
    ($node:expr, $expected_node:expr, $digest:expr, $expected_digest:expr,
        $spawned:expr, $passed:expr, $timed_out:expr, $exit:expr, $signal:expr,
        $uncertainty:expr, $capture_complete:expr, $equal:expr) => {
        ($equal)($node, $expected_node)
            && ($equal)($digest, $expected_digest)
            && $spawned
            && $passed
            && !$timed_out
            && $exit == Some(0)
            && $signal.is_none()
            && $uncertainty.is_none()
            && $capture_complete
    };
}

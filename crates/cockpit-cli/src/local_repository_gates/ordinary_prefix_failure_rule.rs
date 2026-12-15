macro_rules! ordinary_prefix_failure_class {
    ($exact_failure:expr, $launch_error:expr, $check_error:expr) => {
        if !$exact_failure || ($launch_error && $check_error) {
            0u8
        } else if $launch_error {
            2u8
        } else if $check_error {
            1u8
        } else {
            0u8
        }
    };
}

macro_rules! ordinary_main_terminal_is_bound {
    ($schema:expr, $nonce:expr, $challenge:expr, $incomplete:expr) => {
        $schema && $nonce && $challenge && $incomplete
    };
}

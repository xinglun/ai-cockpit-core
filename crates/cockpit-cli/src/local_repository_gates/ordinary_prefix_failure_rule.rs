macro_rules! ordinary_safe_gate_id_width {
    ($length:expr) => {
        $length > 0 && $length <= 128
    };
}

macro_rules! ordinary_safe_gate_id_byte {
    ($byte:expr) => {
        matches!($byte, b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'-' | b'_')
    };
}

macro_rules! ordinary_observation_matches {
    ($gate:expr, $id:expr, $equal:path) => {
        match $gate.id {
            Some(observed) => $equal(observed, $id),
            None => false,
        }
    };
}

macro_rules! ordinary_observation_failed {
    ($gate:expr, $equal:path) => {
        match $gate.state {
            Some(state) => $equal(state, b"failed"),
            None => false,
        }
    };
}

macro_rules! ordinary_gate_scan_step {
    ($first:expr, $ambiguous:expr, $failed:expr, $index:expr, $gate:expr, $id:expr, $equal:path) => {{
        let first = $first;
        let ambiguous = $ambiguous;
        let failed = $failed;
        let gate = $gate;
        if ordinary_observation_matches!(gate, $id, $equal) {
            (
                if first.is_some() { first } else { Some($index) },
                ambiguous || first.is_some(),
                failed || ordinary_observation_failed!(gate, $equal),
            )
        } else {
            (first, ambiguous, failed)
        }
    }};
}

macro_rules! ordinary_gate_selection {
    ($first:expr, $ambiguous:expr, $failed:expr, $mode:expr) => {
        match ($first, $ambiguous, $failed) {
            (Some(index), false, true) => GateSelection::Select(index),
            (Some(_), true, true) if matches!($mode, FailureSearchMode::Main) => {
                GateSelection::StopUnknown
            }
            _ => GateSelection::Continue,
        }
    };
}

macro_rules! ordinary_code_length_matches {
    ($code:expr, $prefix:expr, $id:expr) => {
        $code >= $prefix && $code - $prefix == $id
    };
}

macro_rules! ordinary_code_expected_byte {
    ($prefix:expr, $id:expr, $index:expr) => {
        if $index < $prefix.len() {
            $prefix[$index]
        } else {
            $id[$index - $prefix.len()]
        }
    };
}

macro_rules! ordinary_prefix_failure_class {
    ($exact_gate:expr, $code:expr, $matches:path) => {
        match ($exact_gate, $code) {
            (Some(id), Some(code)) => {
                match (
                    $matches(code, b"gate_launch_failed:", id),
                    $matches(code, b"quality_gate_failed:", id),
                ) {
                    (false, true) => 1u8,
                    (true, false) => 2u8,
                    _ => 0u8,
                }
            }
            _ => 0u8,
        }
    };
}

macro_rules! ordinary_main_terminal_is_bound {
    ($schema:expr, $nonce:expr, $expected_nonce:expr, $challenge:expr, $expected_challenge:expr, $complete:expr, $equal:path) => {
        match ($schema, $nonce, $challenge, $complete) {
            (Some(1), Some(nonce), Some(challenge), Some(false)) => {
                $equal(nonce, $expected_nonce) && $equal(challenge, $expected_challenge)
            }
            _ => false,
        }
    };
}

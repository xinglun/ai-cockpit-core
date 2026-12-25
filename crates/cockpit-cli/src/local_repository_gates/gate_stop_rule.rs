macro_rules! native_gate_clean_record_matches {
    ($eq:ident, $schema:expr, $gate:expr, $expected_gate:expr, $spawned:expr,
        $capture_complete:expr, $cleanup_uncertain:expr) => {
        $schema == Some(1)
            && $eq!($gate, Some($expected_gate))
            && $spawned == Some(true)
            && $capture_complete == Some(true)
            && $cleanup_uncertain == Some(false)
    };
}

macro_rules! native_gate_stop_unconfirmed {
    ($eq:ident, $status:expr, $record:expr, $expected_gate:expr) => {
        match ($status, $record) {
            (Some(_), Some(native)) => !native_gate_clean_record_matches!(
                $eq,
                native.schema,
                native.gate,
                $expected_gate,
                native.spawned,
                native.capture_complete,
                native.cleanup_uncertain
            ),
            _ => true,
        }
    };
}

macro_rules! cleanup_code_scan {
    ($eq:ident, $prior:expr, $code:expr, $cleanup:expr, $publication:expr, $interrupted:expr) => {{
        let prior = $prior;
        let code = $code;
        (
            prior.0 || $eq!(code, Some($cleanup)) || $eq!(code, Some($publication)),
            prior.1 || $eq!(code, Some($interrupted)),
        )
    }};
}

macro_rules! cleanup_summary_unconfirmed {
    ($publication:expr, $scan:expr) => {
        $publication.is_some() || $scan.0
    };
}

macro_rules! development_gate_stop_unconfirmed {
    ($eq:ident, $status:expr, $state:expr, $interrupted_state:expr, $summary:expr) => {
        match $summary {
            Some((publication, scan)) => {
                ($status) != Some(130)
                    || !$eq!($state, Some($interrupted_state))
                    || cleanup_summary_unconfirmed!(publication, scan)
                    || !scan.1
            }
            None => true,
        }
    };
}

macro_rules! gate_reap_poll {
    ($poll:expr, $interrupted:expr) => {
        match $poll {
            Ok(Some(status)) => GateReapPoll::Reaped(status),
            Ok(None) => GateReapPoll::Pending,
            Err(error) if ($interrupted)(&error) => GateReapPoll::Pending,
            Err(error) => GateReapPoll::Failed(error),
        }
    };
}

macro_rules! gate_reap_wait_budget {
    ($remaining:expr, $zero:expr, $maximum:expr) => {{
        let remaining = $remaining;
        if remaining == $zero {
            None
        } else if remaining < $maximum {
            Some(remaining)
        } else {
            Some($maximum)
        }
    }};
}

pub(crate) use {
    cleanup_code_scan, cleanup_summary_unconfirmed, development_gate_stop_unconfirmed,
    gate_reap_poll, gate_reap_wait_budget, native_gate_clean_record_matches,
    native_gate_stop_unconfirmed,
};

#[cfg(test)]
pub(super) fn assert_bound_cleanup_record_cases() {
    use super::impact_handoff_rule::exact_native_eq;
    for (schema, gate, spawned, complete, cleanup, expected) in [
        (
            Some(1),
            Some("gate"),
            Some(true),
            Some(true),
            Some(false),
            true,
        ),
        (
            Some(1),
            Some("foreign"),
            Some(true),
            Some(true),
            Some(false),
            false,
        ),
        (
            None,
            Some("gate"),
            Some(true),
            Some(true),
            Some(false),
            false,
        ),
        (Some(1), Some("gate"), Some(true), None, Some(false), false),
        (Some(1), Some("gate"), Some(true), Some(true), None, false),
    ] {
        assert_eq!(
            native_gate_clean_record_matches!(
                exact_native_eq,
                schema,
                gate,
                "gate",
                spawned,
                complete,
                cleanup
            ),
            expected
        );
    }
    for (gate, spawned, cleanup, complete, expected) in [
        (Some("gate"), Some(false), Some(false), Some(false), true),
        (
            Some("foreign"),
            Some(false),
            Some(false),
            Some(false),
            false,
        ),
        (Some("gate"), None, Some(false), Some(false), false),
        (Some("gate"), Some(false), None, Some(false), false),
        (Some("gate"), Some(false), Some(false), None, false),
    ] {
        assert_eq!(
            super::impact_handoff_rule::may_accept_prelaunch_refusal!(
                compare: exact_native_eq,
                schema: Some(1), gate: gate => "gate", direct_status: Some(2),
                refusal: Some("impact_snapshot_stale") => "impact_snapshot_stale",
                native_exit: Some(2), capture_complete: complete,
                capture_null: true, timed_out: Some(false), spawned: spawned, cleanup_uncertain: cleanup,
            ),
            expected
        );
    }
}

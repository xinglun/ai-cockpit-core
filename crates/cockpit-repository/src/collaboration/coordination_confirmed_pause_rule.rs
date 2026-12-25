macro_rules! pause_after_exact_stop_receipt {
    ($validated:expr, $receipt:ident => $record:expr) => {
        match $validated {
            Ok($receipt) => $record,
            Err(error) => Err(error),
        }
    };
}

macro_rules! may_record_pause_for_current_owner {
    ($observed_attempt:expr => $expected_attempt:expr, $current_owner:expr, $recovery_error:expr) => {
        if may_record_pause_for_current_owner!(
            $observed_attempt == $expected_attempt,
            $current_owner
        ) {
            Ok(())
        } else {
            Err($recovery_error)
        }
    };
    ($exact_attempt:expr, $current_owner:expr) => {
        $exact_attempt && $current_owner
    };
}

pub(super) use {may_record_pause_for_current_owner, pause_after_exact_stop_receipt};

#[cfg(test)]
mod tests {
    use crate::CoordinationError;
    use std::cell::Cell;

    #[test]
    fn confirmed_pause_requires_exact_owner_or_preserves_recovery_error() {
        let recovery_error = || CoordinationError::RecoveryRequired("owner binding changed".into());
        assert!(
            super::may_record_pause_for_current_owner!(
                "attempt" => "attempt", true, recovery_error()
            )
            .is_ok()
        );
        for (attempt, current_owner) in [("stale", true), ("attempt", false), ("stale", false)] {
            let actual = super::may_record_pause_for_current_owner!(
                attempt => "attempt", current_owner, recovery_error()
            );
            assert!(
                matches!(actual, Err(CoordinationError::RecoveryRequired(message)) if message == "owner binding changed")
            );
        }
        let invoked = Cell::new(false);
        let validated: Result<u64, CoordinationError> = Err(CoordinationError::RecoveryRequired(
            "stop unconfirmed".into(),
        ));
        let result = super::pause_after_exact_stop_receipt!(validated, receipt => {
            invoked.set(true);
            Ok(receipt)
        });
        assert!(!invoked.get());
        assert!(
            matches!(result, Err(CoordinationError::RecoveryRequired(message)) if message == "stop unconfirmed")
        );
    }
}

macro_rules! archived_decision_binding_is_valid {
    ($decision:expr => $digest:expr, $nonblank:expr, $equal:expr) => {
        archived_decision_binding_is_valid!(
            $decision.schema_version == 1,
            ($equal)(&$digest, &$decision.binding_digest),
            ($nonblank)(&$decision.recorded_by),
            ($nonblank)(&$decision.reason)
        )
    };
    ($supported_schema:expr, $matching_digest:expr, $recorder_present:expr, $reason_present:expr) => {
        $supported_schema && $matching_digest && $recorder_present && $reason_present
    };
}

macro_rules! archived_approval_is_live {
    ($withdrawn:expr) => {
        !$withdrawn
    };
}

macro_rules! archived_withdrawal_is_bound {
    ($expiry:expr => $prior_approval_present:expr) => {
        $expiry.is_none() && $prior_approval_present
    };
}

macro_rules! archived_decision_bytes_match {
    ($published:expr, $expected:expr, $equal:expr) => {
        ($equal)($published, $expected)
    };
}

macro_rules! archived_approval_expiry_in_window {
    ($expires:expr, $lower:expr, $upper:expr) => {
        $expires > $lower && $expires <= $upper
    };
}

macro_rules! archived_approval_policy_permits_recording {
    ($policy:expr => $local:path) => {
        matches!($policy, $local)
    };
}

macro_rules! archived_approval_evidence_matches {
    (
        $schema:expr, $digest:expr => $expected_digest:expr,
        $decision:expr => $approve:expr, $provenance:expr => $local:expr,
        $owner_verified:expr, $recorder:expr, $reason:expr,
        $expiry:expr, $admitted_at:expr, $nonblank:expr, $equal:expr $(,)?
    ) => {
        $schema == Some(1)
            && matches!($digest, Some(value) if ($equal)(value, $expected_digest))
            && matches!($decision, Some(value) if ($equal)(value, $approve))
            && matches!($provenance, Some(value) if ($equal)(value, $local))
            && $owner_verified == Some(false)
            && matches!($recorder, Some(value) if ($nonblank)(value))
            && matches!($reason, Some(value) if ($nonblank)(value))
            && matches!($expiry, Some(value) if value > $admitted_at)
    };
}

pub(super) use {
    archived_approval_evidence_matches, archived_approval_expiry_in_window,
    archived_approval_is_live, archived_approval_policy_permits_recording,
    archived_decision_binding_is_valid, archived_decision_bytes_match,
    archived_withdrawal_is_bound,
};

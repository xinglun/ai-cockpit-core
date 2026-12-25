macro_rules! verification_admission_binding_matches {
    ($proof:expr, $expected:expr, $trust:expr, $now:expr, $action:expr, $nonblank:expr, $equal:expr) => {{
        let proof = $proof;
        let expected = $expected;
        let trust = $trust;
        ($equal)(&proof.binding, expected)
            && ($equal)(&expected.action, &$action)
            && ($equal)(&proof.issuer, &trust.issuer)
            && ($equal)(&expected.repository_id, &trust.repository_id)
            && ($nonblank)(&proof.caller.actor)
            && ($nonblank)(&proof.caller.authority_source)
            && proof.admitted_at > 0
            && proof.admitted_at <= $now
    }};
}

macro_rules! verification_revocation_checkpoint_matches {
    ($list:expr, $trust:expr, $digest:expr, $signature_valid:expr, $now:expr, $equal:expr) => {{
        let list = $list;
        let trust = $trust;
        ($equal)(&list.issuer, &trust.issuer)
            && list.version != 0
            && list.version >= trust.minimum_revocation_version
            && ($equal)(&$digest, &trust.revocation_checkpoint)
            && $signature_valid
            && $now >= list.valid_from
            && $now < list.valid_until
    }};
}

macro_rules! verification_admission_not_revoked {
    ($list:expr, $expected:expr, $proof:expr, $attempt_contains:expr, $caller_contains:expr) => {{
        let list = $list;
        !($attempt_contains)(&list.revoked_attempts, &$expected.attempt_id)
            && !($caller_contains)(&list.revoked_callers, &$proof.caller.actor)
    }};
}

macro_rules! exact_verification_attempt_matches {
    (
        $computed:expr => $supplied:expr,
        $kind:expr => $expected_kind:expr,
        $state:expr => $expected_state:expr,
        $passed:expr,
        $receipt:expr => $expected_receipt:expr,
        $attempt_fields:expr => $expected_fields:expr,
        $equal:expr
    ) => {
        ($equal)(&$computed, &$supplied)
            && ($equal)(&$kind, &$expected_kind)
            && ($equal)(&$state, &$expected_state)
            && $passed
            && ($equal)(&$receipt, &$expected_receipt)
            && ($equal)(&$attempt_fields, &$expected_fields)
    };
}

pub(super) use {
    exact_verification_attempt_matches, verification_admission_binding_matches,
    verification_admission_not_revoked, verification_revocation_checkpoint_matches,
};

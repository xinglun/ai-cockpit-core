macro_rules! exact_batch_outcome_payload {
    ($kind:expr => $expected_kind:expr,
     $outcome:expr => $expected_outcome:expr,
     $evidence_ref:expr => $expected_evidence_ref:expr,
     $evidence_digest:expr => $expected_evidence_digest:expr,
     $reason:expr => $expected_reason:expr, $equal:expr) => {
        ($equal)(&$kind, &$expected_kind)
            && ($equal)(&$outcome, &$expected_outcome)
            && ($equal)(&$evidence_ref, &$expected_evidence_ref)
            && ($equal)(&$evidence_digest, &$expected_evidence_digest)
            && ($equal)(&$reason, &$expected_reason)
    };
    ($kind:expr => $expected_kind:expr,
     $outcome:expr => $expected_outcome:expr,
     $evidence_ref:expr => $expected_evidence_ref:expr,
     $evidence_digest:expr => $expected_evidence_digest:expr,
     $reason:expr => $expected_reason:expr) => {
        $kind == $expected_kind
            && $outcome == $expected_outcome
            && $evidence_ref == $expected_evidence_ref
            && $evidence_digest == $expected_evidence_digest
            && $reason == $expected_reason
    };
}

pub(super) use exact_batch_outcome_payload;

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;
    use cockpit_protocol::{
        TaskAuthorizationBatchAttemptOutcome::{Failed, Passed},
        TaskAuthorizationBatchEventKind::{CheckOutcomeInspected, CheckOutcomeRecorded},
    };

    #[test]
    fn exact_payload_rejects_each_changed_or_missing_outcome_field() {
        let digest = Digest::sha256_bytes(b"evidence");
        let changed_digest = Digest::sha256_bytes(b"changed evidence");
        let recorded = (
            CheckOutcomeRecorded,
            Some(Passed),
            Some("evidence"),
            Some(&digest),
            "reason",
        );
        let inspected = (
            CheckOutcomeInspected,
            Some(Passed),
            Some("evidence"),
            Some(&digest),
            "reason",
        );
        for expected in [recorded, inspected] {
            let cases = [
                (expected, true),
                (
                    (
                        if expected.0 == CheckOutcomeRecorded {
                            CheckOutcomeInspected
                        } else {
                            CheckOutcomeRecorded
                        },
                        expected.1,
                        expected.2,
                        expected.3,
                        expected.4,
                    ),
                    false,
                ),
                (
                    (expected.0, Some(Failed), expected.2, expected.3, expected.4),
                    false,
                ),
                (
                    (expected.0, None, expected.2, expected.3, expected.4),
                    false,
                ),
                (
                    (
                        expected.0,
                        expected.1,
                        Some("different"),
                        expected.3,
                        expected.4,
                    ),
                    false,
                ),
                (
                    (expected.0, expected.1, None, expected.3, expected.4),
                    false,
                ),
                (
                    (
                        expected.0,
                        expected.1,
                        expected.2,
                        Some(&changed_digest),
                        expected.4,
                    ),
                    false,
                ),
                (
                    (expected.0, expected.1, expected.2, None, expected.4),
                    false,
                ),
                (
                    (
                        expected.0,
                        expected.1,
                        expected.2,
                        expected.3,
                        "changed reason",
                    ),
                    false,
                ),
            ];
            for (observed, matches) in cases {
                assert_eq!(
                    super::exact_batch_outcome_payload!(
                        observed.0 => expected.0,
                        observed.1 => expected.1,
                        observed.2 => expected.2,
                        observed.3 => expected.3,
                        observed.4 => expected.4, PartialEq::eq
                    ),
                    matches
                );
            }
        }
    }
}

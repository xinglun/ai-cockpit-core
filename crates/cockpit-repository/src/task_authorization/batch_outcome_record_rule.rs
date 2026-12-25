pub(super) enum BatchOutcomeRecordRoute<T> {
    Append,
    Replay(T),
    Conflict,
}

macro_rules! batch_outcome_record_route {
    ($reserved:expr, $prior:expr, $existing:ident => $exact_payload:expr) => {
        match $reserved {
            Err(error) => Err(error),
            Ok(()) => Ok(match $prior {
                None => BatchOutcomeRecordRoute::Append,
                Some($existing) if $exact_payload => BatchOutcomeRecordRoute::Replay($existing),
                Some(_) => BatchOutcomeRecordRoute::Conflict,
            }),
        }
    };
}

pub(super) use batch_outcome_record_route;

macro_rules! batch_attempt_event_matches {
    ($kind:expr, $accepted:pat, $operation:expr => $expected_operation:expr,
     $check:expr => $expected_check:expr, $attempt:expr => $expected_attempt:expr, $equal:expr) => {
        matches!($kind, $accepted)
            && ($equal)($operation, $expected_operation)
            && ($equal)(&$check, &Some($expected_check))
            && $attempt == Some($expected_attempt)
    };
}
pub(super) use batch_attempt_event_matches;

#[cfg(test)]
mod tests {
    use super::super::batch_outcome_payload_rule::exact_batch_outcome_payload;
    use super::super::{ensure_reserved_check_attempt, find_check_result};
    use super::*;
    use cockpit_core::Digest;
    use cockpit_protocol::{
        TaskAuthorizationBatchAttemptOutcome, TaskAuthorizationBatchEvent,
        TaskAuthorizationBatchEventKind,
    };
    use std::path::Path;

    fn event(
        kind: TaskAuthorizationBatchEventKind,
        operation: &str,
        check: Option<&str>,
        attempt: Option<u32>,
        sequence: u64,
    ) -> TaskAuthorizationBatchEvent {
        let digest = Digest::sha256_bytes(b"synthetic event identity");
        TaskAuthorizationBatchEvent {
            schema_version: 1,
            repository_id: "repo".into(),
            work_item_id: "WI-BATCH-FIXTURE".into(),
            manifest_digest: digest.clone(),
            grant_id: digest.clone(),
            sequence,
            operation_id: operation.into(),
            kind,
            action: None,
            check_id: check.map(str::to_owned),
            attempt,
            outcome: Some(TaskAuthorizationBatchAttemptOutcome::Passed),
            evidence_ref: Some("local:synthetic".into()),
            evidence_digest: Some(digest.clone()),
            reason: "synthetic exact reason".into(),
            recorded_at: "2026-01-01T00:00:00Z".into(),
            record_digest: digest,
        }
    }

    #[test]
    fn batch_outcome_uses_latest_exact_reserved_key_and_replays_original_event() {
        use TaskAuthorizationBatchEventKind::{
            CheckAttemptReserved, CheckOutcomeInspected, CheckOutcomeRecorded,
        };
        let root = Path::new("synthetic-repository");
        let events = [
            event(CheckAttemptReserved, "op", Some("check"), Some(2), 1),
            event(CheckOutcomeInspected, "op", Some("check"), Some(2), 2),
            event(CheckOutcomeRecorded, "other", Some("check"), Some(2), 3),
            event(CheckOutcomeRecorded, "op", Some("other"), Some(2), 4),
            event(CheckOutcomeRecorded, "op", Some("check"), Some(3), 5),
            event(CheckOutcomeRecorded, "op", Some("check"), Some(2), 6),
            event(CheckOutcomeRecorded, "op", None, Some(2), 7),
            event(CheckOutcomeRecorded, "op", Some("check"), None, 8),
            event(CheckAttemptReserved, "op", Some("check"), Some(4), 9),
        ];
        assert!(ensure_reserved_check_attempt(root, &events, "op", "check", 2).is_ok());
        for (operation, check, attempt) in [
            ("other", "check", 2),
            ("op", "other", 2),
            ("op", "check", 3),
        ] {
            assert!(
                ensure_reserved_check_attempt(root, &events, operation, check, attempt).is_err()
            );
        }
        assert!(find_check_result(&events, "op", "check", 4).is_none());
        let prior = find_check_result(&events, "op", "check", 2).unwrap();
        assert!(std::ptr::eq(prior, &events[5]));
        let route = |reserved, expected_kind, expected_digest: &Digest| {
            batch_outcome_record_route!(reserved, Some(prior), existing => exact_batch_outcome_payload!(
                existing.kind => expected_kind,
                existing.outcome => prior.outcome,
                existing.evidence_ref.as_deref() => prior.evidence_ref.as_deref(),
                existing.evidence_digest.as_ref() => Some(expected_digest),
                existing.reason.as_str() => prior.reason.as_str(), PartialEq::eq
            ))
        };
        let digest = prior.evidence_digest.as_ref().unwrap();
        let replay = route(
            ensure_reserved_check_attempt(root, &events, "op", "check", 2),
            CheckOutcomeRecorded,
            digest,
        )
        .unwrap();
        assert!(
            matches!(replay, BatchOutcomeRecordRoute::Replay(existing) if std::ptr::eq(existing, prior))
        );
        let conflict = route(
            ensure_reserved_check_attempt(root, &events, "op", "check", 2),
            CheckOutcomeInspected,
            digest,
        )
        .unwrap();
        assert!(matches!(conflict, BatchOutcomeRecordRoute::Conflict));
        let changed = Digest::sha256_bytes(b"changed evidence bytes");
        let conflict = route(
            ensure_reserved_check_attempt(root, &events, "op", "check", 2),
            CheckOutcomeRecorded,
            &changed,
        )
        .unwrap();
        assert!(matches!(conflict, BatchOutcomeRecordRoute::Conflict));
        let refused = route(
            ensure_reserved_check_attempt(root, &events, "op", "check", 3),
            CheckOutcomeRecorded,
            digest,
        );
        assert!(refused.is_err());
        let append = batch_outcome_record_route!(ensure_reserved_check_attempt(root, &events, "op", "check", 4),
            find_check_result(&events, "op", "check", 4), existing => exact_batch_outcome_payload!(
                existing.kind => CheckOutcomeRecorded,
                existing.outcome => prior.outcome,
                existing.evidence_ref.as_deref() => prior.evidence_ref.as_deref(),
                existing.evidence_digest.as_ref() => Some(digest),
                existing.reason.as_str() => prior.reason.as_str(), PartialEq::eq
            )).unwrap();
        assert!(matches!(append, BatchOutcomeRecordRoute::Append));
    }
}

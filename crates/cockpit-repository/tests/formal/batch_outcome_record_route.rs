use vstd::prelude::*;

#[path = "../../src/task_authorization/batch_outcome_record_rule.rs"]
mod rule;
use rule::{BatchOutcomeRecordRoute, batch_attempt_event_matches, batch_outcome_record_route};

#[path = "../../src/task_authorization/batch_outcome_payload_rule.rs"]
mod payload_rule;
use payload_rule::exact_batch_outcome_payload;

verus! {
    #[verifier::external_type_specification]
    struct BatchOutcomeRecordRouteSpec<T>(BatchOutcomeRecordRoute<T>);

    enum EventKind {
        StartReserved,
        CheckAttemptReserved,
        CheckOutcomeRecorded,
        CheckOutcomeInspected,
        Terminated,
    }

    enum AttemptOutcome {
        Passed,
        Failed,
        Unknown,
        NotStarted,
    }

    ghost struct BatchPayload {
        kind: EventKind,
        outcome: Option<AttemptOutcome>,
        evidence_ref: Option<Seq<u8>>,
        evidence_digest: Option<Seq<u8>>,
        reason: Seq<u8>,
    }

    ghost struct BatchEvent<T> {
        operation_id: Seq<u8>,
        check_id: Option<Seq<u8>>,
        attempt: Option<u32>,
        payload: BatchPayload,
        retained_identity: T,
    }

    spec fn exact_batch_value<T>(left: &T, right: &T) -> bool {
        *left == *right
    }

    spec fn exact_payload(observed: &BatchPayload, expected: &BatchPayload) -> bool {
        observed.kind == expected.kind && observed.outcome == expected.outcome
            && observed.evidence_ref == expected.evidence_ref
            && observed.evidence_digest == expected.evidence_digest
            && observed.reason == expected.reason
    }

    proof fn exact_attempt_event_key<T>(
        event: &BatchEvent<T>, operation: &Seq<u8>, check: &Seq<u8>, attempt: u32,
    ) -> (matches_key: (bool, bool))
        ensures
            matches_key.0 <==> (event.payload.kind is CheckAttemptReserved
                && event.operation_id == *operation && event.check_id == Some(*check)
                && event.attempt == Some(attempt)),
            matches_key.1 <==> ((event.payload.kind is CheckOutcomeRecorded || event.payload.kind is CheckOutcomeInspected)
                && event.operation_id == *operation && event.check_id == Some(*check)
                && event.attempt == Some(attempt)),
    {
        (batch_attempt_event_matches!(event.payload.kind, EventKind::CheckAttemptReserved,
            &event.operation_id => operation, event.check_id => *check, event.attempt => attempt, exact_batch_value),
         batch_attempt_event_matches!(event.payload.kind, EventKind::CheckOutcomeRecorded | EventKind::CheckOutcomeInspected,
            &event.operation_id => operation, event.check_id => *check, event.attempt => attempt, exact_batch_value))
    }

    proof fn exact_batch_outcome_payload_matches_whole_typed_payload(
        observed: &BatchPayload, expected: &BatchPayload,
    )
        ensures
            exact_batch_outcome_payload!(
                observed.kind => expected.kind,
                observed.outcome => expected.outcome,
                observed.evidence_ref => expected.evidence_ref,
                observed.evidence_digest => expected.evidence_digest,
                observed.reason => expected.reason,
                exact_batch_value
            ) == (*observed == *expected),
    {}

    proof fn batch_outcome_write_route<'a, E, T>(
        reserved: Result<(), E>, prior: Option<&'a BatchEvent<T>>, expected: &BatchPayload,
    ) -> (route: Result<BatchOutcomeRecordRoute<&'a BatchEvent<T>>, E>)
        ensures
            match reserved { Err(error) => match route { Err(returned) => returned == error, _ => false }, Ok(()) => route.is_ok() },
            (reserved.is_ok() && prior.is_none()) <==> matches!(route, Ok(BatchOutcomeRecordRoute::Append)),
            (reserved.is_ok() && match prior { Some(event) => exact_payload(&event.payload, expected), None => false }) <==>
                matches!(route, Ok(BatchOutcomeRecordRoute::Replay(_))),
            (reserved.is_ok() && match prior { Some(event) => !exact_payload(&event.payload, expected), None => false }) <==>
                matches!(route, Ok(BatchOutcomeRecordRoute::Conflict)),
            match route { Ok(BatchOutcomeRecordRoute::Replay(existing)) => prior == Some(existing), _ => true },
    {
        batch_outcome_record_route!(reserved, prior, existing => exact_batch_outcome_payload!(
            existing.payload.kind => expected.kind,
            existing.payload.outcome => expected.outcome,
            existing.payload.evidence_ref => expected.evidence_ref,
            existing.payload.evidence_digest => expected.evidence_digest,
            existing.payload.reason => expected.reason,
            exact_batch_value
        ))
    }

    #[cfg(cockpit_verus_negative)]
    proof fn mismatched_result_cannot_append_after_reserved_attempt() {
        let prior = BatchEvent {
            operation_id: seq![1u8], check_id: Some(seq![2u8]), attempt: Some(1u32),
            payload: BatchPayload {
                kind: EventKind::CheckOutcomeRecorded, outcome: Some(AttemptOutcome::Passed),
                evidence_ref: Some(seq![3u8]), evidence_digest: Some(seq![4u8]), reason: seq![5u8],
            }, retained_identity: seq![6u8],
        };
        let expected = BatchPayload {
            kind: EventKind::CheckOutcomeRecorded, outcome: Some(AttemptOutcome::Passed),
            evidence_ref: Some(seq![3u8]), evidence_digest: Some(seq![7u8]), reason: seq![5u8],
        };
        let route = batch_outcome_write_route::<(),Seq<u8>>(Ok(()), Some(&prior), &expected);
        assert(matches!(route, Ok(BatchOutcomeRecordRoute::Append)));
    }

    #[cfg(cockpit_verus_negative_batch_attempt_key)]
    proof fn a_foreign_attempt_key_cannot_supply_a_reserved_result<T>(event: &BatchEvent<T>, operation: &Seq<u8>, check: &Seq<u8>, attempt: u32) {
        if event.operation_id != *operation || event.check_id != Some(*check) || event.attempt != Some(attempt) {
            let found = exact_attempt_event_key(event, operation, check, attempt);
            assert(found.0 || found.1);
        }
    }
}

fn main() {}

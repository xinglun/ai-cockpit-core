use vstd::prelude::*;

#[path = "../../src/outcome_dispatch_journal_rule.rs"]
mod rule;

use rule::{
    outcome_dispatch_start_allowed, outcome_dispatch_step, outcome_pending_matches_next,
    outcome_dispatch_journal_valid, outcome_next_segment, outcome_pending_after_confirmation,
    outcome_progress_binding_matches, outcome_receipt_binding_matches,
    outcome_confirmed_receipt_matches, outcome_receipt_segment_index, outcome_receipt_record_step,
};

verus! {
    enum DispatchStep {
        Complete,
        ObservePending,
        StartNext,
    }

    enum OutcomeDispatchOrigin { UnknownArchiveHistory, BoundManagedArchive }

    #[derive(Clone, Copy)]
    struct PendingSegment<'a> {
        part: u32,
        digest: &'a str,
    }

    #[derive(Clone, Copy)]
    struct Segment<'a> {
        part: u32,
        body_digest: &'a str,
    }

    #[derive(Clone, Copy)]
    struct Receipt<'a> {
        delivery_id: &'a str,
        part: u32,
        segment_digest: &'a str,
        accepted: Option<bool>,
        displayed: Option<bool>,
    }

    fn typed_dispatch_route(next: Option<&Segment>, pending: Option<&PendingSegment>, origin: OutcomeDispatchOrigin, legacy_unknown: bool)
        -> (step: DispatchStep)
        ensures
            step is Complete <==> next.is_none(),
            step is StartNext <==> (next.is_some() && pending.is_none() && origin is BoundManagedArchive && !legacy_unknown),
            step is ObservePending <==> (next.is_some() && (pending.is_some() || origin is UnknownArchiveHistory || legacy_unknown)),
    {
        outcome_dispatch_step!(next => pending, origin, legacy_unknown)
    }

    fn dispatch_only_a_fresh_unattempted_segment(
        segments: &[Segment], confirmed: &[Receipt], pending: Option<&PendingSegment>,
        origin: OutcomeDispatchOrigin, legacy_unknown: bool,
    ) -> (step: DispatchStep)
        ensures
            step is StartNext <==> confirmed@.len() < segments@.len() && pending.is_none()
                && origin is BoundManagedArchive && !legacy_unknown,
            step is Complete <==> confirmed@.len() >= segments@.len(),
            step is ObservePending <==> confirmed@.len() < segments@.len()
                && (pending.is_some() || origin is UnknownArchiveHistory || legacy_unknown),
    {
        let next = outcome_next_segment!(segments, confirmed);
        typed_dispatch_route(next, pending, origin, legacy_unknown)
    }

    fn next_pending_after_confirmation<'a, 'b>(
        origin: OutcomeDispatchOrigin, legacy_unknown: bool, next: Option<&'a PendingSegment<'b>>,
    ) -> (pending: Option<&'a PendingSegment<'b>>)
        ensures
            origin is BoundManagedArchive && !legacy_unknown ==> pending.is_none(),
            origin is UnknownArchiveHistory || legacy_unknown ==> pending == next,
    {
        outcome_pending_after_confirmation!(origin, legacy_unknown, next)
    }

    spec fn exact_pending_identity(left: &str, right: &str) -> bool {
        left@ == right@
    }

    spec fn pending_identity_matches(pending: Option<PendingSegment>, next: Option<PendingSegment>) -> bool {
        match pending {
            None => true,
            Some(pending) => match next {
                Some(next) => pending.part == next.part && pending.digest@ == next.digest@,
                None => false,
            },
        }
    }

    proof fn pending_segment_digest_binding_requires_exact_identity(pending: Option<PendingSegment>, next: Option<PendingSegment>)
        ensures outcome_pending_matches_next!(pending, next, exact_pending_identity) <==> pending_identity_matches(pending, next),
    {
        match pending { Some(_) => {}, None => {} }
    }

    proof fn journal_schema_and_pending_segment_must_match(
        schema_version: u32, pending: Option<PendingSegment>, next: Option<PendingSegment>,
    ) -> (valid: bool)
        ensures valid <==> schema_version == 1 && pending_identity_matches(pending, next),
    {
        pending_segment_digest_binding_requires_exact_identity(pending, next);
        outcome_dispatch_journal_valid!(schema_version, pending, next, exact_pending_identity)
    }

    struct ProgressBinding<'a> {
        schema_version: u32,
        delivery_id: &'a str,
        archive_identity: &'a str,
        work_item_id: &'a str,
        language: &'a str,
    }

    struct DeliveryBinding<'a> {
        delivery_id: &'a str,
        archive_identity: &'a str,
        work_item_id: &'a str,
        language: &'a str,
    }

    fn receipt_digest_equal(left: &str, right: &str) -> (equal: bool)
        ensures equal <==> left@ == right@,
    {
        left == right
    }

    spec fn progress_binding_spec(progress: &ProgressBinding, delivery: &DeliveryBinding) -> bool {
        progress.schema_version == 1 && progress.delivery_id@ == delivery.delivery_id@
            && progress.archive_identity@ == delivery.archive_identity@
            && progress.work_item_id@ == delivery.work_item_id@
            && progress.language@ == delivery.language@
    }

    fn actual_progress_binding_matches(progress: &ProgressBinding, delivery: &DeliveryBinding) -> (valid: bool)
        ensures valid <==> progress_binding_spec(progress, delivery),
    {
        outcome_progress_binding_matches!(progress, delivery, receipt_digest_equal)
    }

    spec fn receipt_binding_spec(receipt: Receipt, delivery_id: &str, segment: Segment) -> bool {
        receipt.delivery_id@ == delivery_id@ && receipt.part == segment.part
            && receipt.segment_digest@ == segment.body_digest@
    }

    enum ReceiptRecordStep { IgnoreUnaccepted, RejectMismatch, Append }

    fn actual_receipt_record_route(receipt: &Receipt, delivery_id: &str, segment: &Segment) -> (step: ReceiptRecordStep)
        ensures
            step is IgnoreUnaccepted <==> receipt.accepted != Some(true),
            step is RejectMismatch <==> receipt.accepted == Some(true) && !receipt_binding_spec(*receipt, delivery_id, *segment),
            step is Append <==> receipt.accepted == Some(true) && receipt_binding_spec(*receipt, delivery_id, *segment),
    {
        outcome_receipt_record_step!(receipt, delivery_id, segment, receipt_digest_equal)
    }

    spec fn confirmed_item_valid(confirmed: Seq<Receipt>, segments: Seq<Segment>, delivery_id: &str, i: int) -> bool {
        i < segments.len() && confirmed[i].part as int == i + 1
            && confirmed[i].accepted == Some(true)
            && receipt_binding_spec(confirmed[i], delivery_id, segments[i])
    }

    spec fn confirmed_prefix_spec(confirmed: Seq<Receipt>, segments: Seq<Segment>, delivery_id: &str) -> bool {
        forall |i: int| 0 <= i < confirmed.len() ==> confirmed_item_valid(confirmed, segments, delivery_id, i)
    }

    fn exact_contiguous_confirmed_prefix(confirmed: &[Receipt], segments: &[Segment], delivery_id: &str) -> (valid: bool)
        ensures valid <==> confirmed_prefix_spec(confirmed@, segments@, delivery_id),
    {
        let mut i = 0;
        while i < confirmed.len()
            invariant
                0 <= i <= confirmed.len(),
                forall |j: int| 0 <= j < i ==> confirmed_item_valid(confirmed@, segments@, delivery_id, j),
            decreases confirmed.len() - i,
        {
            let receipt = &confirmed[i];
            let expected = i + 1;
            let index = outcome_receipt_segment_index!(receipt.part);
            if index >= segments.len() {
                assert(!confirmed_item_valid(confirmed@, segments@, delivery_id, i as int));
                return false;
            }
            let segment = &segments[index];
            let accepted = outcome_confirmed_receipt_matches!(
                expected, receipt, delivery_id, segment, receipt_digest_equal
            );
            if !accepted {
                assert(!confirmed_item_valid(confirmed@, segments@, delivery_id, i as int)) by {
                    if confirmed_item_valid(confirmed@, segments@, delivery_id, i as int) {
                        assert(index == i);
                    }
                }
                return false;
            }
            assert(index == i);
            assert(confirmed_item_valid(confirmed@, segments@, delivery_id, i as int));
            i += 1;
        }
        true
    }

    fn rejected_receipt_does_not_change_the_confirmed_prefix<'a>(
        progress: &ProgressBinding, delivery: &DeliveryBinding,
        confirmed: &mut Vec<Receipt<'a>>, segments: &[Segment],
        segment: &Segment, receipt: Receipt<'a>,
    ) -> (recorded: Result<(), ()>)
        ensures
            recorded.is_err() ==> final(confirmed)@ == old(confirmed)@,
            receipt.accepted != Some(true) ==> final(confirmed)@ == old(confirmed)@,
            recorded.is_ok() && receipt.accepted == Some(true) ==> final(confirmed)@ == old(confirmed)@.push(receipt)
                && progress_binding_spec(progress, delivery) && confirmed_prefix_spec(final(confirmed)@, segments@, delivery.delivery_id),
    {
        match actual_receipt_record_route(&receipt, delivery.delivery_id, segment) {
            ReceiptRecordStep::IgnoreUnaccepted => return Ok(()),
            ReceiptRecordStep::RejectMismatch => return Err(()),
            ReceiptRecordStep::Append => {},
        }
        confirmed.push(receipt);
        if !actual_progress_binding_matches(progress, delivery)
            || !exact_contiguous_confirmed_prefix(confirmed.as_slice(), segments, delivery.delivery_id)
        {
            confirmed.pop();
            return Err(());
        }
        Ok(())
    }

    spec fn segment_pending_identity(
        segments: Seq<Segment>, confirmed: Seq<Receipt>, pending: Option<PendingSegment>,
    ) -> bool {
        match pending {
            None => true,
            Some(pending) => confirmed.len() < segments.len()
                && pending.part == segments[confirmed.len() as int].part
                && pending.digest@ == segments[confirmed.len() as int].body_digest@,
        }
    }

    fn only_validated_journal_can_admit_a_dispatch(
        schema_version: u32, progress: &ProgressBinding, delivery: &DeliveryBinding,
        segments: &[Segment], confirmed: &[Receipt], pending: Option<&PendingSegment>,
        origin: OutcomeDispatchOrigin, legacy_unknown: bool,
    ) -> (route: Result<DispatchStep, ()>)
        ensures
            route.is_ok() <==> schema_version == 1 && progress_binding_spec(progress, delivery)
                && confirmed_prefix_spec(confirmed@, segments@, delivery.delivery_id)
                && segment_pending_identity(segments@, confirmed@, match pending { Some(p) => Some(*p), None => None }),
            route == Ok(DispatchStep::StartNext) ==> confirmed@.len() < segments@.len()
                && pending.is_none() && origin is BoundManagedArchive && !legacy_unknown,
            pending.is_some() ==> route != Ok(DispatchStep::StartNext),
    {
        if !actual_progress_binding_matches(progress, delivery)
            || !exact_contiguous_confirmed_prefix(confirmed, segments, delivery.delivery_id)
        {
            return Err(());
        }
        let next = outcome_next_segment!(segments, confirmed);
        let next_pending = match next {
            Some(segment) => Some(PendingSegment { part: segment.part, digest: segment.body_digest }),
            None => None,
        };
        let valid = outcome_dispatch_journal_valid!(schema_version, pending, next_pending.as_ref(), receipt_digest_equal);
        assert(valid == (schema_version == 1
                && segment_pending_identity(segments@, confirmed@, match pending { Some(p) => Some(*p), None => None })));
        if !valid { return Err(()); }
        Ok(typed_dispatch_route(next, pending, origin, legacy_unknown))
    }

    #[cfg(cockpit_verus_negative_pending_digest)]
    proof fn a_same_part_different_digest_cannot_bind_the_pending_segment() {
        let pending = Some(PendingSegment { part: 2, digest: "sha256:a" });
        let next = Some(PendingSegment { part: 2, digest: "sha256:b" });
        assert(outcome_pending_matches_next!(pending, next, exact_pending_identity));
    }

    #[cfg(cockpit_verus_negative_unknown_archive)]
    fn unknown_archive_origin_cannot_start_a_new_segment() {
        let next = Segment { part: 2, body_digest: "sha256:a" };
        let step = typed_dispatch_route(Some(&next), None, OutcomeDispatchOrigin::UnknownArchiveHistory, false);
        proof { assert(step is StartNext); }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_pending_external_effect_may_be_resent() {
        let segments = [Segment { part: 2, body_digest: "sha256:a" }];
        let pending = PendingSegment { part: 2, digest: "sha256:a" };
        let step = dispatch_only_a_fresh_unattempted_segment(
            &segments, &[], Some(&pending), OutcomeDispatchOrigin::BoundManagedArchive, false
        );
        proof {
            assert(matches!(step, DispatchStep::StartNext));
        }
    }
}

fn main() {}

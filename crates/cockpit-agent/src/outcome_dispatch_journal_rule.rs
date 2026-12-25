macro_rules! outcome_dispatch_start_allowed {
    ($origin:expr, $legacy_unknown:expr) => {
        matches!($origin, OutcomeDispatchOrigin::BoundManagedArchive) && !$legacy_unknown
    };
}

macro_rules! outcome_pending_matches_next {
    ($pending:expr, $next:expr, $equal:path) => {
        match $pending {
            None => true,
            Some(pending) => match $next {
                Some(next) => pending.part == next.part && $equal(&pending.digest, &next.digest),
                None => false,
            },
        }
    };
}

macro_rules! outcome_dispatch_journal_valid {
    ($schema:expr, $pending:expr, $next:expr, $equal:path) => {
        $schema == 1 && outcome_pending_matches_next!($pending, $next, $equal)
    };
}

macro_rules! outcome_next_segment {
    ($segments:expr, $confirmed:expr) => {{
        let index = $confirmed.len();
        if index < $segments.len() {
            Some(&$segments[index])
        } else {
            None
        }
    }};
}

macro_rules! outcome_dispatch_step {
    ($next:expr => $pending:expr, $origin:expr, $legacy_unknown:expr) => {
        if $next.is_none() {
            DispatchStep::Complete
        } else if $pending.is_some() || !outcome_dispatch_start_allowed!($origin, $legacy_unknown) {
            DispatchStep::ObservePending
        } else {
            DispatchStep::StartNext
        }
    };
}

macro_rules! outcome_pending_after_confirmation {
    ($origin:expr, $legacy_unknown:expr, $next:expr) => {
        if outcome_dispatch_start_allowed!($origin, $legacy_unknown) {
            None
        } else {
            $next
        }
    };
}

macro_rules! outcome_progress_binding_matches {
    ($progress:expr, $delivery:expr, $equal:path) => {{
        let progress = $progress;
        let delivery = $delivery;
        progress.schema_version == 1
            && $equal(&progress.delivery_id, &delivery.delivery_id)
            && progress.work_item_id == delivery.work_item_id
            && $equal(&progress.archive_identity, &delivery.archive_identity)
            && progress.language == delivery.language
    }};
}

macro_rules! outcome_receipt_binding_matches {
    ($receipt:expr, $delivery_id:expr, $segment:expr, $equal:path) => {{
        let receipt = $receipt;
        let segment = $segment;
        $equal(&receipt.delivery_id, $delivery_id)
            && receipt.part == segment.part
            && $equal(&receipt.segment_digest, &segment.body_digest)
    }};
}

macro_rules! outcome_confirmed_receipt_matches {
    ($expected:expr, $receipt:expr, $delivery_id:expr, $segment:expr, $equal:path) => {{
        let receipt = $receipt;
        receipt.part as usize == $expected
            && outcome_receipt_binding_matches!(receipt, $delivery_id, $segment, $equal)
            && receipt.accepted == Some(true)
    }};
}

macro_rules! outcome_receipt_segment_index {
    ($part:expr) => {{
        let part = $part;
        if part == 0 {
            0usize
        } else {
            (part - 1) as usize
        }
    }};
}

macro_rules! outcome_receipt_record_step {
    ($receipt:expr, $delivery_id:expr, $segment:expr, $equal:path) => {{
        let receipt = $receipt;
        if receipt.accepted != Some(true) {
            ReceiptRecordStep::IgnoreUnaccepted
        } else if !outcome_receipt_binding_matches!(receipt, $delivery_id, $segment, $equal) {
            ReceiptRecordStep::RejectMismatch
        } else {
            ReceiptRecordStep::Append
        }
    }};
}

pub(crate) use {
    outcome_confirmed_receipt_matches, outcome_progress_binding_matches,
    outcome_receipt_binding_matches, outcome_receipt_record_step, outcome_receipt_segment_index,
};
pub(super) use {
    outcome_dispatch_journal_valid, outcome_dispatch_start_allowed, outcome_dispatch_step,
    outcome_next_segment, outcome_pending_after_confirmation, outcome_pending_matches_next,
};

#[cfg(test)]
mod tests {
    use super::super::super::outcome_dispatch_digest_equal;
    use super::super::{DispatchStep, OutcomeDispatchOrigin, PendingSegment};
    use cockpit_core::Digest;

    #[test]
    fn typed_segment_route_requires_exact_pending_identity_and_archive_origin() {
        let next = PendingSegment {
            part: 2,
            digest: Digest::sha256_bytes(b"expected"),
        };
        let mismatched = PendingSegment {
            part: 2,
            digest: Digest::sha256_bytes(b"different"),
        };
        assert!(outcome_pending_matches_next!(
            Some(&next),
            Some(&next),
            outcome_dispatch_digest_equal
        ));
        assert!(!outcome_pending_matches_next!(
            Some(&mismatched),
            Some(&next),
            outcome_dispatch_digest_equal
        ));
        assert!(!outcome_pending_matches_next!(
            Some(&next),
            None::<&PendingSegment>,
            outcome_dispatch_digest_equal
        ));
        assert!(outcome_pending_matches_next!(
            None::<&PendingSegment>,
            Some(&next),
            outcome_dispatch_digest_equal
        ));
        assert!(matches!(
            outcome_dispatch_step!(Some(&next) => None::<&PendingSegment>, OutcomeDispatchOrigin::BoundManagedArchive, false),
            DispatchStep::StartNext
        ));
        assert!(matches!(
            outcome_dispatch_step!(Some(&next) => Some(&next), OutcomeDispatchOrigin::BoundManagedArchive, false),
            DispatchStep::ObservePending
        ));
        assert!(matches!(
            outcome_dispatch_step!(Some(&next) => None::<&PendingSegment>, OutcomeDispatchOrigin::UnknownArchiveHistory, false),
            DispatchStep::ObservePending
        ));
        assert!(matches!(
            outcome_dispatch_step!(Some(&next) => None::<&PendingSegment>, OutcomeDispatchOrigin::BoundManagedArchive, true),
            DispatchStep::ObservePending
        ));
    }
}

macro_rules! ordinary_cleanup_archive_matches {
    ($contract:expr, $expected_contract:expr, $manifest:expr, $expected_manifest:expr $(,)?) => {
        $contract == $expected_contract && $manifest == $expected_manifest
    };
}

macro_rules! ordinary_cleanup_apply_binding_matches {
    ($requested:expr, $current:expr) => {
        $requested == $current
    };
}

macro_rules! ordinary_cleanup_custody_matches {
    ($readback:expr, $expected_readback:expr, $capture:expr, $expected_capture:expr, $revision:expr, $expected_revision:expr $(,)?) => {
        $readback == $expected_readback
            && $capture == Some($expected_capture)
            && $revision == $expected_revision
    };
}

pub(super) use {
    ordinary_cleanup_apply_binding_matches, ordinary_cleanup_archive_matches,
    ordinary_cleanup_custody_matches,
};

macro_rules! ordinary_cleanup_may_record_observed_absence {
    ($readiness:expr, $authorization:expr, $landed:expr, $branch:expr, $worktree:expr,
     $binding_repository:expr, $repository:expr, $binding_item:expr, $item:expr $(,)?) => {
        matches!($readiness, Ok(()))
            && matches!($authorization, Ok(()))
            && matches!($landed, Ok(()))
            && matches!($branch, CleanupPresence::Removed)
            && matches!($worktree, CleanupPresence::Removed)
            && $binding_repository == $repository
            && $binding_item == $item
    };
}

pub(super) use ordinary_cleanup_may_record_observed_absence;

macro_rules! ordinary_cleanup_decimal_scan {
    ($wrapper:ident, $part:ident, $index:ident, [$($invariant:tt)*]) => {
        $wrapper! {{
            let mut $index = 0;
            while $index < $part.len() $($invariant)* {
                if !matches!($part[$index], b'0'..=b'9') {
                    return false;
                }
                $index += 1;
            }
            $index > 0
        }}
    };
}

pub(super) use ordinary_cleanup_decimal_scan;

macro_rules! ordinary_cleanup_receipt_is_unpublished_draft {
    ($sequence:expr, $digest:expr, $pid:expr, $write_id:expr) => {
        ordinary_cleanup_receipt_is_unpublished_draft!(
            $sequence,
            $digest,
            $pid,
            $write_id,
            |part: &str| part.len() >= 6,
            |part: &str| cleanup_draft_decimal(part.as_bytes()),
            |part: &str| cockpit_core::lower_hex::has_width(part, &[64])
        )
    };
    ($sequence:expr, $digest:expr, $pid:expr, $write_id:expr, $minimum_width:expr, $digits:expr, $lower_hex:expr) => {
        ($minimum_width)($sequence)
            && ($digits)($sequence)
            && ($lower_hex)($digest)
            && ($digits)($pid)
            && ($digits)($write_id)
    };
}

pub(super) use ordinary_cleanup_receipt_is_unpublished_draft;

macro_rules! ordinary_cleanup_effect_admitted {
    ($preconditions:expr, $current_authority:expr) => {
        $preconditions && matches!($current_authority, Some(Ok(())))
    };
}

pub(super) use ordinary_cleanup_effect_admitted;

macro_rules! ordinary_cleanup_may_parallel_observe {
    ($read_only:expr, $shared_deadline:expr, $now:expr, $count:expr) => {
        $read_only
            && match $shared_deadline {
                Some(deadline) => $now < deadline && $count >= 2,
                None => false,
            }
    };
}
pub(crate) use ordinary_cleanup_may_parallel_observe;

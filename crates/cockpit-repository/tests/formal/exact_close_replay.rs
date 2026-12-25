use vstd::prelude::*;

#[path = "../../src/repository_facade/exact_close_replay_rule.rs"]
mod rule;

use rule::may_replay_exact_close;

verus! {
    fn replay_exact_close(
        same_decision: bool, exact_archive: bool, valid_receipt: bool, _projection_present: bool,
    ) -> (replay: bool)
        ensures replay == (same_decision && exact_archive && valid_receipt)
    {
        may_replay_exact_close!(same_decision, exact_archive, valid_receipt)
    }

    struct CloseReplayReceiptObservation {
        work_item_id: u64,
        state: u8,
        start_advisory: Option<u64>,
        cleanup_discovery: Option<u8>,
    }

    proof fn typed_close_replay_requires_original_archive_and_exact_terminal_receipt(
        same_decision: bool, exact_archive: bool, receipt: CloseReplayReceiptObservation,
        expected_work_item: u64, closed_state: u8, timestamp_valid: bool, _projection_present: bool,
    )
        ensures
            may_replay_exact_close!(
                same_decision, exact_archive, receipt => expected_work_item, closed_state, timestamp_valid
            ) <==> (same_decision && exact_archive
                && receipt.work_item_id == expected_work_item
                && receipt.state == closed_state && timestamp_valid
                && receipt.start_advisory.is_none() && receipt.cleanup_discovery.is_none()),
    {}

    #[cfg(cockpit_verus_negative)]
    fn projection_cannot_substitute_for_the_original_archive() {
        let replay = replay_exact_close(true, false, true, true);
        proof {
            assert(replay);
        }
    }
}

fn main() {}

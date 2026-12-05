use vstd::prelude::*;

#[path = "../../src/resume/receipt_replacement.rs"]
mod rule;

use rule::{ReceiptReplacement, receipt_replacement};

verus! {
    #[verifier::external_type_specification]
    struct ReceiptReplacementSpec(ReceiptReplacement);

    fn select_replacement(completed: bool, recorded_attempt: u32, requested_attempt: u32)
        -> (decision: ReceiptReplacement)
        ensures
            completed ==> decision is Completed,
            !completed && requested_attempt <= recorded_attempt ==> decision is NonMonotonic,
            decision is Replace <==> !completed && requested_attempt > recorded_attempt,
    {
        receipt_replacement!(completed, recorded_attempt, requested_attempt)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_newer_attempt_can_replace_a_completed_receipt() {
        let decision = select_replacement(true, 1, 2);
        proof {
            assert(decision is Replace);
        }
    }
}

fn main() {}

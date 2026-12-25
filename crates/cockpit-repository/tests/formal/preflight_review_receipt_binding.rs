use vstd::prelude::*;

#[path = "../../src/preflight_review_record_rule.rs"]
mod rule;
use rule::{RecordedPreflightBinding, preflight_record_binding, review_digest_matches};

verus! {
    #[verifier::external_type_specification]
    struct RecordedPreflightBindingSpec(RecordedPreflightBinding);

    fn current_review_receipt_binding(
        recorded: bool,
        recorded_contract_matches: bool,
        receipt_contract: u64,
        current_contract: u64,
        receipt_decision: u64,
        recorded_decision: u64,
        receipt_snapshot: u64,
        recorded_snapshot: u64,
    ) -> (bound: bool)
        ensures
            bound <==> (
                recorded && recorded_contract_matches && receipt_contract == current_contract &&
                receipt_decision == recorded_decision && receipt_snapshot == recorded_snapshot
            ),
            receipt_snapshot != recorded_snapshot ==> !bound,
    {
        matches!(
            preflight_record_binding!(recorded, recorded_contract_matches),
            RecordedPreflightBinding::Current
        ) && review_digest_matches!(receipt_contract, current_contract)
            && review_digest_matches!(receipt_decision, recorded_decision)
            && review_digest_matches!(receipt_snapshot, recorded_snapshot)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_snapshot_is_not_a_current_review_receipt() {
        let bound = current_review_receipt_binding(true, true, 3, 3, 4, 4, 5, 6);
        proof {
            assert(bound);
        }
    }
}

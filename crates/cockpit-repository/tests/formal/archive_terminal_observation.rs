use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/archive_transaction/terminal_observation_rule.rs"]
mod terminal_observation_rule;
use terminal_observation_rule::may_observe_terminal_archive;

verus! {
    proof fn terminal_confirmation_requires_no_pending_and_exact_stable_artifacts(
        no_pending: bool,
        stable_terminal: bool,
        exact_receipt_kind: bool,
    ) {
        assert(may_observe_terminal_archive!(no_pending, stable_terminal, exact_receipt_kind)
            == (no_pending && stable_terminal && exact_receipt_kind));
        assert(!may_observe_terminal_archive!(true, false, true));
        assert(!may_observe_terminal_archive!(true, true, false));
    }

    proof fn typed_terminal_archive_requires_exact_retirement_receipt_kind(
        no_pending: bool, stable_terminal: bool,
        expected_retirement: bool, retirement_receipt: Option<u64>,
    )
        ensures
            may_observe_terminal_archive!(
                no_pending, stable_terminal, expected_retirement => retirement_receipt
            ) <==> (no_pending && stable_terminal && expected_retirement == retirement_receipt.is_some()),
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn pending_archive_may_be_reported_terminal() {
        assert(may_observe_terminal_archive!(false, true, true));
    }
}

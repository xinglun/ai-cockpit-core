use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/archive_transaction/settlement_rule.rs"]
mod settlement_rule;
use settlement_rule::{apply_confirmed_settlement, settlement_binding};

verus! {
    proof fn settlement_requires_the_original_current_grant_and_exact_custody(
        same_grant: bool,
        custody: bool,
    ) {
        assert(settlement_binding!(same_grant, custody) == (same_grant && custody));
        assert(!settlement_binding!(true, false));
    }

    proof fn default_plan_cannot_unlink_even_when_original_binding_is_exact(bound: bool) {
        assert(!apply_confirmed_settlement!(bound, false));
        assert(apply_confirmed_settlement!(bound, true) == bound);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn delivery_only_without_the_original_current_grant_may_unlink() {
        assert(settlement_binding!(false, true));
    }
}

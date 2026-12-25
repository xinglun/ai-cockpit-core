use vstd::prelude::*;

#[path = "../../src/dispatch/legacy_tier_replay_rule.rs"]
mod rule;
use rule::allows_legacy_tier_replay;

verus! {
    fn tier_inputs_require_both_historical_formats(
        manifest_schema: u32, receipt_schema: u32,
    ) -> (allowed: bool)
        ensures allowed <==> manifest_schema == 2 && receipt_schema == 1,
    {
        allows_legacy_tier_replay!(manifest_schema == 2, receipt_schema == 1)
    }

    #[cfg(cockpit_verus_negative)]
    fn old_receipt_cannot_apply_a_tier_to_a_current_manifest() {
        let allowed = tier_inputs_require_both_historical_formats(3, 1);
        proof { assert(allowed); }
    }
}

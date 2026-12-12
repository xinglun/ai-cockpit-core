use vstd::prelude::*;

#[path = "../../src/dispatch/legacy_tier_replay_rule.rs"]
mod rule;
use rule::allows_legacy_tier_replay;

verus! {
    fn tier_inputs_require_both_historical_formats(
        legacy_manifest: bool, legacy_receipt: bool,
    ) -> (allowed: bool)
        ensures allowed <==> legacy_manifest && legacy_receipt,
    {
        allows_legacy_tier_replay!(legacy_manifest, legacy_receipt)
    }

    #[cfg(cockpit_verus_negative_legacy_tier_replay)]
    fn old_receipt_cannot_apply_a_tier_to_a_current_manifest() {
        let allowed = tier_inputs_require_both_historical_formats(false, true);
        proof { assert(allowed); }
    }
}

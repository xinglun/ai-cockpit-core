use vstd::prelude::*;

#[path = "../../src/incremental_impact/verified_no_change_rule.rs"]
mod rule;

use rule::skip_verified_no_change;

verus! {
    fn development_skip_is_bound(
        exact_clean_snapshot: bool,
        development_stage: bool,
        final_candidate: bool,
        has_contract: bool,
        escalated: bool,
    ) -> (skip: bool)
        ensures
            skip <==> (exact_clean_snapshot && development_stage
                && !final_candidate && !has_contract && !escalated),
            !exact_clean_snapshot || final_candidate || !development_stage ==> !skip,
    {
        skip_verified_no_change!(exact_clean_snapshot, development_stage, final_candidate, has_contract, escalated)
    }

    #[cfg(cockpit_verus_negative)]
    fn final_candidate_cannot_reuse_development_skip() {
        let skip = development_skip_is_bound(true, true, true, false, false);
        proof { assert(skip); }
    }
}

use vstd::prelude::*;

#[path = "../../src/collaboration/composition_scope_rule.rs"]
mod rule;

use rule::{may_reconcile_composition_scope, scopes_require_isolation};

verus! {
    fn covered_scope_cannot_skip_live_or_unproven_owner(
        lock_recovered: bool, armed: bool, exact_stop: bool, participant: bool, resource: bool,
    ) -> (decision: (bool, bool))
        ensures
            decision.0 == (lock_recovered && (!armed || exact_stop)),
            decision.1 == (participant || resource),
            armed && !exact_stop ==> !decision.0,
            !participant && !resource ==> !decision.1,
    {
        (
            may_reconcile_composition_scope!(lock_recovered, armed, exact_stop),
            scopes_require_isolation!(participant, resource),
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn absent_owner_releases_an_armed_scope_without_exact_stop() {
        let decision = covered_scope_cannot_skip_live_or_unproven_owner(true, true, false, true, false);
        proof {
            assert(decision.0);
        }
    }
}

fn main() {}

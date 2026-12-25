use vstd::prelude::*;

#[path = "../../src/collaboration/composition_scope_rule.rs"]
mod rule;

use rule::{may_prepare_deferred_scope_successor, may_reconcile_composition_scope, may_retire_deferred_scope_predecessor, scopes_require_isolation};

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

    fn exact_successor_preparation_cannot_retire_its_predecessor(
        lock_recovered: bool, armed: bool, exact_predecessor_binding: bool, successor_terminal: bool,
    ) -> (decision: (bool, bool))
        ensures
            decision.0 == (lock_recovered && armed && exact_predecessor_binding),
            decision.1 == (decision.0 && successor_terminal),
            !successor_terminal ==> !decision.1,
            decision.1 ==> lock_recovered && armed && exact_predecessor_binding && successor_terminal,
            !exact_predecessor_binding ==> !decision.0 && !decision.1,
    {
        let prepared = may_prepare_deferred_scope_successor!(lock_recovered, armed, exact_predecessor_binding);
        (prepared, may_retire_deferred_scope_predecessor!(prepared, successor_terminal))
    }

    #[cfg(cockpit_verus_negative)]
    fn absent_owner_releases_an_armed_scope_without_exact_stop() {
        let decision = covered_scope_cannot_skip_live_or_unproven_owner(true, true, false, true, false);
        let prepared = exact_successor_preparation_cannot_retire_its_predecessor(true, true, true, false);
        proof {
            assert(!prepared.1);
            assert(decision.0);
        }
    }
}

fn main() {}

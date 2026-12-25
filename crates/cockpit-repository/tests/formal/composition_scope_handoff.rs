use vstd::prelude::*;

#[path = "../../src/collaboration/composition_scope_rule.rs"]
mod rule;

use rule::{can_project_deferred_scope_conflict, may_reconcile_composition_scope, scope_custody_needs_review};

verus! {
    fn waiting_and_human_review_never_replace_stop_evidence(
        owner_lock_available: bool, armed: bool, exact_stop: bool,
    ) -> (status: (bool, bool))
        ensures
            status.0 == (owner_lock_available && armed && !exact_stop),
            exact_stop ==> !status.0,
            !owner_lock_available ==> !status.0,
            status.0 && !exact_stop ==> !status.1,
            status.1 == (owner_lock_available && (!armed || exact_stop)),
            !(status.0 && status.1),
            owner_lock_available ==> (status.0 || status.1),
    {
        (
            scope_custody_needs_review!(owner_lock_available, armed, exact_stop),
            may_reconcile_composition_scope!(owner_lock_available, armed, exact_stop),
        )
    }

    fn deferred_conflict_reports_only_exact_armed_stable_claim(
        exact_current_claim: bool, armed: bool, stable_claim: bool,
    ) -> (report: bool)
        ensures report <==> exact_current_claim && armed && stable_claim,
    {
        can_project_deferred_scope_conflict!(exact_current_claim, armed, stable_claim)
    }

    #[cfg(cockpit_verus_negative)]
    fn active_owner_should_not_require_a_human_handoff() {
        let status = waiting_and_human_review_never_replace_stop_evidence(false, true, false);
        proof {
            assert(status.0);
        }
    }
}

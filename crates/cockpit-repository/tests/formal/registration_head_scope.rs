use vstd::prelude::*;

#[path = "../../src/collaboration/registration_head_scope/registration_head_scope_rule.rs"]
mod registration_head_scope_rule;
use registration_head_scope_rule::{
    head_drift_blocks_current_action, registration_scope_allows_action,
};

verus! {
    fn attributable_head_drift_blocks_only_dependent_or_shared_resource(
        dependent: bool,
        shared_declaration: bool,
        shared_reservation: bool,
    ) -> (blocked: bool)
        ensures blocked <==> dependent || shared_declaration || shared_reservation,
    {
        head_drift_blocks_current_action!(dependent, shared_declaration, shared_reservation)
    }

    fn scoped_drift_never_hides_unowned_unknown_observation(
        unowned_or_unknown: bool,
        dependent: bool,
        shared_claim: bool,
        shared_reservation: bool,
    ) -> (admitted: bool)
        ensures admitted <==> (!unowned_or_unknown && !dependent && !shared_claim && !shared_reservation),
    {
        let blocked = head_drift_blocks_current_action!(dependent, shared_claim, shared_reservation);
        registration_scope_allows_action!(unowned_or_unknown, blocked)
    }

    #[cfg(cockpit_verus_negative_unowned_head_drift)]
    proof fn unknown_registration_ownership_cannot_admit_unrelated_action() {
        assert(registration_scope_allows_action!(true, false));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn drift_on_shared_live_reservation_cannot_be_ignored() {
        assert(!head_drift_blocks_current_action!(false, false, true));
    }
}

use vstd::prelude::*;

#[path = "../../src/collaboration/composition_registered_scope/rule.rs"]
mod rule;
use rule::{composition_admission_snapshot_is_current, registered_composition_scope_is_current};

verus! {
    fn current_composition_has_exact_known_generation_scope(
        recorded: bool,
        observed: bool,
        exact: bool,
    ) -> (current: bool)
        ensures current <==> (recorded && observed && exact),
    {
        registered_composition_scope_is_current!(recorded, observed, exact)
    }

    #[cfg(cockpit_verus_negative)]
    proof fn obsolete_participant_generation_is_not_current() {
        assert(registered_composition_scope_is_current!(true, true, false));
    }

    #[cfg(cockpit_verus_negative_unbound_composition_scope)]
    proof fn old_unbound_scope_is_not_current() {
        assert(registered_composition_scope_is_current!(false, true, true));
    }

    fn current_composition_admission_uses_one_exact_current_registration(
        unique: bool,
        present: bool,
        generation_matches: bool,
        fresh: bool,
        same_snapshot: bool,
    ) -> (admitted: bool)
        ensures admitted <==> (unique && present && generation_matches && fresh && same_snapshot),
    {
        composition_admission_snapshot_is_current!(
            unique,
            present,
            generation_matches,
            fresh,
            same_snapshot
        )
    }

    #[cfg(cockpit_verus_negative_composition_admission_snapshot)]
    proof fn changed_consumed_declaration_is_not_current() {
        let admitted = composition_admission_snapshot_is_current!(true, true, true, true, false);
        assert(admitted);
    }
}

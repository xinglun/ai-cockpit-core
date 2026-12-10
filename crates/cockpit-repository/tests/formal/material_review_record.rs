use vstd::prelude::*;

#[path = "../../src/material_review_record_rule.rs"]
mod rule;

use rule::{material_review_record_route, material_review_recovery_route, may_clear_terminal_intent};

verus! {
    fn material_review_route(current: bool, stale: bool) -> (route: (bool, bool))
        ensures
            route.0 == !current,
            route.1 == (!current && stale),
    {
        material_review_record_route!(current, stale)
    }

    fn first_review_or_stale_replacement_requires_no_current_receipt() {
        let first = material_review_route(false, false);
        let stale = material_review_route(false, true);
        let current = material_review_route(true, false);
        let conflicting = material_review_route(true, true);
        proof {
            assert(first.0 && !first.1);
            assert(stale.0 && stale.1);
            assert(!current.0 && !current.1);
            assert(!conflicting.0 && !conflicting.1);
        }
    }

    fn private_intent_route(
        intent_present: bool,
        intent_matches: bool,
        sidecar_present: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 == (!intent_present && !sidecar_present),
            route.1 == (intent_present && intent_matches),
            !(route.0 && route.1),
    {
        material_review_recovery_route!(intent_present, intent_matches, sidecar_present)
    }

    fn legacy_or_wrong_binding_never_reconstructs_provenance() {
        let first = private_intent_route(false, false, false);
        let legacy = private_intent_route(false, true, true);
        let different = private_intent_route(true, false, true);
        let resume_before = private_intent_route(true, true, false);
        let resume_after = private_intent_route(true, true, true);
        proof {
            assert(first.0 && !first.1);
            assert(!legacy.0 && !legacy.1);
            assert(!different.0 && !different.1);
            assert(!resume_before.0 && resume_before.1);
            assert(!resume_after.0 && resume_after.1);
        }
    }

    fn terminal_intent_cleanup(exact_terminal_binding: bool, intent_unchanged: bool) -> (clear: bool)
        ensures clear == (exact_terminal_binding && intent_unchanged),
    {
        may_clear_terminal_intent!(exact_terminal_binding, intent_unchanged)
    }

    #[cfg(cockpit_verus_negative_material_review_terminal)]
    fn an_unbound_terminal_state_can_clear_the_private_intent() {
        let clear = terminal_intent_cleanup(false, true);
        proof {
            assert(clear);
        }
    }

    #[cfg(cockpit_verus_negative_material_review_intent)]
    fn an_unjournaled_sidecar_can_be_resumed() {
        let legacy = private_intent_route(false, true, true);
        proof {
            assert(legacy.1);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn current_material_review_can_be_replayed() {
        let current = material_review_route(true, false);
        proof {
            assert(current.0);
        }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../src/superseded_review/exact_close_rule.rs"]
mod rule;
use rule::exact_review_close_admission;

verus! {
    fn admission(replacement: bool, adapter_exact: bool, head_bound: bool) -> (result: (bool, bool))
        ensures
            result.0 == (replacement && adapter_exact),
            result.1 == (replacement && adapter_exact && head_bound),
    {
        exact_review_close_admission!(replacement, adapter_exact, head_bound)
    }

    fn fresh_observation_never_substitutes_for_head_binding_or_atomic_capability() {
        let unsupported = admission(true, false, true);
        let unbound = admission(true, true, false);
        let exact = admission(true, true, true);
        let withdrawn = admission(false, true, true);
        proof {
            assert(!unsupported.0 && !unsupported.1);
            assert(unbound.0 && !unbound.1);
            assert(exact.0 && exact.1);
            assert(!withdrawn.0 && !withdrawn.1);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn an_observation_only_adapter_cannot_acquire_a_close_claim() {
        let unsupported = admission(true, false, true);
        proof { assert(unsupported.1); }
    }

    #[cfg(cockpit_verus_negative_close_head)]
    fn a_missing_approved_head_cannot_acquire_a_close_claim() {
        let unbound = admission(true, true, false);
        proof { assert(unbound.1); }
    }
}

fn main() {}

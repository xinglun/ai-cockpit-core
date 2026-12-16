use vstd::prelude::*;

#[path = "../../src/collaboration/composition_target_observation/rule.rs"]
mod rule;
use rule::target_allows_start;

verus! {
    fn only_known_matching_target_can_authorize(known: bool, matches_expected: bool) -> (allowed: bool)
        ensures allowed <==> (known && matches_expected),
    {
        target_allows_start!(known, matches_expected)
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unknown_target_cannot_authorize_even_with_a_prior_match() {
        assert(target_allows_start!(false, true));
    }
}

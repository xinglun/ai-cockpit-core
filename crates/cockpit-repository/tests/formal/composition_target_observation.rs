use vstd::prelude::*;

#[path = "../../src/collaboration/composition_target_observation/rule.rs"]
mod rule;
use rule::target_allows_start;

verus! {
    fn only_known_matching_target_can_authorize(
        observed: Result<&str, u64>, expected: &str,
    ) -> (allowed: bool)
        ensures allowed <==> match observed {
            Ok(actual) => actual@ == expected@,
            Err(_) => false,
        },
    {
        target_allows_start!(observed => expected)
    }

    fn exact_target_observation_checks_full_string_and_missing_result() {
        let expected = "0123456789abcdef0123456789abcdef01234567";
        let different = "0123456789abcdef0123456789abcdef01234568";
        let exact = only_known_matching_target_can_authorize(Ok(expected), expected);
        let wrong = only_known_matching_target_can_authorize(Ok(different), expected);
        let missing = only_known_matching_target_can_authorize(Err(1), expected);
        proof { assert(exact && !wrong && !missing); }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unknown_target_cannot_authorize_even_with_a_prior_match() {
        assert(target_allows_start!(false, true));
    }

    #[cfg(cockpit_verus_negative_missing_target)]
    fn missing_typed_target_cannot_authorize() {
        let allowed = only_known_matching_target_can_authorize(Err(1), "0123456789abcdef0123456789abcdef01234567");
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative_exact_target)]
    fn same_prefix_target_is_not_exact_target() {
        let allowed = only_known_matching_target_can_authorize(
            Ok("0123456789abcdef0123456789abcdef01234568"),
            "0123456789abcdef0123456789abcdef01234567",
        );
        proof { assert(allowed); }
    }
}

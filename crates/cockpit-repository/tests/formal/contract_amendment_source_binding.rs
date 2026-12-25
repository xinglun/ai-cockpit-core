use vstd::prelude::*;

#[path = "../../src/contract_amendment/source_binding_rule.rs"]
mod rule;
use rule::{amendment_request_matches, exact_amendment_source};

verus! {
    fn amendment_source_binding(
        observed: u64,
        expected: u64,
        pending_or_committed_request_matches: bool,
        legacy_supplied: bool,
        legacy_matches: bool,
    ) -> (binding: (bool, bool))
        ensures
            binding.0 <==> observed == expected,
            binding.1 <==> (
                pending_or_committed_request_matches || (legacy_supplied && legacy_matches)
            ),
            !legacy_supplied && !pending_or_committed_request_matches ==> !binding.1,
            observed != expected ==> !binding.0,
    {
        (
            exact_amendment_source!(observed, expected),
            amendment_request_matches!(
                pending_or_committed_request_matches, legacy_supplied, legacy_matches
            ),
        )
    }


    proof fn exact_typed_request_or_explicit_legacy_digest_replays(
        stored_request: u64, received_request: u64,
        stored_legacy: Option<u64>, received_legacy: Option<u64>,
    )
        ensures
            amendment_request_matches!(
                stored_request => received_request, stored_legacy => received_legacy
            ) == (stored_request == received_request
                || (received_legacy.is_some() && stored_legacy == received_legacy)),
    {}

    #[cfg(cockpit_verus_negative)]
    fn stale_typed_source_must_not_prepare_amendment() {
        let binding = amendment_source_binding(8, 7, false, false, true);
        proof {
            assert(binding.0 || binding.1);
        }
    }
}

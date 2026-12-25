use vstd::prelude::*;

#[path = "../../src/archived_reopen/github_observation/selected_destination_rule.rs"]
mod selected_destination_rule;
use selected_destination_rule::may_observe_legacy_reopen;

verus! {
    proof fn legacy_observation_requires_exact_bound_provider_and_matching_unique_fetch_url(
        explicit: bool,
        provider: bool,
        remote: bool,
    ) {
        assert(may_observe_legacy_reopen!(explicit, provider, remote) == (explicit && provider && remote));
        assert(may_observe_legacy_reopen!(true, true, true));
        assert(!may_observe_legacy_reopen!(false, true, true));
        assert(!may_observe_legacy_reopen!(true, false, true));
    }

    spec fn same_bound_project(review: u128, source: u128) -> bool { review == source }

    proof fn observed_legacy_destination_requires_actual_review_and_matching_unique_source(
        explicit: bool, review: Option<u128>, unique_source: Option<u128>,
    ) {
        let admit = may_observe_legacy_reopen!(explicit, review, unique_source, same_bound_project);
        assert(admit <==> (explicit && match (review, unique_source) {
            (Some(review), Some(source)) => review == source,
            _ => false,
        }));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn an_unrelated_fetch_remote_may_impersonate_the_bound_project() {
        assert(may_observe_legacy_reopen!(true, true, false));
    }
}

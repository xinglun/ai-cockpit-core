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

    #[cfg(cockpit_verus_negative)]
    proof fn an_unrelated_fetch_remote_may_impersonate_the_bound_project() {
        assert(may_observe_legacy_reopen!(true, true, false));
    }
}

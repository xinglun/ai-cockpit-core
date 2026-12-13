use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod rule;
use rule::{
    PublicationStartup, ReadMode, ordinary_finish_observation_mode, public_outcome_read_mode, publication_read_can_recover,
    publication_read_must_try_lock, publication_startup_route,
};

verus! {
    #[verifier::external_type_specification]
    struct ExPublicationStartup(PublicationStartup);

    #[verifier::external_type_specification]
    struct ExReadMode(ReadMode);

    fn classify_outcome_lookup(requested: ReadMode, pending: bool) -> (result: PublicationStartup)
        ensures
            !pending ==> matches!(result, PublicationStartup::Committed),
            pending ==> matches!(result, PublicationStartup::Refuse),
    {
        let mode = public_outcome_read_mode!(true, requested);
        publication_startup_route!(publication_read_can_recover!(mode), pending)
    }

    fn outcome_lock_lookup_is_nonblocking_even_in_legacy_fallback(requested: ReadMode, nested: bool)
        -> (try_only: bool)
        ensures try_only,
    {
        let mode = public_outcome_read_mode!(true, requested);
        publication_read_must_try_lock!(nested, mode)
    }

    fn plain_outcome_and_nested_read_only_fallback_never_recover() {
        let committed = classify_outcome_lookup(ReadMode::PublicOutcome, false);
        let direct = classify_outcome_lookup(ReadMode::PublicOutcome, true);
        let legacy = classify_outcome_lookup(ReadMode::Ordinary, true);
        let try_only = outcome_lock_lookup_is_nonblocking_even_in_legacy_fallback(ReadMode::Ordinary, false);
        let provider = classify_outcome_lookup(ReadMode::Provider, true);
        proof {
            assert(matches!(committed, PublicationStartup::Committed));
            assert(matches!(direct, PublicationStartup::Refuse));
            assert(matches!(legacy, PublicationStartup::Refuse));
            assert(try_only);
            assert(matches!(provider, PublicationStartup::Refuse));
        }
    }

    fn public_finish_status_never_waits_or_repairs_and_internal_mode_is_unchanged(nested: bool) {
        let status = ordinary_finish_observation_mode!(true);
        let ordinary = ordinary_finish_observation_mode!(false);
        let tries = publication_read_must_try_lock!(nested, status);
        let recovers = publication_read_can_recover!(status);
        proof {
            assert(tries && !recovers);
            assert(matches!(ordinary, ReadMode::Ordinary));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn direct_outcome_cannot_auto_recover_pending_recording() {
        let result = classify_outcome_lookup(ReadMode::PublicOutcome, true);
        proof { assert(matches!(result, PublicationStartup::Recover)); }
    }

    #[cfg(cockpit_verus_negative_outcome_wait)]
    fn an_inherited_ordinary_read_cannot_wait_for_the_lifecycle_writer() {
        let outcome_try = outcome_lock_lookup_is_nonblocking_even_in_legacy_fallback(ReadMode::Ordinary, false);
        let status = ordinary_finish_observation_mode!(true);
        let status_try = publication_read_must_try_lock!(false, status);
        let try_only = outcome_try && status_try;
        proof { assert(!try_only); }
    }

    #[cfg(cockpit_verus_negative_outcome_fallback)]
    fn nested_provider_cannot_reintroduce_recovery_during_plain_outcome() {
        let result = classify_outcome_lookup(ReadMode::Provider, true);
        proof { assert(matches!(result, PublicationStartup::Recover)); }
    }
}

fn main() {}

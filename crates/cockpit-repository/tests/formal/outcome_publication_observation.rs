use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod rule;
use rule::{
    PendingPublication, PublicationStartup, ReadMode, ordinary_finish_observation_mode, public_outcome_read_mode,
    publication_read_can_recover, publication_read_must_try_lock, publication_read_startup_purpose, publication_startup_route,
};

verus! {
    #[verifier::external_type_specification]
    struct ExPublicationStartup(PublicationStartup);

    #[verifier::external_type_specification]
    struct ExReadMode(ReadMode);

    #[verifier::external_type_specification]
    struct ExPendingPublication(PendingPublication);

    fn exact_startup_for_observation_mode(mode: ReadMode, pending: bool) -> (result: PublicationStartup)
        ensures
            !pending ==> matches!(result, PublicationStartup::Committed),
            pending && matches!(mode, ReadMode::Ordinary | ReadMode::Provider | ReadMode::Publishing)
                ==> matches!(result, PublicationStartup::Recover),
            pending && matches!(mode, ReadMode::PendingStatusHint)
                ==> matches!(result, PublicationStartup::Hold),
            pending && matches!(mode, ReadMode::CommittedOnly | ReadMode::PublicStatus | ReadMode::PublicOutcome)
                ==> matches!(result, PublicationStartup::Refuse),
    {
        let purpose = publication_read_startup_purpose!(mode);
        publication_startup_route!(purpose => pending)
    }

    fn classify_outcome_lookup(requested: ReadMode, pending: bool) -> (result: PublicationStartup)
        ensures
            !pending ==> matches!(result, PublicationStartup::Committed),
            pending ==> matches!(result, PublicationStartup::Refuse),
    {
        let mode = public_outcome_read_mode!(true, requested);
        exact_startup_for_observation_mode(mode, pending)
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
        let publishing = classify_outcome_lookup(ReadMode::Publishing, true);
        let hint = classify_outcome_lookup(ReadMode::PendingStatusHint, true);
        let internal_hint = exact_startup_for_observation_mode(ReadMode::PendingStatusHint, true);
        proof {
            assert(matches!(committed, PublicationStartup::Committed));
            assert(matches!(direct, PublicationStartup::Refuse));
            assert(matches!(legacy, PublicationStartup::Refuse));
            assert(try_only);
            assert(matches!(provider, PublicationStartup::Refuse));
            assert(matches!(publishing, PublicationStartup::Refuse));
            assert(matches!(hint, PublicationStartup::Refuse));
            assert(matches!(internal_hint, PublicationStartup::Hold));
        }
    }

    fn public_finish_status_never_waits_or_repairs_and_internal_mode_is_unchanged(nested: bool) {
        let status = ordinary_finish_observation_mode!(true);
        let ordinary = ordinary_finish_observation_mode!(false);
        let tries = publication_read_must_try_lock!(nested, status);
        let recovers = publication_read_can_recover!(status);
        let pending_status = exact_startup_for_observation_mode(status, true);
        let pending_ordinary = exact_startup_for_observation_mode(ordinary, true);
        proof {
            assert(tries && !recovers);
            assert(matches!(ordinary, ReadMode::Ordinary));
            assert(matches!(pending_status, PublicationStartup::Refuse));
            assert(matches!(pending_ordinary, PublicationStartup::Recover));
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
    #[cfg(cockpit_verus_negative_outcome_status_hint_hold)]
    fn inherited_pending_status_hint_cannot_hold_public_outcome() {
        let result = classify_outcome_lookup(ReadMode::PendingStatusHint, true);
        proof { assert(matches!(result, PublicationStartup::Hold)); }
    }
}

fn main() {}

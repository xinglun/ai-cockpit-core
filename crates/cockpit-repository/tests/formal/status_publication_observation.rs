use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod rule;

use rule::{PendingPublication, PublicationStartup, ReadMode, publication_read_can_recover,
    publication_read_must_try_lock, publication_read_startup_purpose, publication_startup_route};

verus! {
    #[verifier::external_type_specification]
    struct ExPublicationStartup(PublicationStartup);

    #[verifier::external_type_specification]
    struct ExReadMode(ReadMode);

    #[verifier::external_type_specification]
    struct ExPendingPublication(PendingPublication);

    fn classify_public_status(pending: bool) -> (result: PublicationStartup)
        ensures
            (result is Committed) <==> !pending,
            (result is Refuse) <==> pending,
            !(result is Recover),
            !(result is Hold),
    {
        let mode = ReadMode::PublicStatus;
        publication_startup_route!(publication_read_startup_purpose!(mode) => pending)
    }

    fn public_status_is_always_nonblocking_observation(nested: bool) -> (try_only: bool)
        ensures try_only,
    {
        publication_read_must_try_lock!(nested, ReadMode::PublicStatus)
    }

    fn status_reads_committed_and_holds_pending_without_repair() {
        let committed = classify_public_status(false);
        let pending = classify_public_status(true);
        let root_read = public_status_is_always_nonblocking_observation(false);
        let nested_read = public_status_is_always_nonblocking_observation(true);
        proof {
            assert(matches!(committed, PublicationStartup::Committed));
            assert(matches!(pending, PublicationStartup::Refuse));
            assert(root_read && nested_read);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn public_status_cannot_auto_recover() {
        let result = classify_public_status(true);
        proof {
            assert(matches!(result, PublicationStartup::Recover));
        }
    }

    #[cfg(cockpit_verus_negative_status_hold)]
    fn public_status_cannot_be_confused_with_pending_hint() {
        let result = classify_public_status(true);
        proof { assert(result is Hold); }
    }

    #[cfg(cockpit_verus_negative_status_wait)]
    fn public_status_cannot_select_blocking_lock() {
        let try_only = public_status_is_always_nonblocking_observation(false);
        proof { assert(!try_only); }
    }
}

fn main() {}

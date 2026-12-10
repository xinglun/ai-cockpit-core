use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod rule;

use rule::{PublicationStartup, ReadMode, publication_read_can_recover, publication_startup_route};

verus! {
    #[verifier::external_type_specification]
    struct ExPublicationStartup(PublicationStartup);

    #[verifier::external_type_specification]
    struct ExReadMode(ReadMode);

    fn classify_public_status(pending: bool) -> (result: PublicationStartup)
        ensures
            !pending ==> matches!(result, PublicationStartup::Committed),
            pending ==> matches!(result, PublicationStartup::Refuse),
    {
        let mode = ReadMode::PublicStatus;
        publication_startup_route!(publication_read_can_recover!(mode), pending)
    }

    fn status_reads_committed_and_holds_pending_without_repair() {
        let committed = classify_public_status(false);
        let pending = classify_public_status(true);
        proof {
            assert(matches!(committed, PublicationStartup::Committed));
            assert(matches!(pending, PublicationStartup::Refuse));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn public_status_cannot_auto_recover() {
        let result = classify_public_status(true);
        proof {
            assert(matches!(result, PublicationStartup::Recover));
        }
    }
}

fn main() {}

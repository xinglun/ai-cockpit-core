use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod rule;

use rule::{PublicationStartup, publication_startup_route};

verus! {
    #[verifier::external_type_specification]
    struct ExPublicationStartup(PublicationStartup);

    fn classify(recover_pending: bool, pending: bool) -> (result: PublicationStartup)
        ensures
            !pending ==> matches!(result, PublicationStartup::Committed),
            pending && recover_pending ==> matches!(result, PublicationStartup::Recover),
            pending && !recover_pending ==> matches!(result, PublicationStartup::Refuse),
    {
        publication_startup_route!(recover_pending, pending)
    }

    fn committed_only_branch_never_recovers_pending_publication() {
        let committed = classify(false, false);
        let refused = classify(false, true);
        let writer_recovers = classify(true, true);
        proof {
            assert(matches!(committed, PublicationStartup::Committed));
            assert(matches!(refused, PublicationStartup::Refuse));
            assert(matches!(writer_recovers, PublicationStartup::Recover));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn committed_reader_cannot_enter_recovery() {
        let result = classify(false, true);
        proof {
            assert(matches!(result, PublicationStartup::Recover));
        }
    }
}

fn main() {}

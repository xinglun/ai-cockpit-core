use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod rule;

use rule::{PendingPublication, PublicationStartup, ReadMode, publication_read_can_recover, publication_read_startup_purpose, publication_startup_route};

verus! {
    #[verifier::external_type_specification]
    struct ExPublicationStartup(PublicationStartup);

    #[verifier::external_type_specification]
    struct ExReadMode(ReadMode);

    fn classify(mode: ReadMode, pending: bool) -> (result: PublicationStartup)
        ensures
            (result is Committed) <==> !pending,
            (result is Recover) <==> (pending && (mode is Ordinary || mode is Provider || mode is Publishing)),
            (result is Hold) <==> (pending && mode is PendingStatusHint),
            (result is Refuse) <==> (pending && (mode is CommittedOnly || mode is PublicStatus || mode is PublicOutcome)),
    {
        publication_startup_route!(publication_read_startup_purpose!(mode) => pending)
    }

    fn committed_only_branch_never_recovers_pending_publication() {
        let committed = classify(ReadMode::CommittedOnly, false);
        let refused = classify(ReadMode::CommittedOnly, true);
        let writer_recovers = classify(ReadMode::Ordinary, true);
        let writer_committed = classify(ReadMode::Ordinary, false);
        let held = classify(ReadMode::PendingStatusHint, true);
        proof {
            assert(matches!(committed, PublicationStartup::Committed));
            assert(matches!(refused, PublicationStartup::Refuse));
            assert(matches!(writer_recovers, PublicationStartup::Recover));
            assert(matches!(writer_committed, PublicationStartup::Committed));
            assert(held is Hold);
        }
    }

    #[verifier::external_type_specification]
    struct ExPendingPublication(PendingPublication);

    fn classify_actual_pending_publication(purpose: PendingPublication, pending: bool)
        -> (step: PublicationStartup)
        ensures
            (step is Committed) <==> !pending,
            (step is Recover) <==> pending && purpose is Recover,
            (step is Hold) <==> pending && purpose is Hold,
            (step is Refuse) <==> pending && purpose is Refuse,
    {
        publication_startup_route!(purpose => pending)
    }

    #[cfg(cockpit_verus_negative_publication_hold)]
    fn pending_hold_is_not_a_recovery_or_refusal() {
        let step = classify_actual_pending_publication(PendingPublication::Hold, true);
        proof { assert(step is Recover || step is Refuse); }
    }

    #[cfg(cockpit_verus_negative)]
    fn committed_reader_cannot_enter_recovery() {
        let result = classify(ReadMode::CommittedOnly, true);
        proof {
            assert(matches!(result, PublicationStartup::Recover));
        }
    }
}

fn main() {}

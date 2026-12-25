use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/authority_termination_startup_rule.rs"]
mod rule;
use rule::{
    WriterPurpose, retain_pending_during_authority_termination,
    retain_pending_during_parallel_coordination, writer_pending_publication,
};

verus! {
    #[verifier::external_type_specification]
    struct ExWriterPurpose(WriterPurpose);

    fn hold_without_repair(purpose: WriterPurpose) -> (hold: bool)
        ensures
            matches!(purpose, WriterPurpose::TerminateAuthority) ==> hold,
            !matches!(purpose, WriterPurpose::TerminateAuthority) ==> !hold,
    {
        retain_pending_during_authority_termination!(purpose)
    }

    fn only_authority_termination_holds_pending_verification_without_repair() {
        let termination = hold_without_repair(WriterPurpose::TerminateAuthority);
        let competing = hold_without_repair(WriterPurpose::Competing);
        let finish = hold_without_repair(WriterPurpose::ExactFinish);
        proof {
            assert(termination);
            assert(!competing && !finish);
        }
    }

    enum PendingPublication { Recover, Hold, Refuse }

    proof fn exact_writer_purpose_selects_hold_or_recover(purpose: WriterPurpose) {
        let selected = writer_pending_publication!(purpose);
        assert((selected is Hold) <==> (
            purpose is TerminateAuthority || purpose is OptionalCleanupObservation
                || purpose is ParallelCoordination
        ));
        assert((selected is Recover) <==> (purpose is Competing || purpose is ExactFinish));
        assert(!(selected is Refuse));
    }

    #[cfg(cockpit_verus_negative)]
    fn ordinary_writer_does_not_share_termination_hold() {
        let competing = hold_without_repair(WriterPurpose::Competing);
        proof {
            assert(competing);
        }
    }
}

fn main() {}

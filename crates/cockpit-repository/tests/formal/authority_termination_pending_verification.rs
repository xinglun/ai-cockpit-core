use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/authority_termination_startup_rule.rs"]
mod rule;
use rule::{WriterPurpose, retain_pending_during_authority_termination};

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

    #[cfg(cockpit_verus_negative)]
    fn ordinary_writer_does_not_share_termination_hold() {
        let competing = hold_without_repair(WriterPurpose::Competing);
        proof {
            assert(competing);
        }
    }
}

fn main() {}

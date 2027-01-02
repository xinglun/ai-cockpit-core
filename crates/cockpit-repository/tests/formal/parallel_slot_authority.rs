use vstd::prelude::*;

#[path = "../../src/authorization_rules.rs"]
mod rule;
use rule::native_task_action_admitted;
#[path = "../../src/lifecycle_lock_guard/authority_termination_startup_rule.rs"]
mod writer_rule;
#[path = "../../src/lifecycle_lock_guard/batch_ledger_publication_rule.rs"]
mod publication_rule;
use writer_rule::{
    WriterPurpose, retain_pending_during_authority_termination,
    retain_pending_during_parallel_coordination, writer_pending_publication,
};
use publication_rule::{PendingPublication, PublicationStartup, publication_startup_route};

verus! {
    #[verifier::external_type_specification]
    struct ExWriterPurpose(WriterPurpose);

    #[verifier::external_type_specification]
    struct ExPublicationStartup(PublicationStartup);

    #[verifier::external_type_specification]
    struct ExPendingPublication(PendingPublication);

    fn admission_requires_current_explicit_parallel_authority(
        active: bool, explicitly_allowed: bool, exact_caller: bool,
    ) -> (allowed: bool)
        ensures allowed == (active && explicitly_allowed && exact_caller),
    {
        exact_caller && native_task_action_admitted!(
            active, false, false, explicitly_allowed
        )
    }

    fn parallel_acquire_does_not_repair_pending(pending: bool) -> (will_repair: bool)
        ensures !will_repair,
    {
        let selected = writer_pending_publication!(WriterPurpose::ParallelCoordination);
        let route = publication_startup_route!(selected => pending);
        proof {
            assert(pending ==> matches!(route, PublicationStartup::Hold));
            assert(!pending ==> matches!(route, PublicationStartup::Committed));
        }
        matches!(route, PublicationStartup::Recover)
    }

    #[cfg(cockpit_verus_negative_parallel_acquire_recovers)]
    fn merely_trying_to_reserve_does_not_recover_another_publication() {
        let repair = parallel_acquire_does_not_repair_pending(true);
        proof { assert(repair); }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_withdrawn_grant_does_not_reserve_a_parallel_slot() {
        let allowed = admission_requires_current_explicit_parallel_authority(false, true, true);
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative_parallel_borrowed_action)]
    fn another_action_or_caller_cannot_reserve_a_parallel_slot() {
        let allowed = admission_requires_current_explicit_parallel_authority(true, false, true);
        proof { assert(allowed); }
    }
}

fn main() {}

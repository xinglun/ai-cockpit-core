use vstd::prelude::*;

#[path = "../../src/lifecycle/supersede_recovery_binding_rule.rs"]
mod rule;

use rule::{StrictSuccessorBinding, strict_successor_binding, supersede_contract_binding};

verus! {
    #[verifier::external_type_specification]
    struct ExStrictSuccessorBinding(StrictSuccessorBinding);

    fn strict_supersede_requires_bound_contract_reciprocal_summary_and_compatible_mode(
        bound_contract: bool,
        reciprocal_summary: bool,
        compatible_mode: bool,
    ) -> (accepted: bool)
        ensures accepted == (bound_contract && reciprocal_summary && compatible_mode),
    {
        matches!(
            strict_successor_binding!(bound_contract, reciprocal_summary, compatible_mode),
            StrictSuccessorBinding::Accepted
        )
    }

    fn archive_and_admission_share_exact_contract_evidence(
        explicit: Option<u64>,
        predecessor: u64,
        current: u64,
        checkpoint: bool,
        current_amendment: bool,
    ) -> (accepted: bool)
        ensures
            accepted == match explicit {
                Some(bound) => bound == current,
                None => predecessor == current || (checkpoint && current_amendment),
            },
            explicit.is_some() ==> (accepted == (explicit == Some(current))),
    {
        supersede_contract_binding!(explicit, predecessor, current, checkpoint, current_amendment)
    }

    #[cfg(cockpit_verus_negative)]
    fn strict_supersede_can_accept_missing_reciprocal_summary() {
        let admitted =
            strict_supersede_requires_bound_contract_reciprocal_summary_and_compatible_mode(
                true, false, true,
            );
        let stale_archive = archive_and_admission_share_exact_contract_evidence(
            None, 5, 6, true, false,
        );
        let stale_supplied_current = archive_and_admission_share_exact_contract_evidence(
            Some(4), 5, 6, true, true,
        );
        proof {
            assert(admitted || stale_archive || stale_supplied_current);
        }
    }
}

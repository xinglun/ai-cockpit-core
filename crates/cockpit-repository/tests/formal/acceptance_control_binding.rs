use vstd::prelude::*;

#[path = "../../src/acceptance_control_rule.rs"]
mod rule;
use rule::{AcceptanceReference, acceptance_reference_route};

verus! {
    #[verifier::external_type_specification]
    struct AcceptanceReferenceSpec(AcceptanceReference);

    fn acceptance_control_reference(
        declared: bool,
        first_reference: bool,
    ) -> (route: AcceptanceReference)
        ensures
            matches!(route, AcceptanceReference::Current) <==> (declared && first_reference),
            matches!(route, AcceptanceReference::Unknown) <==> !declared,
            matches!(route, AcceptanceReference::Duplicate) <==> (declared && !first_reference),
    {
        acceptance_reference_route!(declared, first_reference)
    }

    spec fn acceptance_reference_set_transition(declared: Set<u64>, seen: Set<u64>, id: u64)
        -> (AcceptanceReference, Set<u64>)
    {
        acceptance_reference_route!(
            declared, seen => id,
            ids, candidate => ids.contains(candidate),
            prior, entry => (!prior.contains(entry), prior.insert(entry))
        )
    }

    proof fn typed_acceptance_updates_seen_only_for_declared_identity(
        declared: Set<u64>, seen: Set<u64>, id: u64,
    )
        ensures
            matches!(acceptance_reference_set_transition(declared, seen, id).0, AcceptanceReference::Unknown)
                <==> !declared.contains(id),
            matches!(acceptance_reference_set_transition(declared, seen, id).0, AcceptanceReference::Current)
                <==> declared.contains(id) && !seen.contains(id),
            matches!(acceptance_reference_set_transition(declared, seen, id).0, AcceptanceReference::Duplicate)
                <==> declared.contains(id) && seen.contains(id),
            acceptance_reference_set_transition(declared, seen, id).1 =~=
                (if declared.contains(id) { seen.insert(id) } else { seen }),
    {}

    #[cfg(cockpit_verus_negative)]
    fn undeclared_criterion_does_not_bind_planned_acceptance_evidence() {
        let route = acceptance_control_reference(false, true);
        proof {
            assert(matches!(route, AcceptanceReference::Current));
        }
    }
}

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

    #[cfg(cockpit_verus_negative)]
    fn undeclared_criterion_does_not_bind_planned_acceptance_evidence() {
        let route = acceptance_control_reference(false, true);
        proof {
            assert(matches!(route, AcceptanceReference::Current));
        }
    }
}

use vstd::prelude::*;

#[path = "../../src/governance/runtime/evidence_observation_rule.rs"]
mod rule;
use rule::observe_evidence_record;

verus! {
    proof fn evidence_observation_requires_its_exact_namespace_and_canonical_reference(
        namespace: bool, canonical: bool,
    ) ensures observe_evidence_record!(namespace, canonical) <==> namespace && canonical,
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn a_non_evidence_reference_can_reach_the_observation_reader() {
        let allowed = observe_evidence_record!(false, true);
        assert(allowed);
    }
}

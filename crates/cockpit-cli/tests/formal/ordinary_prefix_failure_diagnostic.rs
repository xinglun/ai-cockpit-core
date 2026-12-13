#[path = "../../src/local_repository_gates/ordinary_prefix_failure_rule.rs"]
#[macro_use]
mod ordinary_prefix_failure_rule;

use vstd::prelude::*;

verus! {
    fn prefix_failure_requires_confirmed_and_unambiguous_evidence(exact: bool, launch: bool, check: bool) -> (kind: u8)
        ensures
            kind == 1 <==> (exact && !launch && check),
            kind == 2 <==> (exact && launch && !check),
            kind == 0 <==> (!exact || launch == check),
    {
        ordinary_prefix_failure_class!(exact, launch, check)
    }

    #[cfg(cockpit_verus_negative)]
    fn absent_execution_evidence_cannot_be_a_gate_failure() {
        let kind = prefix_failure_requires_confirmed_and_unambiguous_evidence(false, false, true);
        proof { assert(kind == 1); }
    }
}

fn main() {}

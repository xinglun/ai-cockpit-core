use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/managed_git_effect/boundary_rule.rs"]
mod rule;
use rule::exact_external_receipt;

verus! {
    fn receipt_requires_operation_and_exact_binding(
        operation_matches: bool, binding_matches: bool,
    ) -> (matched: bool)
        ensures matched <==> operation_matches && binding_matches,
    {
        exact_external_receipt!(operation_matches, binding_matches)
    }

    #[cfg(cockpit_verus_negative)]
    fn mismatched_binding_cannot_authorize_external_receipt() {
        let matched = receipt_requires_operation_and_exact_binding(true, false);
        proof { assert(matched); }
    }
}

fn main() {}

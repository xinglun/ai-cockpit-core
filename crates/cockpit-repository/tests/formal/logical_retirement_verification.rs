use vstd::prelude::*;

#[path = "../../src/logical_retirement_verification_rule.rs"]
mod rule;

use rule::may_mint_logical_retirement;

verus! {
    fn only_current_exact_trusted_logical_retirement_mints_a_witness(
        logical_only: bool,
        exact_subject: bool,
        exact_pin: bool,
        current: bool,
        signature_valid: bool,
    ) -> (witness: bool)
        ensures
            witness <==> (logical_only && exact_subject && exact_pin && current && signature_valid),
    {
        may_mint_logical_retirement!(logical_only, exact_subject, exact_pin, current, signature_valid)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_valid_signature_can_retire_a_sibling_resource() {
        let witness = only_current_exact_trusted_logical_retirement_mints_a_witness(
            true, false, true, true, true,
        );
        proof {
            assert(witness);
        }
    }
}

fn main() {}

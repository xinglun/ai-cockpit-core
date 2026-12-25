use vstd::prelude::*;

#[path = "../../src/logical_retirement_verification_rule.rs"]
mod rule;

use rule::{logical_retirement_pin_matches, logical_retirement_subject_matches, logical_retirement_time_current, may_mint_logical_retirement};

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

    proof fn exact_logical_subject_and_issuer_pin_bind_every_independent_identity(
        subject_valid: bool, observed_subject: u128, expected_subject: u128,
        pin_repository: u128, repository: u128, pin_store: u128, store: u128,
        pin_issuer: u128, issuer: u128, pin_key: u128, key: u128,
    ) {
        assert(logical_retirement_subject_matches!(subject_valid, observed_subject, expected_subject)
            <==> (subject_valid && observed_subject == expected_subject));
        assert(logical_retirement_pin_matches!(pin_repository, repository, pin_store, store, pin_issuer, issuer, pin_key, key)
            <==> (pin_repository == repository && pin_store == store && pin_issuer == issuer && pin_key == key));
    }

    fn logical_retirement_time_requires_current_bounded_ordered_proof(
        valid_from: i64, issued: i64, now: i64, expires: i64, pin_expires: i64, max_age: i64,
    ) -> (current: bool)
        ensures
            current <==> (valid_from > 0 && issued >= valid_from && issued <= now
                && now < expires && now < pin_expires
                && (expires as int) - (issued as int) >= 1
                && (expires as int) - (issued as int) <= max_age),
            now >= expires ==> !current,
            now >= pin_expires ==> !current,
    {
        logical_retirement_time_current!(valid_from, issued, now, expires, pin_expires, max_age)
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

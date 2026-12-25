#[path = "../../src/local_repository_gates/full_fallback_admission/binding_rule.rs"]
mod binding_rule;

use vstd::prelude::*;

verus! {
    fn admits_exact_live_binding(expected_base: u64, observed_base: u64, now: u64, cutoff: u64)
        -> (admitted: bool)
        ensures admitted <==> expected_base == observed_base && now < cutoff,
    {
        binding_rule::exact_full_fallback_binding!(expected_base, observed_base, now < cutoff)
    }

    fn verifies_present_current_receipt(
        head: Option<u64>, expected_head: u64, manifest: Option<u64>, expected_manifest: u64,
        state: Option<u64>, changes: Option<usize>,
    ) -> (valid: bool)
        ensures valid <==> head == Some(expected_head) && manifest == Some(expected_manifest)
            && state == Some(1u64) && changes.is_some() && changes.unwrap() > 0,
    {
        binding_rule::verified_receipt_identity!(
            head, expected_head, manifest, expected_manifest, state, 1u64, changes
        )
    }

    fn ordinary_route_scope(
        stage: u8, event: Option<u8>, risk: u8, has_contract_path: bool,
        has_contract_digest: bool, has_development: bool,
    ) -> (valid: bool)
        ensures valid <==> ((stage == 1 && event == Some(1u8)) || (stage == 2 && event == Some(3u8)))
            && (risk == 1 || risk == 2 || risk == 3)
            && !has_contract_path && !has_contract_digest && !has_development,
    {
        binding_rule::ordinary_uncontracted_route!(
            stage, event, risk, (1u8, 1u8), (2u8, 3u8), (1u8, 2u8, 3u8),
            has_contract_path, has_contract_digest, has_development
        )
    }

    #[cfg(cockpit_verus_negative_contract)]
    fn contract_digest_without_path_cannot_admit_ordinary_route() {
        let valid = ordinary_route_scope(1, Some(1), 1, false, true, false);
        proof { assert(valid); }
    }

    #[cfg(cockpit_verus_negative)]
    fn exact_base_does_not_renew_expired_binding() {
        let admitted = admits_exact_live_binding(42, 42, 90, 90);
        proof { assert(admitted); }
    }
    #[cfg(cockpit_verus_negative_observation)]
    fn unknown_observation_cannot_bind_receipt() {
        let valid = verifies_present_current_receipt(Some(42), 42, Some(17), 17, None, Some(1));
        proof { assert(valid); }
    }
}

fn main() {}

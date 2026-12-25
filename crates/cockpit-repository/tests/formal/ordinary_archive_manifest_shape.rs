use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/signed_layout/archive_manifest_shape_rule.rs"]
mod archive_manifest_shape_rule;
use archive_manifest_shape_rule::{ordinary_archive_manifest_shape, ordinary_archive_contract_policy, ordinary_archive_required_keys_present};

verus! {
    proof fn admits_only_legacy_or_exact_transport_origin(
        complete: bool,
        extras: usize,
        present: bool,
        exact: bool,
    ) {
        let accepted = ordinary_archive_manifest_shape!(complete, extras, present, exact);
        assert(accepted == (complete && ((extras == 0 && !present)
            || (extras == 1 && present && exact))));
    }

    proof fn either_archive_shape_requires_an_unprotected_contract(
        legacy_or_modern_exact_shape: bool,
        unprotected: bool,
    ) {
        assert(!ordinary_archive_contract_policy!(legacy_or_modern_exact_shape, false));
        assert(ordinary_archive_contract_policy!(true, unprotected) == unprotected);
        assert(!ordinary_archive_contract_policy!(false, unprotected));
    }

    spec fn adjusted_archive_extras(object_len: usize, base_len: usize, authority: bool) -> int {
        let extras = if object_len >= base_len { object_len as int - base_len as int } else { 0 };
        if authority && extras > 0 { extras - 1 } else { extras }
    }

    fn actual_manifest_shape_binds_key_count_and_optional_origin_version(
        complete: bool, object_len: usize, base_len: usize, authority: bool,
        origin: Option<Option<u64>>, expected_version: u64,
    ) -> (accepted: bool)
        ensures accepted <==> (complete && object_len >= base_len && (!authority || (object_len > base_len && origin.is_some()))
            && ((adjusted_archive_extras(object_len, base_len, authority) == 0 && origin.is_none())
                || (adjusted_archive_extras(object_len, base_len, authority) == 1 && origin == Some(Some(expected_version))))),
        object_len < base_len ==> !accepted,
        origin == Some(None) ==> !accepted,
        authority && origin.is_none() ==> !accepted,
    {
        ordinary_archive_manifest_shape!(complete, object_len, base_len, authority, origin, expected_version)
    }

    spec fn all_known_archive_keys_present(required: Set<u128>, observed: Set<u128>) -> bool {
        required.subset_of(observed)
    }

    proof fn any_missing_known_archive_key_refuses_the_actual_manifest_shape(
        required: Set<u128>, observed: Set<u128>, missing: u128, object_len: usize, base_len: usize,
        authority: bool, origin: Option<Option<u64>>, expected_version: u64,
    ) {
        let complete = ordinary_archive_required_keys_present!(required, observed, all_known_archive_keys_present);
        let accepted = ordinary_archive_manifest_shape!(complete, object_len, base_len, authority, origin, expected_version);
        assert(complete <==> required.subset_of(observed));
        assert(accepted ==> required.subset_of(observed));
        if required.contains(missing) && !observed.contains(missing) {
            assert(!complete);
            assert(!accepted);
        }
    }

    spec fn exact_archive_key_set(
        required: Set<u128>, authority_key: u128, origin_key: u128,
        authority: bool, origin_present: bool,
    ) -> Set<u128> {
        let expected = if authority { required.insert(authority_key) } else { required };
        if origin_present { expected.insert(origin_key) } else { expected }
    }

    proof fn accepted_manifest_has_only_the_exact_base_and_named_optional_keys(
        required: Set<u128>, observed: Set<u128>, object_len: usize, base_len: usize,
        authority_key: u128, origin_key: u128, origin: Option<Option<u64>>, expected_version: u64,
    ) -> (accepted: bool)
        requires required.len() == base_len, observed.len() == object_len,
            !required.contains(authority_key), !required.contains(origin_key), authority_key != origin_key,
            origin.is_some() == observed.contains(origin_key),
        ensures accepted ==> observed =~= exact_archive_key_set(
            required, authority_key, origin_key, observed.contains(authority_key), origin.is_some()
        ),
    {
        let authority = observed.contains(authority_key);
        let complete = ordinary_archive_required_keys_present!(required, observed, all_known_archive_keys_present);
        let accepted = ordinary_archive_manifest_shape!(complete, object_len, base_len, authority, origin, expected_version);
        if accepted {
            let expected = exact_archive_key_set(required, authority_key, origin_key, authority, origin.is_some());
            assert(object_len as int == base_len as int + (if authority { 1int } else { 0int }) + (if origin.is_some() { 1int } else { 0int }));
            assert(expected.subset_of(observed));
            assert(expected.len() == observed.len());
            vstd::set_lib::lemma_subset_equality(expected, observed);
            assert(expected =~= observed);
        }
        accepted
    }

    #[cfg(cockpit_verus_negative_archive_foreign_key)]
    proof fn same_cardinality_substituted_key_cannot_be_accepted() {
        let required = set![1u128, 2u128];
        let observed = set![1u128, 5u128];
        let accepted = accepted_manifest_has_only_the_exact_base_and_named_optional_keys(
            required, observed, 2, 2, 3, 4, None, 1,
        );
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative_archive_impossible_cardinality)]
    fn fewer_rows_than_required_cannot_be_an_exact_archive_shape() {
        let accepted = actual_manifest_shape_binds_key_count_and_optional_origin_version(
            true, 12, 13, false, None, 1,
        );
        proof { assert(accepted); }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unknown_additional_metadata_can_be_accepted() {
        let accepted = ordinary_archive_manifest_shape!(true, 2usize, true, true);
        assert(accepted);
    }
}

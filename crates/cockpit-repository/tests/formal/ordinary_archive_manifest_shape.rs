use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/signed_layout/archive_manifest_shape_rule.rs"]
mod archive_manifest_shape_rule;
use archive_manifest_shape_rule::{ordinary_archive_manifest_shape, ordinary_archive_contract_policy};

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

    #[cfg(cockpit_verus_negative)]
    proof fn unknown_additional_metadata_can_be_accepted() {
        let accepted = ordinary_archive_manifest_shape!(true, 2usize, true, true);
        assert(accepted);
    }
}

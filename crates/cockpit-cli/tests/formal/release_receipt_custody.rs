use vstd::prelude::*;

#[path = "../../src/repository_gate_inventory/release_receipt_custody.rs"]
mod release_receipt_custody;
use release_receipt_custody::{ReleaseReceiptMismatch, release_receipt_mismatch};

verus! {
    #[verifier::external_type_specification]
    pub struct ReleaseReceiptMismatchSpec(ReleaseReceiptMismatch);

    fn release_route_identity_and_full_inventory(
        schema: bool,
        manifest: bool,
        exact_revision: bool,
        release_stage: bool,
        full_ordered_inventory: bool,
    ) -> (failure: Option<ReleaseReceiptMismatch>)
        ensures
            failure is None <==> schema && manifest && exact_revision && release_stage
                && full_ordered_inventory,
    {
        release_receipt_mismatch!(schema, manifest, exact_revision, release_stage, full_ordered_inventory)
    }

    #[cfg(cockpit_verus_negative)]
    fn same_revision_full_ordinary_ci_route_cannot_satisfy_release() {
        let failure = release_route_identity_and_full_inventory(true, true, true, false, true);
        proof {
            assert(failure is None);
        }
    }
}

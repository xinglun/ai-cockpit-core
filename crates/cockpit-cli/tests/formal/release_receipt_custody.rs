use vstd::prelude::*;

#[path = "../../src/repository_gate_inventory/release_receipt_custody.rs"]
mod release_receipt_custody;
use release_receipt_custody::{ReleaseReceiptMismatch, release_receipt_mismatch, validate_release_receipt};
#[path = "../../../cockpit-verification/src/gate_plan/receipt_digest_rule.rs"]
mod receipt_digest_rule;
use receipt_digest_rule::validate_gate_plan_receipt_digest;


macro_rules! exact_spec_eq {
    ($left:expr, $right:expr) => { spec_eq($left, $right) };
}

verus! {
    #[verifier::external_type_specification]
    pub struct ReleaseReceiptMismatchSpec(ReleaseReceiptMismatch);

    ghost struct RouteIdentity {
        schema: u32,
        kind: Seq<u8>,
        manifest: Seq<u8>,
        revision: Seq<u8>,
        stage: Seq<u8>,
        required: Seq<Seq<u8>>,
        order: Seq<Seq<u8>>,
        receipt_digest: Seq<u8>,
        requested_profile: Option<Seq<u8>>,
        automatic_profile: Seq<u8>,
        path_decisions: Seq<Seq<u8>>,
        selected_profile: Seq<u8>,
    }

    enum DigestValidationError { PlanMismatch, EncodeFailure }

    spec fn impact_schema() -> u32 { 2 }

    proof fn receipt_digest_validation_requires_current_shape_and_exact_recomputation(
        route: RouteIdentity, recomputed_receipt_digest: Result<Seq<u8>, DigestValidationError>,
    ) -> (result: Result<(), DigestValidationError>)
        ensures result == if route.schema == impact_schema()
            && (route.requested_profile.is_some() || route.automatic_profile.len() != 0
                || route.path_decisions.len() != 0 || route.selected_profile.len() != 0)
        {
            Err(DigestValidationError::PlanMismatch)
        } else {
            match recomputed_receipt_digest {
                Ok(digest) => if route.receipt_digest == digest { Ok(()) } else { Err(DigestValidationError::PlanMismatch) },
                Err(error) => Err(error),
            }
        },
    {
        let zero: nat = 0;
        validate_gate_plan_receipt_digest!(
            compare: exact_spec_eq,
            schema: route.schema => impact_schema(),
            requested_profile: route.requested_profile,
            automatic_profile_len: route.automatic_profile.len(),
            path_decisions_len: route.path_decisions.len(),
            selected_profile_len: route.selected_profile.len(),
            zero: zero,
            supplied: route.receipt_digest,
            recomputed: recomputed_receipt_digest,
            mismatch: DigestValidationError::PlanMismatch,
        )
    }

    proof fn release_route_identity_and_full_inventory(
        route: RouteIdentity,
        expected_schema: u32,
        expected_manifest: Seq<u8>,
        expected_revision: Seq<u8>,
        required: Seq<Seq<u8>>,
        order: Seq<Seq<u8>>,
        recomputed_receipt_digest: Result<Seq<u8>, DigestValidationError>,
    ) -> (out: (Option<ReleaseReceiptMismatch>, Option<Result<(), DigestValidationError>>))
        ensures
            out.0 is None <==> route.schema == expected_schema
                && route.kind == seq![b'r', b'e', b'p', b'o', b's', b'i', b't', b'o', b'r', b'y', b'_', b'q', b'u', b'a', b'l', b'i', b't', b'y', b'_', b'r', b'o', b'u', b't', b'e']
                && route.manifest == expected_manifest && route.revision == expected_revision
                && route.stage == seq![b'r', b'e', b'l', b'e', b'a', b's', b'e']
                && route.required == required && route.order == order,

            out.1.is_none() <==> !(out.0 is None),
            out.1 == Some(Ok(())) <==> out.0 is None
                && (route.schema != impact_schema() || (route.requested_profile.is_none()
                    && route.automatic_profile.len() == 0 && route.path_decisions.len() == 0
                    && route.selected_profile.len() == 0))
                && recomputed_receipt_digest == Ok(route.receipt_digest),
    {
        let (failure, digest_validation) = validate_release_receipt!(
            release_receipt_mismatch!(
                compare: exact_spec_eq,
                schema: route.schema => expected_schema,
                kind: route.kind => seq![b'r', b'e', b'p', b'o', b's', b'i', b't', b'o', b'r', b'y', b'_', b'q', b'u', b'a', b'l', b'i', b't', b'y', b'_', b'r', b'o', b'u', b't', b'e'],
                manifest: route.manifest => expected_manifest,
                revision: route.revision => expected_revision,
                stage: route.stage => seq![b'r', b'e', b'l', b'e', b'a', b's', b'e'],
                required: route.required => required,
                order: route.order => order,
            ),
            receipt_digest_validation_requires_current_shape_and_exact_recomputation(route, recomputed_receipt_digest)
        );
        (failure, digest_validation)
    }

    #[cfg(cockpit_verus_negative)]
    proof fn same_revision_full_ordinary_ci_route_cannot_satisfy_release() {
        let manifest = seq![1u8];
        let revision = seq![2u8];
        let inventory = seq![seq![3u8], seq![4u8]];
        let digest = seq![5u8];
        let (failure, _) = release_route_identity_and_full_inventory(
            RouteIdentity {
                schema: 2,
                kind: seq![b'r', b'e', b'p', b'o', b's', b'i', b't', b'o', b'r', b'y', b'_', b'q', b'u', b'a', b'l', b'i', b't', b'y', b'_', b'r', b'o', b'u', b't', b'e'],
                manifest,
                revision,
                stage: seq![b'p', b'r'],
                required: inventory,
                order: inventory,
                receipt_digest: digest,
                requested_profile: None, automatic_profile: Seq::empty(), path_decisions: Seq::empty(), selected_profile: Seq::empty(),
            },
            2, manifest, revision, inventory, inventory, Ok(digest),
        );
        assert(failure is None);
    }
}

fn main() {}

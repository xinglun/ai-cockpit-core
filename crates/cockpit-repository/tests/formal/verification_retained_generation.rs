use vstd::prelude::*;

#[path = "../../src/lifecycle/verification_retained_generation_rule.rs"]
mod verification_retained_generation_rule;
#[path = "../../src/lifecycle_lock_guard/verification_generation_retention_rule.rs"]
mod verification_generation_retention_rule;
use verification_generation_retention_rule::retained_generation_binding;
use verification_retained_generation_rule::durable_full_capture;

verus! {
    proof fn typed_ordinary_full_capture_selects_durable_publication(
        runtime: bool,
        ordinary: bool,
        full: bool,
    ) {
        assert(durable_full_capture!(runtime, ordinary, full) == (runtime && ordinary && full));
        assert(durable_full_capture!(true, true, true));
        assert(!durable_full_capture!(true, true, false));
    }

    proof fn legacy_policy_binding_cannot_replace_existing_subject_binding(existing: bool, exact_policy: bool) {
        assert(retained_generation_binding!(existing, exact_policy) == (existing && exact_policy));
        assert(!retained_generation_binding!(false, true));
    }

    ghost struct RetentionBinding {
        bytes: u64,
        digest: Seq<u8>,
    }

    spec fn exact_retention_binding(before: Option<RetentionBinding>, observed: Option<RetentionBinding>) -> bool {
        before == observed
    }

    proof fn policy_binding_cannot_replace_existing_subject_binding(
        existing: bool,
        before: Option<RetentionBinding>,
        observed: Option<RetentionBinding>,
    )
        ensures
            retained_generation_binding!(
                existing, before => observed, left, right => exact_retention_binding(left, right)
            ) == (existing && before == observed),
    {
        assert(retained_generation_binding!(
            existing, before => observed, left, right => exact_retention_binding(left, right)
        ) == (existing && before == observed));
        let current = RetentionBinding { bytes: 42, digest: seq![3u8, 1u8] };
        assert(!retained_generation_binding!(
            false, Some(current) => Some(current), left, right => exact_retention_binding(left, right)
        ));
    }

    #[cfg(cockpit_verus_negative_retention_full_digest)]
    proof fn same_prefix_foreign_retention_digest_cannot_restore() {
        let before = RetentionBinding { bytes: 42, digest: seq![3u8, 1u8] };
        let observed = RetentionBinding { bytes: 42, digest: seq![3u8, 2u8] };
        assert(before.digest[1] != observed.digest[1]);
        let accepted = retained_generation_binding!(
            true, Some(before) => Some(observed), left, right => exact_retention_binding(left, right)
        );
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative_retention_length)]
    proof fn equal_digest_with_different_bound_byte_length_cannot_restore() {
        let before = RetentionBinding { bytes: 42, digest: seq![3u8, 1u8] };
        let observed = RetentionBinding { bytes: 43, digest: seq![3u8, 1u8] };
        let accepted = retained_generation_binding!(
            true, Some(before) => Some(observed), left, right => exact_retention_binding(left, right)
        );
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative_retention_missing)]
    proof fn absent_retention_binding_cannot_match_present_binding() {
        let before = RetentionBinding { bytes: 42, digest: seq![3u8, 1u8] };
        let accepted = retained_generation_binding!(
            true, Some(before) => None, left, right => exact_retention_binding(left, right)
        );
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative)]
    proof fn different_retention_may_restore_original_bytes() {
        assert(retained_generation_binding!(true, false));
    }
}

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

    proof fn policy_binding_cannot_replace_existing_subject_binding(existing: bool, exact_policy: bool) {
        assert(retained_generation_binding!(existing, exact_policy) == (existing && exact_policy));
        assert(!retained_generation_binding!(false, true));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn different_retention_may_restore_original_bytes() {
        assert(retained_generation_binding!(true, false));
    }
}

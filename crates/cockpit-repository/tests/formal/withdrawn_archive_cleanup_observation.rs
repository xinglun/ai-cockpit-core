use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/archive_transaction/observation_rule.rs"]
mod observation_rule;
use observation_rule::observe_exact_cleanup_hold;

verus! {
    proof fn archive_cleanup_hold_requires_exact_committed_archive(
        exact_manifest: bool,
        complete_archive: bool,
    ) {
        assert(observe_exact_cleanup_hold!(exact_manifest, complete_archive) ==
            (exact_manifest && complete_archive));
        assert(observe_exact_cleanup_hold!(true, true));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn nonmatching_archive_may_be_reported_committed() {
        assert(observe_exact_cleanup_hold!(false, true));
    }
}

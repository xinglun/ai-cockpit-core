use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/archive_transaction/observation_rule.rs"]
mod observation_rule;
use observation_rule::{observe_exact_cleanup_hold, preserve_withdrawn_archive_close};

verus! {
    proof fn archive_cleanup_hold_requires_exact_committed_archive(
        exact_manifest: bool,
        complete_archive: bool,
        ordinary_archive: bool,
        confirmed_close: bool,
        invalid_frozen_usage: bool,
    ) {
        assert(observe_exact_cleanup_hold!(exact_manifest, complete_archive) ==
            (exact_manifest && complete_archive));
        assert(observe_exact_cleanup_hold!(true, true));
        let closed = preserve_withdrawn_archive_close!(
            ordinary_archive, confirmed_close, invalid_frozen_usage
        );
        assert(closed == (ordinary_archive && confirmed_close && !invalid_frozen_usage));
        assert(preserve_withdrawn_archive_close!(true, true, false));
    }

    #[cfg(cockpit_verus_negative_withdrawn_close)]
    proof fn withdrawn_cleanup_without_confirmed_close_may_be_closed() {
        assert(preserve_withdrawn_archive_close!(true, false, false));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn nonmatching_archive_may_be_reported_committed() {
        assert(observe_exact_cleanup_hold!(false, true));
    }
}

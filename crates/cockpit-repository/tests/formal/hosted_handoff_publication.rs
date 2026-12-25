use vstd::prelude::*;

#[path = "../../src/cleanup_recheck/hosted_handoff_publication_rule.rs"]
mod rule;

use rule::{hosted_handoff_review_matches, may_attempt_hosted_scan_lock, may_publish_hosted_handoff, may_record_bound_background_observation};

verus! {

    fn only_current_background_binding_may_record(
        time_left: bool, binding_current: bool,
    ) -> (record: bool)
        ensures record == (time_left && binding_current),
    {
        may_record_bound_background_observation!(time_left, binding_current)
    }

    fn hosted_scan_lock_never_retries_expired_or_permanent_errors(
        time_left: bool, retryable: bool,
    ) -> (attempt: bool)
        ensures attempt == (time_left && retryable),
    {
        may_attempt_hosted_scan_lock!(time_left, retryable)
    }

    #[cfg(cockpit_verus_negative_background_observation)]
    fn expired_or_stale_background_observation_can_record() {
        let stale = only_current_background_binding_may_record(true, false);
        let expired = only_current_background_binding_may_record(false, true);
        let expired_lock = hosted_scan_lock_never_retries_expired_or_permanent_errors(false, true);
        let broken_lock = hosted_scan_lock_never_retries_expired_or_permanent_errors(true, false);
        proof {
            assert(!expired_lock && !broken_lock);
            assert(stale || expired);
        }
    }

    fn exact_open_review_and_unchanged_local_binding_admit_publication(
        exact_open_review: bool,
        binding_unchanged: bool,
        common_dir_unchanged: bool,
    ) -> (publish: bool)
        ensures
            publish <==> (exact_open_review && binding_unchanged && common_dir_unchanged),
    {
        may_publish_hosted_handoff!(exact_open_review, binding_unchanged, common_dir_unchanged)
    }

    fn actual_hosted_review_binding_common_directory_and_deadline_control_publication(
        observed: Option<u128>, expected: u128, fresh: u128, prior: u128,
        fresh_common: u128, prior_common: u128, now: u64, deadline: u64, refreshed: Option<u128>,
    ) -> (allowed: (bool, bool))
        ensures
            allowed.0 <==> (observed == Some(expected) && fresh == prior && fresh_common == prior_common),
            allowed.1 <==> (now < deadline && refreshed.is_some()),
    {
        let open = hosted_handoff_review_matches!(observed, expected);
        (may_publish_hosted_handoff!(open, fresh, prior, fresh_common, prior_common),
            may_record_bound_background_observation!(now, deadline, refreshed))
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_local_binding_cannot_publish_an_open_review() {
        let publish = exact_open_review_and_unchanged_local_binding_admit_publication(
            true, false, true,
        );
        proof {
            assert(publish);
        }
    }
}

fn main() {}

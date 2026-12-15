use vstd::prelude::*;

#[path = "../../src/cleanup_recheck/hosted_handoff_publication_rule.rs"]
mod rule;

use rule::{may_publish_hosted_handoff, may_record_bound_background_observation};

verus! {

    fn only_current_background_binding_may_record(
        time_left: bool, binding_current: bool,
    ) -> (record: bool)
        ensures record == (time_left && binding_current),
    {
        may_record_bound_background_observation!(time_left, binding_current)
    }

    #[cfg(cockpit_verus_negative_background_observation)]
    fn expired_or_stale_background_observation_can_record() {
        let stale = only_current_background_binding_may_record(true, false);
        let expired = only_current_background_binding_may_record(false, true);
        proof { assert(stale || expired); }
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

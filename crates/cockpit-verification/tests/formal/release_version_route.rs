use vstd::prelude::*;

#[path = "../../src/workflow_structure/release_version_route/order.rs"]
mod order;

use order::{release_version_route_ordered, source_checkout_precedes_stage, version_restore_ordered};

verus! {
    fn requires_ordered_version_steps(source: [usize; 3], post: [usize; 5]) -> (valid: bool)
        ensures valid ==> (source[0] < source[1] < source[2]
                           && post[0] < post[1] < post[2] < post[3] < post[4]),
    {
        release_version_route_ordered!(source, post)
    }

    fn all_checkout_stage_restore_and_evidence_steps_are_ordered(
        source_checkout: usize, source: [usize; 3], restore: usize, post: [usize; 5],
    ) -> (valid: bool)
        ensures valid <==> (
            source_checkout < source[0] < source[1] < source[2]
                && post[0] < post[1] < post[2] < restore < post[3] < post[4]
        ),
    {
        source_checkout_precedes_stage!(source_checkout, source[0])
            && version_restore_ordered!(post[2], restore, post[3])
            && release_version_route_ordered!(source, post)
    }

    #[cfg(cockpit_verus_negative_restore_order)]
    fn late_restore_cannot_replace_fresh_post_release_verification() {
        let valid = all_checkout_stage_restore_and_evidence_steps_are_ordered(
            0, [1, 2, 3], 5, [0, 1, 2, 3, 4],
        );
        proof { assert(valid); }
    }

    #[cfg(cockpit_verus_negative)]
    fn missing_or_late_version_step_cannot_pass() {
        let valid = requires_ordered_version_steps([0, 2, 1], [0, 1, 2, 3, 4]);
        proof {
            assert(valid);
        }
    }
}

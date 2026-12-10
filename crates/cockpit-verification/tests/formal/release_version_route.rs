use vstd::prelude::*;

#[path = "../../src/workflow_structure/release_version_route/order.rs"]
mod order;

use order::release_version_route_ordered;

verus! {
    fn requires_ordered_version_steps(source: [usize; 3], post: [usize; 5]) -> (valid: bool)
        ensures valid ==> (source[0] < source[1] < source[2]
                           && post[0] < post[1] < post[2] < post[3] < post[4]),
    {
        release_version_route_ordered!(source, post)
    }

    #[cfg(cockpit_verus_negative)]
    fn missing_or_late_version_step_cannot_pass() {
        let valid = requires_ordered_version_steps([0, 2, 1], [0, 1, 2, 3, 4]);
        proof {
            assert(valid);
        }
    }
}

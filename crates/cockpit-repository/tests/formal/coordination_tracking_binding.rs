use vstd::prelude::*;

#[path = "../../src/collaboration/coordination_tracking_rule.rs"]
mod rule;

use rule::may_track_bound_composition;

verus! {
    fn admit_tracking_after_bound_supervisor_receipt(
        current_registration: bool,
        running_or_unconfirmed: bool,
        needs_tracking: bool,
    ) -> (allowed: bool)
        ensures
            allowed <==> (current_registration && running_or_unconfirmed && needs_tracking),
            allowed ==> current_registration && running_or_unconfirmed && needs_tracking,
    {
        may_track_bound_composition!(current_registration, running_or_unconfirmed, needs_tracking)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_or_completed_composition_cannot_publish_tracking() {
        let stale = admit_tracking_after_bound_supervisor_receipt(false, true, true);
        let completed = admit_tracking_after_bound_supervisor_receipt(true, false, true);
        proof {
            assert(stale || completed);
        }
    }
}

fn main() {}

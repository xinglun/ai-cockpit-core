use vstd::prelude::*;

#[path = "../../src/final_dimensions_context_rule.rs"]
mod rule;

use rule::final_dimensions_context_drift;

verus! {
    fn final_dimensions_current_context_has_no_drift(
        repository: bool,
        work_item: bool,
        version: bool,
        digest: bool,
    ) -> (drift: (bool, bool, bool, bool))
        ensures
            (!drift.0 && !drift.1 && !drift.2 && !drift.3)
                <==> (repository && work_item && version && digest),
    {
        final_dimensions_context_drift!(repository, work_item, version, digest)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_runtime_digest_cannot_be_current() {
        let drift = final_dimensions_current_context_has_no_drift(true, true, true, false);
        proof {
            assert(!drift.3);
        }
    }
}

fn main() {}

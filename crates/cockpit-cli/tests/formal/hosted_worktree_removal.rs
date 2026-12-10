use vstd::prelude::*;

#[path = "../../src/hosted_worktree_removal_rule.rs"]
mod rule;

use rule::{hosted_removal_route, recorded_snapshot_matches};

verus! {
    fn resume_removal(
        exact_intent: bool,
        registered: bool,
        target_absent: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 == (exact_intent && registered),
            route.1 == (exact_intent && !registered && target_absent),
            !(route.0 && route.1),
            !exact_intent ==> (!route.0 && !route.1),
            (!registered && !target_absent) ==> (!route.0 && !route.1),
    {
        hosted_removal_route!(exact_intent, registered, target_absent)
    }

    fn recorded_snapshot_admits(recorded_absent: bool, recorded_exact: bool) -> (admitted: bool)
        ensures
            admitted == (recorded_absent || recorded_exact),
            (!recorded_absent && !recorded_exact) ==> !admitted,
    {
        recorded_snapshot_matches!(recorded_absent, recorded_exact)
    }

    #[cfg(cockpit_verus_recorded_snapshot_negative)]
    fn changed_recorded_snapshot_must_not_authorize_bound_worktree() {
        let admitted = recorded_snapshot_admits(false, false);
        proof {
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn existing_unregistered_path_must_not_be_considered_removed() {
        let route = resume_removal(true, false, false);
        proof {
            assert(route.1);
        }
    }
}

fn main() {}

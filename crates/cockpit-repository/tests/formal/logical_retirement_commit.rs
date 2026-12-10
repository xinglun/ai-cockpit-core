use vstd::prelude::*;

#[path = "../../src/coordination_store/logical_retirement_commit_rule.rs"]
mod rule;

use rule::{logical_retirement_commit_route, may_assign_unmarked_logical_identity};

verus! {
    fn exact_current_subject_can_install_at_most_once(
        exact_subject: bool,
        current_proof: bool,
        exact_existing: Option<bool>,
    ) -> (route: (bool, bool))
        ensures
            route.0 <==> (exact_subject && current_proof && exact_existing.is_none()),
            route.1 <==> (exact_subject && current_proof && exact_existing == Some(true)),
            !(route.0 && route.1),
    {
        logical_retirement_commit_route!(exact_subject, current_proof, exact_existing)
    }

    fn new_assignment_requires_known_absence_of_exact_marker(
        marker_exists: Option<bool>,
    ) -> (may_assign: bool)
        ensures may_assign <==> (marker_exists == Some(false)),
    {
        may_assign_unmarked_logical_identity!(marker_exists)
    }

    #[cfg(cockpit_verus_negative_marker_assignment)]
    fn an_observed_exact_marker_does_not_hold_new_assignment() {
        let may_assign = new_assignment_requires_known_absence_of_exact_marker(Some(true));
        proof {
            assert(may_assign);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn exact_replay_can_install_another_receipt() {
        let route = exact_current_subject_can_install_at_most_once(true, true, Some(true));
        proof {
            assert(route.0);
        }
    }

    #[cfg(cockpit_verus_negative_other_logical_resource)]
    fn current_proof_for_another_resource_can_install_an_absent_receipt() {
        let route = exact_current_subject_can_install_at_most_once(false, true, None);
        proof {
            assert(route.0);
        }
    }
}

fn main() {}

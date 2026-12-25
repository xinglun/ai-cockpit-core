use vstd::prelude::*;

#[path = "../../src/hosted_worktree_removal_rule.rs"]
mod rule;

use rule::{TargetObservation, hosted_removal_route, recorded_snapshot_matches};

verus! {
    #[verifier::external_type_specification]
    struct TargetObservationSpec(TargetObservation);

    spec fn exact_removal_binding(
        recorded: Option<(&str, &str, &str)>, observed: (&str, &str, &str),
    ) -> bool {
        match recorded {
            Some(binding) => binding.0@ == observed.0@ && binding.1@ == observed.1@
                && binding.2@ == observed.2@,
            None => false,
        }
    }

    spec fn removing(state: Option<&str>) -> bool {
        match state {
            Some(value) => value@ == "removing"@,
            None => false,
        }
    }

    fn resume_removal(
        state: Option<&str>,
        recorded_binding: Option<(&str, &str, &str)>,
        observed_binding: (&str, &str, &str),
        cleanup_exit_code: Option<i32>,
        registered: bool,
        target: TargetObservation,
    ) -> (route: (bool, bool))
        ensures
            route.0 <==> (removing(state) && exact_removal_binding(recorded_binding, observed_binding)
                && cleanup_exit_code == Some(0) && registered),
            route.1 <==> (removing(state) && exact_removal_binding(recorded_binding, observed_binding)
                && cleanup_exit_code == Some(0) && !registered && target is Absent),
            !(route.0 && route.1),
            !removing(state) || !exact_removal_binding(recorded_binding, observed_binding) || cleanup_exit_code != Some(0)
                ==> (!route.0 && !route.1),
            (!registered && target is Present) ==> (!route.0 && !route.1),
    {
        hosted_removal_route!(state, recorded_binding, observed_binding, cleanup_exit_code, 0, registered, target)
    }

    fn recorded_snapshot_admits(recorded: Option<Option<&str>>, observed_head: &str) -> (admitted: bool)
        ensures admitted <==> (match recorded {
            None => true,
            Some(Some(head)) => head@ == observed_head@,
            Some(None) => false,
        }),
    {
        recorded_snapshot_matches!(recorded, observed_head)
    }

    #[cfg(cockpit_verus_recorded_snapshot_negative)]
    fn changed_recorded_snapshot_must_not_authorize_bound_worktree() {
        let admitted = recorded_snapshot_admits(Some(Some("old")), "new");
        proof {
            assert(admitted);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn existing_unregistered_path_must_not_be_considered_removed() {
        let route = resume_removal(Some("removing"), Some(("common", "head", "path")),
            ("common", "head", "path"), Some(0), false, TargetObservation::Present);
        proof {
            assert(route.1);
        }
    }

    fn inexact_state_or_identity_does_not_admit_either_effect(
        state: Option<&str>, recorded: Option<(&str, &str, &str)>, observed: (&str, &str, &str),
        status: Option<i32>, registered: bool, target: TargetObservation,
    )
        requires !removing(state) || !exact_removal_binding(recorded, observed) || status != Some(0),
    {
        let route = resume_removal(state, recorded, observed, status, registered, target);
        assert(!route.0 && !route.1);
    }
}

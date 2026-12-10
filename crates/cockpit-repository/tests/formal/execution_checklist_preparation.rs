use vstd::prelude::*;

#[path = "../../src/execution_checklist_preparation_rule.rs"]
mod rule;

use rule::{gate_preparation_disposition, missing_manifest_unavailable};

verus! {
    enum Reason { ObservationFailed }

    enum GatePreparationDisposition {
        ProjectTrustedChecks(u64),
        NotApplicable,
        ShowAdvisory(Reason),
    }

    fn project(observation: Result<Option<u64>, Reason>) -> (disposition: GatePreparationDisposition)
        ensures
            (disposition is ProjectTrustedChecks) <==> (observation is Ok && observation->Ok_0 is Some),
            (disposition is NotApplicable) <==> (observation is Ok && observation->Ok_0 is None),
            (disposition is ProjectTrustedChecks) ==> disposition->ProjectTrustedChecks_0 == observation->Ok_0->Some_0,
            (disposition is ShowAdvisory) <==> (observation is Err),
    {
        gate_preparation_disposition!(observation)
    }

    fn observe_missing_manifest(core_expected: bool, relevant: bool, explicit: bool)
        -> (observation: Result<Option<u64>, Reason>)
        ensures
            (observation is Err) <==> explicit || (relevant && core_expected),
            (observation is Ok) ==> observation->Ok_0 is None,
    {
        if missing_manifest_unavailable!(explicit, relevant, core_expected) {
            Err(Reason::ObservationFailed)
        } else {
            Ok(None)
        }
    }

    fn reread_recovers_without_treating_failure_as_not_applicable() {
        let failed = project(observe_missing_manifest(true, true, false));
        let unrelated = project(observe_missing_manifest(true, false, false));
        let adopter = project(observe_missing_manifest(false, true, false));
        let restored = project(Ok(Some(17)));
        proof {
            assert(failed is ShowAdvisory);
            assert(unrelated is NotApplicable);
            assert(adopter is NotApplicable);
            assert(restored is ProjectTrustedChecks);
            assert(restored->ProjectTrustedChecks_0 == 17);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn unavailable_manifest_may_project_a_check() {
        let failed = project(observe_missing_manifest(true, true, false));
        proof {
            assert(failed is ProjectTrustedChecks);
        }
    }
}

fn main() {}

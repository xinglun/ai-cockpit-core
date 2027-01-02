use vstd::prelude::*;

#[path = "../../src/execution_checklist_preparation_rule.rs"]
mod rule;

use rule::{
    gate_preparation_disposition, missing_manifest_unavailable,
    missing_manifest_unavailable_from_catalog, preparation_has_relevant_checks,
};

verus! {
    enum Reason { ManifestUnavailable, InvalidManifest, RuntimeRegistryUnavailable, RuntimeRegistryMismatch }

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
            (disposition is ShowAdvisory) ==> disposition->ShowAdvisory_0 == observation->Err_0,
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
            Err(Reason::ManifestUnavailable)
        } else {
            Ok(None)
        }
    }

    fn missing_manifest_from_actual_catalog_shape<T>(
        core_expected: bool, manifest_in_scope: bool,
        help: Option<T>, regression_count: usize,
    ) -> (observation: Result<Option<u64>, Reason>)
        ensures
            (observation is Err) <==> manifest_in_scope
                || ((help.is_some() || regression_count != 0) && core_expected),
            (observation is Err) ==> observation->Err_0 == Reason::ManifestUnavailable,
            (observation is Ok) ==> observation->Ok_0 is None,
    {
        if missing_manifest_unavailable_from_catalog!(
            manifest_in_scope, help, regression_count, core_expected
        ) {
            Err(Reason::ManifestUnavailable)
        } else {
            Ok(None)
        }
    }

    fn catalog_relevance_is_exact<T>(manifest_in_scope: bool, help: Option<T>, regression_count: usize)
        -> (relevant: bool)
        ensures relevant <==> manifest_in_scope || help.is_some() || regression_count != 0,
    {
        preparation_has_relevant_checks!(manifest_in_scope, help, regression_count)
    }

    #[cfg(cockpit_verus_negative_missing_manifest_regression)]
    fn missing_manifest_for_relevant_regression_cannot_be_not_applicable() {
        let observation = missing_manifest_from_actual_catalog_shape(true, false, None::<u64>, 1);
        let disposition = project(observation);
        proof { assert(disposition is NotApplicable); }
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

    fn missing_catalog_projection(
        core_expected: bool, manifest_in_scope: bool, help: Option<u64>,
        regression_count: usize,
    ) -> (answer: GatePreparationDisposition)
        ensures
            !(answer is ProjectTrustedChecks),
            (answer is ShowAdvisory) <==> (manifest_in_scope
                || (core_expected && (help.is_some() || regression_count > 0))),
            (answer is ShowAdvisory) ==> answer->ShowAdvisory_0 == Reason::ManifestUnavailable,
            (answer is NotApplicable) <==> (!manifest_in_scope
                && (!core_expected || (help.is_none() && regression_count == 0))),
    {
        let observation = missing_manifest_from_actual_catalog_shape(
            core_expected, manifest_in_scope, help, regression_count,
        );
        project(observation)
    }

    fn missing_catalog_then_successful_reread(
        core_expected: bool, manifest_in_scope: bool, help: Option<u64>,
        regression_count: usize, restored: u64,
    ) -> (pair: (GatePreparationDisposition, GatePreparationDisposition))
        ensures
            !(pair.0 is ProjectTrustedChecks),
            (pair.0 is ShowAdvisory) <==> (manifest_in_scope
                || (core_expected && (help.is_some() || regression_count > 0))),
            pair.1 is ProjectTrustedChecks,
            (pair.1)->ProjectTrustedChecks_0 == restored,
    {
        let missing = missing_catalog_projection(
            core_expected, manifest_in_scope, help, regression_count,
        );
        (missing, project(Ok(Some(restored))))
    }

    fn core_expectation_fallback(
        observed: Result<bool, ()>, help: Option<u64>, regression_count: usize,
    ) -> (answer: GatePreparationDisposition)
        ensures
            !(answer is ProjectTrustedChecks),
            (answer is ShowAdvisory) <==> (observed != Ok(false)
                && (help.is_some() || regression_count > 0)),
    {
        let expected = match observed { Ok(value) => value, Err(_) => true };
        missing_catalog_projection(expected, false, help, regression_count)
    }

    fn distinct_missing_catalog_inputs_reach_both_nonexecuting_dispositions() {
        let empty = missing_catalog_projection(true, false, None, 0);
        let explicit = missing_catalog_projection(false, true, None, 0);
        let help_only = missing_catalog_projection(true, false, Some(0), 0);
        let adopter = missing_catalog_projection(false, false, Some(1), 1);
        let regression_only = missing_catalog_projection(true, false, None, 1);
        let unknown = core_expectation_fallback(Err(()), None, 1);
        let fallback = missing_catalog_then_successful_reread(true, false, None, 1, 17);
        proof {
            assert(empty is NotApplicable);
            assert(explicit is ShowAdvisory);
            assert(help_only is ShowAdvisory);
            assert(adopter is NotApplicable);
            assert(regression_only is ShowAdvisory);
            assert(unknown is ShowAdvisory);
            assert(fallback.0 is ShowAdvisory);
            assert(fallback.1 is ProjectTrustedChecks);
            assert((fallback.1)->ProjectTrustedChecks_0 == 17);
        }
    }
}

fn main() {}

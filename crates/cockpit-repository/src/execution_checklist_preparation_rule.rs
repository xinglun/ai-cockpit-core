macro_rules! gate_preparation_disposition {
    ($observation:expr) => {
        match $observation {
            Ok(Some(checks)) => GatePreparationDisposition::ProjectTrustedChecks(checks),
            Ok(None) => GatePreparationDisposition::NotApplicable,
            Err(reason) => GatePreparationDisposition::ShowAdvisory(reason),
        }
    };
}

pub(crate) use gate_preparation_disposition;

macro_rules! missing_manifest_unavailable {
    ($explicit:expr, $relevant:expr, $expected:expr) => {
        $explicit || ($relevant && $expected)
    };
}

pub(crate) use missing_manifest_unavailable;

macro_rules! preparation_has_relevant_checks {
    ($manifest_in_scope:expr, $help:expr, $regression_count:expr) => {
        $manifest_in_scope || $help.is_some() || $regression_count != 0
    };
}

pub(crate) use preparation_has_relevant_checks;

macro_rules! missing_manifest_unavailable_from_catalog {
    ($manifest_in_scope:expr, $help:expr, $regression_count:expr, $core_expected:expr) => {
        missing_manifest_unavailable!(
            $manifest_in_scope,
            preparation_has_relevant_checks!($manifest_in_scope, $help, $regression_count),
            $core_expected
        )
    };
}

pub(crate) use missing_manifest_unavailable_from_catalog;

macro_rules! scope_affects_preparation {
    ($may_intersect:expr, $proven_excluded:expr) => {
        $may_intersect && !$proven_excluded
    };
}

pub(crate) use scope_affects_preparation;

macro_rules! scope_membership_may_intersect {
    ($membership:expr) => {
        $membership != Some(false)
    };
}

macro_rules! scope_relation_may_intersect {
    ($relation:expr => $disjoint:path) => {
        !matches!($relation, $disjoint)
    };
}

macro_rules! scope_membership_proves_exclusion {
    ($membership:expr) => {
        $membership == Some(true)
    };
}

macro_rules! scope_witness_exists {
    ($previous:expr, $candidate:expr) => {
        $previous || $candidate
    };
}

pub(crate) use {
    scope_membership_may_intersect, scope_membership_proves_exclusion,
    scope_relation_may_intersect, scope_witness_exists,
};

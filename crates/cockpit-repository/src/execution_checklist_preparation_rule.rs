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

macro_rules! scope_affects_preparation {
    ($may_intersect:expr, $proven_excluded:expr) => {
        $may_intersect && !$proven_excluded
    };
}

pub(crate) use scope_affects_preparation;

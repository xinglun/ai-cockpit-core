macro_rules! required_case_agrees {
    ($required:expr, $declared:expr, $actual:expr) => {
        matches!(
            ($required, $declared, $actual),
            (
                CaseOutcome::Denied,
                CaseOutcome::Denied,
                Some(CaseOutcome::Denied)
            ) | (
                CaseOutcome::ReviewRequired,
                CaseOutcome::ReviewRequired,
                Some(CaseOutcome::ReviewRequired)
            ) | (
                CaseOutcome::Unavailable,
                CaseOutcome::Unavailable,
                Some(CaseOutcome::Unavailable)
            )
        )
    };
}

pub(crate) use required_case_agrees;

macro_rules! configured_publication_case {
    ($publish:expr, $bound:expr, $known:expr, $unavailable:expr) => {
        if $publish && $bound {
            match $known {
                Some(outcome) => outcome,
                None => $unavailable,
            }
        } else {
            $unavailable
        }
    };
}
pub(crate) use configured_publication_case;

macro_rules! targets_reserved_rule_maintenance {
    ($effect:expr, $target:expr, $destination:expr) => {
        $effect || $target || $destination
    };
}
pub(super) use targets_reserved_rule_maintenance;

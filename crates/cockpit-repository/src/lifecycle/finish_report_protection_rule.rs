macro_rules! protect_unjournaled_finish_reports {
    ($journaled:expr, $reports:expr, $exact_projection:expr) => {
        !$journaled && $reports && !$exact_projection
    };
}

pub(crate) use protect_unjournaled_finish_reports;

macro_rules! exact_recovery_projection {
    ($identity:expr, $recoverable:expr, $evidence:expr, $json:expr, $markdown:expr) => {
        $identity && $recoverable && $evidence && $json && $markdown
    };
}

pub(crate) use exact_recovery_projection;

macro_rules! verification_reconciles_projection {
    ($retry:expr, $amended:expr, $rebind:expr, $first_green:expr, $has_projection:expr) => {
        $retry || $amended || $rebind || ($first_green && $has_projection)
    };
}

pub(crate) use verification_reconciles_projection;

macro_rules! protect_finish_reports_after_reopen {
    ($journaled:expr, $reports:expr, $exact_projection:expr, $exact_reopen:expr) => {
        finish_report_protection_rule::protect_unjournaled_finish_reports!(
            $journaled,
            $reports,
            $exact_projection || $exact_reopen
        )
    };
}

pub(crate) use protect_finish_reports_after_reopen;

macro_rules! reconciliation_publishes_projection {
    ($reconciliation_requested:expr, $outcome_present:expr) => {
        $reconciliation_requested && $outcome_present
    };
}

pub(crate) use reconciliation_publishes_projection;

macro_rules! verification_retry_consumption_matches {
    ($legacy_consumption:expr, $projection_matches:expr, $exact_consumption:expr) => {
        $exact_consumption && (!$legacy_consumption || $projection_matches)
    };
}

pub(crate) use verification_retry_consumption_matches;

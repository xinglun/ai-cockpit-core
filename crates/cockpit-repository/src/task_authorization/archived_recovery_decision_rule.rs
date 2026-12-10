macro_rules! archived_decision_binding_is_valid {
    ($supported_schema:expr, $matching_digest:expr, $recorder_present:expr, $reason_present:expr) => {
        $supported_schema && $matching_digest && $recorder_present && $reason_present
    };
}

macro_rules! archived_approval_is_live {
    ($withdrawn:expr) => {
        !$withdrawn
    };
}

macro_rules! archived_withdrawal_is_bound {
    ($no_expiry:expr, $prior_approval_present:expr) => {
        $no_expiry && $prior_approval_present
    };
}

macro_rules! archived_decision_bytes_match {
    ($published:expr, $expected:expr) => {
        $published == $expected
    };
}

pub(super) use {
    archived_approval_is_live, archived_decision_binding_is_valid, archived_decision_bytes_match,
    archived_withdrawal_is_bound,
};

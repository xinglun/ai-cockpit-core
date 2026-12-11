macro_rules! process_cleanup_projection_allowed {
    ($bound_reply_reports_reaped:expr, $execution_matches:expr, $node_matches:expr, $process_matches:expr) => {
        $bound_reply_reports_reaped && $execution_matches && $node_matches && $process_matches
    };
}

pub(super) use process_cleanup_projection_allowed;

macro_rules! process_cleanup_may_contact_owner {
    ($active_record:expr, $current_caller_authorized:expr) => {
        $active_record && $current_caller_authorized
    };
}

pub(super) use process_cleanup_may_contact_owner;

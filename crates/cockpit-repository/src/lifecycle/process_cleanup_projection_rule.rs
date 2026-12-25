macro_rules! process_cleanup_projection_allowed {
    ($bound_reply_reports_reaped:expr, $execution:expr, $expected_execution:expr, $node:expr, $expected_node:expr, $process:expr, $expected_process:expr) => {
        $bound_reply_reports_reaped
            && $execution == Some($expected_execution)
            && $node == Some($expected_node)
            && $process == Some($expected_process)
    };
}

pub(super) use process_cleanup_projection_allowed;

macro_rules! process_cleanup_may_contact_owner {
    ($active_record:expr, $current_caller_authorized:expr) => {
        $active_record && $current_caller_authorized
    };
}

pub(super) use process_cleanup_may_contact_owner;

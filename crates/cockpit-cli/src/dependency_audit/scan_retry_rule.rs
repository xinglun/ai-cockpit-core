macro_rules! may_retry_complete_empty_scan {
    ($initial:expr, $proven_success:expr, $empty:expr, $same_binding:expr, $within_deadline:expr) => {
        $initial && $proven_success && $empty && $same_binding && $within_deadline
    };
}

pub(super) use may_retry_complete_empty_scan;

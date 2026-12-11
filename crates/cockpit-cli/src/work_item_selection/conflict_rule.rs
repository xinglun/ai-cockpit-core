macro_rules! explain_parallel_pr_conflict {
    ($is_current_failed_pr:expr, $distinct_active_bindings:expr) => {
        $is_current_failed_pr && $distinct_active_bindings >= 2
    };
}
pub(super) use explain_parallel_pr_conflict;

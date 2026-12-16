macro_rules! pipe_deadline_allows_completion {
    ($root_exit:expr, $earlier_failure:expr, $drained:expr, $both_eofs_timely:expr) => {
        $root_exit && !$earlier_failure && $drained && $both_eofs_timely
    };
}

pub(crate) use pipe_deadline_allows_completion;

macro_rules! pipe_deadline_allows_completion {
    ($root_exit:expr, $earlier_failure:expr, $drained:expr, $both_eofs_timely:expr) => {
        $root_exit && !$earlier_failure && $drained && $both_eofs_timely
    };
}

pub(crate) use pipe_deadline_allows_completion;

macro_rules! both_stream_eofs_by_deadline {
    ($stdout:expr, $stderr:expr, $deadline:expr) => {
        match ($stdout, $stderr) {
            (Some(stdout), Some(stderr)) => stdout <= $deadline && stderr <= $deadline,
            _ => false,
        }
    };
}

pub(crate) use both_stream_eofs_by_deadline;

macro_rules! outcome_host_io_step {
    ($now:expr, $deadline:expr, $exit:expr, $stdout:expr, $stderr:expr) => {
        if $now >= $deadline {
            OutcomeHostIoStep::Expired
        } else {
            match ($exit, $stdout, $stderr) {
                (Some(status), PipeCompletion::Eof, PipeCompletion::Eof) => {
                    OutcomeHostIoStep::Complete(status)
                }
                _ => OutcomeHostIoStep::Continue,
            }
        }
    };
}

macro_rules! outcome_pipe_completion_after_read {
    ($state:expr, $observed_count:expr) => {
        match ($state, $observed_count) {
            (PipeCompletion::Eof, _) | (_, Some(0)) => PipeCompletion::Eof,
            _ => PipeCompletion::Reading,
        }
    };
}

macro_rules! outcome_capture_increment {
    ($captured:expr, $limit:expr, $count:expr, $policy:expr) => {{
        let captured = $captured;
        let limit = $limit;
        let count = $count;
        if captured > limit {
            None
        } else {
            let remaining = limit - captured;
            if count > remaining && matches!($policy, CaptureLimitPolicy::Reject) {
                None
            } else {
                Some(if count > remaining { remaining } else { count })
            }
        }
    }};
}

pub(super) use {
    outcome_capture_increment, outcome_host_io_step, outcome_pipe_completion_after_read,
};

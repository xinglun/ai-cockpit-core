macro_rules! outcome_host_io_step {
    ($expired:expr, $exit_observed:expr, $stdout_complete:expr, $stderr_complete:expr) => {
        if $expired {
            OutcomeHostIoStep::Expired
        } else if $exit_observed && $stdout_complete && $stderr_complete {
            OutcomeHostIoStep::Complete
        } else {
            OutcomeHostIoStep::Continue
        }
    };
}

pub(super) use outcome_host_io_step;

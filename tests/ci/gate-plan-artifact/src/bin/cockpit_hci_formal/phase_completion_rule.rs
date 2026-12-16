macro_rules! phase_has_complete_evidence {
    ($stdout_closed:expr, $stderr_closed:expr, $within_deadline:expr, $terminal:expr) => {
        $stdout_closed && $stderr_closed && $within_deadline && $terminal
    };
}

pub(super) use phase_has_complete_evidence;

macro_rules! phase_has_open_pipe {
    ($stdout_closed:expr, $stderr_closed:expr) => {
        !$stdout_closed || !$stderr_closed
    };
}

pub(super) use phase_has_open_pipe;

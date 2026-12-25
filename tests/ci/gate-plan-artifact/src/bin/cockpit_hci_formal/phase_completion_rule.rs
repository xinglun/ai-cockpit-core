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

macro_rules! exact_terminal_status {
    ($stdout_closed:expr, $stderr_closed:expr, $within_deadline:expr, $status:expr) => {{
        let status = $status;
        if phase_has_complete_evidence!(
            $stdout_closed,
            $stderr_closed,
            $within_deadline,
            status.is_some()
        ) {
            status
        } else {
            None
        }
    }};
}

pub(super) use exact_terminal_status;

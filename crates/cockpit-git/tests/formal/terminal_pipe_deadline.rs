use vstd::prelude::*;

#[path = "../../src/bounded_process/terminal_pipe_deadline_rule.rs"]
mod rule;

use rule::{both_stream_eofs_by_deadline, pipe_deadline_allows_completion};

verus! {
    fn acceptance_requires_every_terminal_fact(
        root_exit_observed: bool,
        earlier_failure: bool,
        queue_drained: bool,
        stdout_eof: Option<u64>,
        stderr_eof: Option<u64>,
        deadline: u64,
    ) -> (accepted: bool)
        ensures accepted <==> (
            root_exit_observed && !earlier_failure && queue_drained
                && stdout_eof.is_some() && stderr_eof.is_some()
                && stdout_eof->0 <= deadline && stderr_eof->0 <= deadline
        ),
    {
        pipe_deadline_allows_completion!(
            root_exit_observed,
            earlier_failure,
            queue_drained,
            both_stream_eofs_by_deadline!(stdout_eof, stderr_eof, deadline)
        )
    }

    fn both_terminal_eofs_at_deadline_are_timely() {
        let accepted = acceptance_requires_every_terminal_fact(true, false, true, Some(1), Some(1), 1);
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative_missing_stdout_eof)]
    fn a_missing_stdout_eof_can_succeed_after_disconnect() {
        let accepted = acceptance_requires_every_terminal_fact(true, false, true, None, Some(1), 1);
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative_missing_stderr_eof)]
    fn a_missing_stderr_eof_can_succeed_after_disconnect() {
        let accepted = acceptance_requires_every_terminal_fact(true, false, true, Some(1), None, 1);
        assert(accepted);
    }

    #[cfg(cockpit_verus_negative)]
    fn late_or_missing_stream_can_succeed_after_disconnect() {
        let late_stdout = acceptance_requires_every_terminal_fact(true, false, true, Some(2), Some(1), 1);
        let late_stderr = acceptance_requires_every_terminal_fact(true, false, true, Some(1), Some(2), 1);
        proof { assert(late_stdout || late_stderr); }
    }
}

fn main() {}

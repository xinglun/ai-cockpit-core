use vstd::prelude::*;

#[path = "../../src/bounded_process/terminal_pipe_deadline_rule.rs"]
mod rule;

use rule::pipe_deadline_allows_completion;

verus! {
    fn acceptance_requires_every_terminal_fact(
        root_exit_observed: bool,
        earlier_failure: bool,
        queue_drained: bool,
        stdout_eof_timely: bool,
        stderr_eof_timely: bool,
    ) -> (accepted: bool)
        ensures accepted <==> (
            root_exit_observed && !earlier_failure && queue_drained
                && stdout_eof_timely && stderr_eof_timely
        ),
    {
        pipe_deadline_allows_completion!(
            root_exit_observed,
            earlier_failure,
            queue_drained,
            stdout_eof_timely && stderr_eof_timely
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn late_or_missing_stream_can_succeed_after_disconnect() {
        let late_stdout = acceptance_requires_every_terminal_fact(true, false, true, false, true);
        let late_stderr = acceptance_requires_every_terminal_fact(true, false, true, true, false);
        proof { assert(late_stdout || late_stderr); }
    }
}

fn main() {}

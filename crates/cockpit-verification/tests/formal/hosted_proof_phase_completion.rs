use vstd::prelude::*;

#[path = "../../../../tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/phase_completion_rule.rs"]
mod rule;

use rule::{exact_terminal_status, phase_has_complete_evidence, phase_has_open_pipe};

verus! {
    fn complete_phase_requires_timely_closed_terminal_observation(
        stdout_closed: bool,
        stderr_closed: bool,
        within_deadline: bool,
        terminal: bool,
    ) -> (complete: bool)
        ensures complete <==> (stdout_closed && stderr_closed && within_deadline && terminal),
    {
        let waits_for_pipe = phase_has_open_pipe!(stdout_closed, stderr_closed);
        let complete = phase_has_complete_evidence!(stdout_closed, stderr_closed, within_deadline, terminal);
        proof {
            assert(waits_for_pipe <==> !(stdout_closed && stderr_closed));
            assert(waits_for_pipe ==> !complete);
        }
        complete
    }

    fn complete_phase_preserves_the_exact_terminal_status<T>(
        stdout_closed: bool,
        stderr_closed: bool,
        within_deadline: bool,
        status: Option<T>,
    ) -> (complete: Option<T>)
        ensures
            stdout_closed && stderr_closed && within_deadline ==> complete == status,
            !stdout_closed || !stderr_closed || !within_deadline ==> complete.is_none(),
            complete.is_some() <==> stdout_closed && stderr_closed && within_deadline && status.is_some(),
    {
        exact_terminal_status!(stdout_closed, stderr_closed, within_deadline, status)
    }

    #[cfg(cockpit_verus_negative_phase_status)]
    fn completion_cannot_substitute_another_exit_status() {
        let status = complete_phase_preserves_the_exact_terminal_status(true, true, true, Some(7i32));
        proof { assert(status == Some(0)); }
    }

    #[cfg(cockpit_verus_negative)]
    fn late_success_cannot_produce_complete_phase_evidence() {
        let complete = complete_phase_requires_timely_closed_terminal_observation(true, true, false, true);
        proof {
            assert(complete);
        }
    }
}

fn main() {}

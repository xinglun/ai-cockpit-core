use vstd::prelude::*;

#[path = "../../src/outcome_host_io_rule.rs"]
mod rule;
use rule::{outcome_host_io_step, outcome_pipe_completion_after_read, outcome_capture_increment};

verus! {
    enum TerminalExit {
        Exited(i32),
        Signalled(i32),
        Other,
    }

    enum PipeCompletion {
        Reading,
        Eof,
    }

    enum OutcomeHostIoStep {
        Expired,
        Complete(TerminalExit),
        Continue,
    }

    fn accept_only_naturally_completed_output(
        now: u64,
        deadline: u64,
        exit: Option<TerminalExit>,
        stdout: PipeCompletion,
        stderr: PipeCompletion,
    ) -> (step: OutcomeHostIoStep)
        ensures
            step is Expired <==> now >= deadline,
            step is Complete <==> now < deadline && exit.is_some() && stdout is Eof && stderr is Eof,
            step is Complete ==> exit == Some(step->Complete_0),
            step is Continue <==> now < deadline && !(exit.is_some() && stdout is Eof && stderr is Eof),
    {
        outcome_host_io_step!(now, deadline, exit, stdout, stderr)
    }

    fn only_observed_eof_or_prior_eof_completes_a_pipe(
        state: PipeCompletion, observed_count: Option<usize>,
    ) -> (completion: PipeCompletion)
        ensures
            completion is Eof <==> state is Eof || observed_count == Some(0usize),
            completion is Reading <==> state is Reading && observed_count != Some(0usize),
    {
        outcome_pipe_completion_after_read!(state, observed_count)
    }

    enum CaptureLimitPolicy {
        Reject,
        Truncate,
    }

    fn bounded_capture_bytes_never_exceed_the_remaining_budget(
        captured: usize, limit: usize, count: usize, policy: CaptureLimitPolicy,
    ) -> (increment: Option<usize>)
        ensures
            increment.is_none() <==> captured > limit || (policy is Reject && captured as int + count as int > limit as int),
            increment.is_some() ==> increment.unwrap() <= count && captured as int + increment.unwrap() as int <= limit as int,
            increment.is_some() ==> increment.unwrap() == if captured as int + count as int > limit as int {
                (limit - captured) as usize
            } else { count },
    {
        outcome_capture_increment!(captured, limit, count, policy)
    }

    #[cfg(cockpit_verus_negative)]
    fn incomplete_output_cannot_confirm_delivery() {
        let step = accept_only_naturally_completed_output(
            1, 2, Some(TerminalExit::Exited(0)), PipeCompletion::Reading, PipeCompletion::Eof
        );
        proof { assert(step is Complete); }
    }
}

fn main() {}

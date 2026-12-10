use vstd::prelude::*;

#[path = "../../src/outcome_host_io_rule.rs"]
mod rule;

use rule::outcome_host_io_step;

verus! {
    enum OutcomeHostIoStep {
        Expired,
        Complete,
        Continue,
    }

    fn accept_only_naturally_completed_output(
        expired: bool,
        exit_observed: bool,
        stdout_complete: bool,
        stderr_complete: bool,
    ) -> (step: OutcomeHostIoStep)
        ensures
            step is Expired <==> expired,
            step is Complete <==> !expired && exit_observed && stdout_complete && stderr_complete,
            step is Continue <==> !expired && !(exit_observed && stdout_complete && stderr_complete),
    {
        outcome_host_io_step!(expired, exit_observed, stdout_complete, stderr_complete)
    }

    #[cfg(cockpit_verus_negative)]
    fn incomplete_output_cannot_confirm_delivery() {
        let step = accept_only_naturally_completed_output(false, true, false, true);
        proof {
            assert(step is Complete);
        }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../src/outcome_dispatch_journal_rule.rs"]
mod rule;

use rule::outcome_dispatch_step;

verus! {
    enum DispatchStep {
        Complete,
        ObservePending,
        StartNext,
    }

    fn dispatch_only_a_fresh_unattempted_segment(
        complete: bool,
        pending: bool,
        start_allowed: bool,
    ) -> (step: DispatchStep)
        ensures
            matches!(step, DispatchStep::StartNext) <==> (!complete && !pending && start_allowed),
            matches!(step, DispatchStep::ObservePending) <==> (!complete && (pending || !start_allowed)),
            matches!(step, DispatchStep::Complete) <==> complete,
    {
        outcome_dispatch_step!(complete, pending, start_allowed)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_pending_external_effect_may_be_resent() {
        let step = dispatch_only_a_fresh_unattempted_segment(false, true, true);
        proof {
            assert(matches!(step, DispatchStep::StartNext));
        }
    }
}

fn main() {}

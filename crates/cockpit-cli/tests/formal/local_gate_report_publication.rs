use vstd::prelude::*;

#[path = "../../src/local_repository_gates/report_publication/report_publication_rule.rs"]
mod rule;

use rule::classify_report_publication;

verus! {
    enum PublicationState {
        Complete,
        NotStarted,
        Unknown,
    }

    fn a_launched_writer_without_success_is_unknown(launched: bool, success: bool) -> (state: PublicationState)
        ensures
            matches!(state, PublicationState::Complete) <==> (launched && success),
            matches!(state, PublicationState::NotStarted) <==> !launched,
            matches!(state, PublicationState::Unknown) <==> (launched && !success),
    {
        classify_report_publication!(launched, success)
    }

    #[cfg(cockpit_verus_negative)]
    fn response_loss_cannot_become_a_not_started_report() {
        let state = a_launched_writer_without_success_is_unknown(true, false);
        proof { assert(matches!(state, PublicationState::NotStarted)); }
    }
}

fn main() {}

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

    enum DirectProbeChild {
        NotSpawned,
        Reaped,
        Unknown,
    }

    fn writer_exit_success(code: Option<i32>) -> (success: bool)
        ensures success <==> code == Some(0),
    { code == Some(0) }

    fn a_launched_writer_without_success_is_unknown(
        observation: Result<Option<i32>, DirectProbeChild>,
    ) -> (state: PublicationState)
        ensures
            matches!(state, PublicationState::Complete) <==> observation == Ok(Some(0)),
            matches!(state, PublicationState::NotStarted) <==> observation == Err(DirectProbeChild::NotSpawned),
            matches!(state, PublicationState::Unknown) <==> observation != Err(DirectProbeChild::NotSpawned)
                && observation != Ok(Some(0)),
    {
        classify_report_publication!(observation, DirectProbeChild::NotSpawned, writer_exit_success)
    }

    #[cfg(cockpit_verus_negative)]
    fn response_loss_cannot_become_a_not_started_report() {
        let state = a_launched_writer_without_success_is_unknown(Err(DirectProbeChild::Unknown));
        proof { assert(matches!(state, PublicationState::NotStarted)); }
    }
}

fn main() {}

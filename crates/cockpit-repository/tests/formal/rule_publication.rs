use vstd::prelude::*;

#[path = "../../src/governance/rule_publication/rule.rs"]
mod rule;
use rule::{attempt_route, same_review_receipt};

verus! {
    enum AttemptClaim { NewlyRecorded, AlreadyRecorded, Unverifiable }
    enum AttemptRoute { CommitOnce, ObserveExisting, AwaitEvidence }

    fn route_recorded_attempt(claim: AttemptClaim) -> (route: AttemptRoute)
        ensures
            route is CommitOnce <==> claim is NewlyRecorded,
            route is ObserveExisting <==> claim is AlreadyRecorded,
            route is AwaitEvidence <==> claim is Unverifiable,
    {
        attempt_route!(claim)
    }

    fn a_wrong_review_receipt_cannot_prepare_a_write(receipt_matches: bool) -> (review_usable: bool)
        ensures review_usable <==> receipt_matches,
    {
        same_review_receipt!(receipt_matches)
    }

    #[cfg(cockpit_verus_negative)]
    fn an_existing_attempt_cannot_start_over_after_a_lost_reply() {
        let selected = route_recorded_attempt(AttemptClaim::AlreadyRecorded);
        proof { assert(selected is CommitOnce); }
    }
}

fn main() {}

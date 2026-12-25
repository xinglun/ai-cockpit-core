use vstd::prelude::*;

#[path = "../../src/task_authorization/batch_termination_rule.rs"]
mod rule;

use rule::batch_termination_route;

verus! {
    fn classify_batch_termination(prior: Option<u64>, same_decision: bool, same_reason: bool)
        -> (result: (bool, Option<u64>, bool))
        ensures
            result.0 == prior.is_none(),
            result.1 == (if same_decision && same_reason { prior } else { None }),
            result.2 == (prior.is_some() && !(same_decision && same_reason)),
    {
        let (append, replay) = batch_termination_route!(prior, _original => same_decision, same_reason);
        (append, replay, !append && replay.is_none())
    }

    fn recorded_termination_cannot_append_twice() {
        let empty = classify_batch_termination(None, false, false);
        let duplicate = classify_batch_termination(Some(13), true, true);
        let different_decision = classify_batch_termination(Some(13), false, true);
        let different_reason = classify_batch_termination(Some(13), true, false);
        proof {
            assert(empty.0 && !duplicate.0 && duplicate.1 == Some(13));
            assert(different_decision.2 && different_reason.2);
        }
    }

    proof fn typed_termination_replays_only_exact_action_and_reason(
        prior: Option<(Option<u8>, u64)>, action: u8, reason: u64,
    )
        ensures
            batch_termination_route!(
                prior, existing => existing.0 => Some(action), existing.1 => reason
            ) == match prior {
                None => (true, None),
                Some(existing) if existing.0 == Some(action) && existing.1 == reason => (false, Some(existing)),
                Some(_) => (false, None),
            },
    {}

    #[cfg(cockpit_verus_negative)]
    fn a_different_reason_cannot_replay() {
        let changed = classify_batch_termination(Some(13), true, false);
        proof {
            assert(changed.1 == Some(13));
        }
    }
}

fn main() {}

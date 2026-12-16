use vstd::prelude::*;

#[path = "../../../../tests/ci/local-cache-closeout/lease_rule.rs"]
mod rule;

use rule::{age_candidate, retire_lease, return_lease, reuse_lease};

verus! {
    #[derive(Copy, Clone)]
    enum State { Incomplete, Returned, Retired(u64) }

    fn cache_lease_transition_requires_confirmed_evidence(
        state: State, observed_code: Option<u8>, confirmed: bool, at: u64, cutoff: u64,
    ) -> (out: (Option<State>, Option<(State, u8)>, Option<State>, bool))
        ensures
            out.0 == if state is Returned { Some(State::Incomplete) } else { None },
            out.1 == if state is Incomplete && observed_code is Some { Some((State::Returned, observed_code.unwrap())) } else { None },
            out.2 == if state is Returned && confirmed { Some(State::Retired(at)) } else { None },
            out.3 == match state { State::Retired(t) => t <= cutoff, _ => false },
    {
        (
            reuse_lease!(state),
            return_lease!(state, observed_code),
            retire_lease!(state, confirmed, at),
            age_candidate!(state, cutoff),
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn unconfirmed_or_incomplete_cache_can_be_returned_reused_retired_or_cleaned() {
        let incomplete = cache_lease_transition_requires_confirmed_evidence(
            State::Incomplete, None, true, 0, 1,
        );
        let unconfirmed = cache_lease_transition_requires_confirmed_evidence(
            State::Returned, None, false, 0, 1,
        );
        let bypass = incomplete.0.is_some() || incomplete.1.is_some() || incomplete.2.is_some()
            || incomplete.3 || unconfirmed.2.is_some() || unconfirmed.3;
        proof { assert(bypass); }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../../../tests/ci/local-cache-closeout/lease_rule.rs"]
mod rule;

use rule::{age_candidate, exact_owned_target, observed_wrapper_exit_code, private_owned_lease_metadata,
    private_owned_metadata, retire_lease, return_lease, reuse_lease};

verus! {
    #[derive(Copy, Clone)]
    enum State { Incomplete, Returned, Retired(u64) }

    spec fn token_equal(left: &str, right: &str) -> bool { left@ == right@ }

    proof fn cache_lease_transition_requires_confirmed_evidence(
        state: State, observed_code: Option<i32>, confirmation: &str, at: u64, cutoff: u64,
    ) -> (out: (Option<State>, Option<(State, u8)>, Option<State>, bool))
        ensures
            out.0 == if state is Returned { Some(State::Incomplete) } else { None },
            out.1 == match observed_code {
                Some(code) => if state is Incomplete && 0 <= code <= 255 {
                    Some((State::Returned, code as u8))
                } else { None },
                None => None,
            },
            out.2 == if state is Returned && confirmation@ == "--cleanup-confirmed"@ { Some(State::Retired(at)) } else { None },
            out.3 == match state { State::Retired(t) => t <= cutoff, _ => false },
    {
        (
            reuse_lease!(state),
            return_lease!(state, observed_wrapper_exit_code!(observed_code)),
            retire_lease!(state, confirmation, at, token_equal),
            age_candidate!(state, cutoff),
        )
    }

    fn owned_cache_target_identity_is_exact(
        recorded_dev: u64, recorded_ino: u64, observed_dev: u64, observed_ino: u64, root_dev: u64,
    ) -> (allowed: bool)
        ensures allowed <==> recorded_dev == observed_dev && recorded_ino == observed_ino
            && observed_dev == root_dev,
    {
        exact_owned_target!(recorded_dev, recorded_ino, observed_dev, observed_ino, root_dev)
    }

    fn private_lease_requires_exact_owner_permissions_and_single_link(
        kind: bool, owner: u32, current_owner: u32, mode: u32, links: u64,
    ) -> (allowed: bool)
        ensures allowed <==> kind && owner == current_owner && mode & 0o077u32 == 0 && links == 1,
    {
        private_owned_lease_metadata!(kind, owner, current_owner, mode, links)
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unconfirmed_or_incomplete_cache_can_be_returned_reused_retired_or_cleaned() {
        let incomplete = cache_lease_transition_requires_confirmed_evidence(
            State::Incomplete, None, "--cleanup-confirmed", 0, 1,
        );
        let unconfirmed = cache_lease_transition_requires_confirmed_evidence(
            State::Returned, None, "--not-confirmed", 0, 1,
        );
        let bypass = incomplete.0.is_some() || incomplete.1.is_some() || incomplete.2.is_some()
            || incomplete.3 || unconfirmed.2.is_some() || unconfirmed.3;
        assert(bypass);
    }
}

fn main() {}

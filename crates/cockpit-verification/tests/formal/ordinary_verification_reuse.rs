use vstd::prelude::*;

#[path = "../../../cockpit-mcp/src/detected_verification_policy_rule.rs"]
mod request_rule;

#[path = "../../src/execution/fresh_reuse_receipt_rule.rs"]
mod observation_rule;

use observation_rule::{exact_fresh_reuse_inputs, fresh_reuse_receipt_observation_admissible};
use request_rule::{detected_request_policy, detected_requests_profile_reuse};

verus! {
    fn explicit_mcp_request_never_enters_the_profile_reuse_route(explicit: bool) -> (selected: bool)
        ensures selected <==> !explicit,
    {
        detected_requests_profile_reuse!(explicit)
    }

    spec fn clean_terminal_observation<T>(observation: Option<(bool,bool,bool,bool,Option<T>)>) -> bool {
        match observation {
            Some((spawned, passed, truncated, timed_out, cleanup_uncertainty)) =>
                spawned && passed && !truncated && !timed_out && cleanup_uncertainty.is_none(),
            None => false,
        }
    }

    fn fresh_reuse_receipt_observation_is_conservative<T>(
        reused: bool, reusable: bool, macos: bool,
        observation: Option<(bool,bool,bool,bool,Option<T>)>,
    ) -> (admissible: bool)
        ensures admissible <==> (!reused && reusable && !macos && clean_terminal_observation(observation)),
    {
        fresh_reuse_receipt_observation_admissible!(reused, reusable, macos, observation)
    }

    enum RepositoryVerificationPolicy {
        ProfileAuthorized,
        NeverReuse,
    }

    fn explicit_command_option_selects_never_reuse<T>(
        explicit: Option<T>,
    ) -> (policy: RepositoryVerificationPolicy)
        ensures (policy is NeverReuse) <==> explicit.is_some(),
    {
        detected_request_policy!(
            explicit, RepositoryVerificationPolicy::ProfileAuthorized, RepositoryVerificationPolicy::NeverReuse
        )
    }

    fn fresh_reuse_requires_exact_candidate_and_digest<T, C, D>(
        reused: bool, reusable: bool, macos: bool,
        observation: Option<(bool,bool,bool,bool,Option<T>)>,
        candidate: Option<C>, digest: Option<D>,
    ) -> (inputs: Option<(C, D)>)
        ensures inputs == if !reused && reusable && !macos && clean_terminal_observation(observation) {
            match (candidate, digest) {
                (Some(candidate), Some(digest)) => Some((candidate, digest)),
                _ => None,
            }
        } else { None },
    {
        exact_fresh_reuse_inputs!(reused, reusable, macos, observation, candidate, digest)
    }

    #[cfg(cockpit_verus_negative_reuse_digest)]
    fn missing_output_digest_cannot_mint_fresh_receipt_inputs() {
        let inputs = fresh_reuse_requires_exact_candidate_and_digest(
            false, true, false, Some((true,true,false,false,None::<u64>)), Some(1u64), None::<u64>,
        );
        proof { assert(inputs.is_some()); }
    }

    #[cfg(cockpit_verus_negative_inconsistent_reuse_observation)]
    fn uncertain_or_missing_execution_cannot_mint_fresh_receipt() {
        let uncertain = fresh_reuse_receipt_observation_is_conservative(
            false, true, false, Some((true,true,false,false,Some(1u64))),
        );
        let unspawned = fresh_reuse_receipt_observation_is_conservative(
            false, true, false, Some((false,true,false,false,None::<u64>)),
        );
        let timed_out = fresh_reuse_receipt_observation_is_conservative(
            false, true, false, Some((true,true,false,true,None::<u64>)),
        );
        let absent = fresh_reuse_receipt_observation_is_conservative(
            false, true, false, None::<(bool,bool,bool,bool,Option<u64>)>,
        );
        proof { assert(uncertain || unspawned || timed_out || absent); }
    }

    #[cfg(cockpit_verus_negative)]
    fn successful_macos_execution_cannot_mint_a_fresh_reuse_receipt() {
        let admissible = fresh_reuse_receipt_observation_is_conservative(false, true, true, Some((true,true,false,false,None::<u64>)));
        proof {
            assert(admissible);
        }
    }
}

fn main() {}

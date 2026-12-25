use vstd::prelude::*;

#[path = "../../src/material_candidate_binding_rule.rs"]
mod rule;

use rule::{advanced_candidate_custody_matches, may_replay_published_candidate};

verus! {
    fn published_replay(
        checkpoint_matches: bool,
        custody_matches: bool,
        published_candidate_matches: bool,
    ) -> (replay: bool)
        ensures
            replay <==> ((checkpoint_matches || custody_matches) && published_candidate_matches),
            !published_candidate_matches ==> !replay,
            (!checkpoint_matches && !custody_matches) ==> !replay,
    {
        may_replay_published_candidate!(
            checkpoint_matches,
            custody_matches,
            published_candidate_matches
        )
    }

    fn actual_advanced_custody_replay_binds_checkpoint_state_times_contract_and_receipt(
        state: Option<u128>, checkpointed: u128, finish_ready: u128, count: u64, expected_count: u64,
        checkpoint_at: u128, custody_at: u128, contract: u128, expected_contract: u128,
        prior_custody: Option<u128>, observed_custody: Option<u128>, current_checkpoint: bool, published: bool,
    ) -> (admitted: (bool, bool))
        ensures
            admitted.0 <==> ((state == Some(checkpointed) || state == Some(finish_ready)) && count == expected_count
                && checkpoint_at == custody_at && contract == expected_contract
                && prior_custody.is_some() && observed_custody == prior_custody),
            admitted.1 <==> ((current_checkpoint || admitted.0) && published),
    {
        let advanced = advanced_candidate_custody_matches!(state, checkpointed, finish_ready, count, expected_count,
            checkpoint_at, custody_at, contract, expected_contract, prior_custody, observed_custody);
        (advanced, may_replay_published_candidate!(current_checkpoint, advanced, published))
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_published_candidate_must_not_replay() {
        let replay = published_replay(true, true, false);
        proof {
            assert(replay);
        }
    }
}

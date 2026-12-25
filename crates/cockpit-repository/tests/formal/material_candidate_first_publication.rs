use vstd::prelude::*;

#[path = "../../src/material_candidate_first_publication_rule.rs"]
mod rule;

use rule::{candidate_checkpoint_matches, exact_native_candidate_custody_observation, may_begin_first_candidate_publication, may_persist_first_candidate_receipt};

verus! {
    enum CandidateState {
        NotReady,
        ImplementationActive,
        Checkpointed,
        FinishReady,
    }

    spec fn exact_candidate_value<T>(left: &T, right: &T) -> bool {
        *left == *right
    }

    proof fn begin_first_publication<P, R>(
        prior: Option<&R>, state: Option<CandidateState>, digest: Option<&Seq<u8>>,
        expected_digest: &Seq<u8>, plan: &P, expected_plan: &P,
    ) -> (admitted: bool)
        ensures
            admitted == (prior.is_none() && state == Some(CandidateState::Checkpointed)
                && digest == Some(expected_digest) && *plan == *expected_plan),
    {
        may_begin_first_candidate_publication!(
            prior, state, CandidateState::Checkpointed, digest, expected_digest,
            plan, expected_plan, exact_candidate_value
        )
    }

    proof fn persist_first_receipt<P, R, C>(
        prior: Option<&R>, state: Option<CandidateState>, digest: Option<&Seq<u8>>,
        expected_digest: &Seq<u8>, plan: &P, expected_plan: &P,
        native_checkpoint: Option<&C>, native_custody: Option<&Seq<u8>>,
    ) -> (admitted: bool)
        ensures
            admitted == (prior.is_none() && state == Some(CandidateState::Checkpointed)
                && digest == Some(expected_digest) && *plan == *expected_plan
                && (native_checkpoint.is_none() || native_custody.is_some())),
            admitted ==> prior.is_none() && state == Some(CandidateState::Checkpointed)
                && digest == Some(expected_digest) && *plan == *expected_plan,
            admitted && native_checkpoint.is_some() ==> native_custody.is_some(),
    {
        may_persist_first_candidate_receipt!(
            prior, state, CandidateState::Checkpointed, digest, expected_digest,
            plan, expected_plan, native_checkpoint, native_custody, exact_candidate_value
        )
    }

    proof fn candidate_publication_binds_actual_checkpoint_plan_and_optional_custody<P, R, C>(
        prior: Option<&R>, state: Option<CandidateState>, digest: Option<&Seq<u8>>,
        expected_digest: &Seq<u8>, plan: &P, expected_plan: &P,
        native_checkpoint: Option<&C>, custody: Option<&Seq<u8>>,
    ) -> (admitted: (bool, bool))
        ensures
            admitted.0 <==> (prior.is_none() && state == Some(CandidateState::Checkpointed)
                && digest == Some(expected_digest) && *plan == *expected_plan),
            admitted.1 <==> admitted.0 && (native_checkpoint.is_none() || custody.is_some()),
            admitted.1 ==> admitted.0,
    {
        (begin_first_publication(prior, state, digest, expected_digest, plan, expected_plan),
         persist_first_receipt(prior, state, digest, expected_digest, plan, expected_plan, native_checkpoint, custody))
    }

    proof fn native_candidate_custody_requires_exact_runtime_and_three_physical_identities<R>(
        stored_runtime: &R, current_runtime: &R,
        worktree: Option<(u64, u64)>, expected_worktree: (u64, u64),
        git: Option<(u64, u64)>, expected_git: (u64, u64),
        common: Option<(u64, u64)>, expected_common: (u64, u64),
        opened_git: (u64, u64),
    ) -> (bound: bool)
        ensures
            bound <==> (*stored_runtime == *current_runtime && worktree == Some(expected_worktree)
                && git == Some(expected_git) && common == Some(expected_common) && opened_git == expected_git),
    {
        exact_native_candidate_custody_observation!(
            stored_runtime, current_runtime, worktree, expected_worktree, git, expected_git,
            common, expected_common, opened_git, exact_candidate_value
        )
    }

    #[cfg(cockpit_verus_negative)]
    proof fn wrong_custody_must_not_publish_first_receipt() {
        let runtime = seq![1u8];
        let checkpoint = seq![2u8];
        let plan = seq![3u8];
        let matched = native_candidate_custody_requires_exact_runtime_and_three_physical_identities(
            &runtime, &runtime, Some((5u64,9u64)), (5u64,8u64), Some((5u64,10u64)), (5u64,10u64),
            Some((5u64,11u64)), (5u64,11u64), (5u64,10u64),
        );
        let custody = seq![4u8];
        let observed_custody = if matched { Some(&custody) } else { None };
        let admitted = persist_first_receipt::<Seq<u8>, (), Seq<u8>>(
            None, Some(CandidateState::Checkpointed), Some(&checkpoint), &checkpoint,
            &plan, &plan, Some(&checkpoint), observed_custody,
        );
        assert(admitted);
    }
}

fn main() {}

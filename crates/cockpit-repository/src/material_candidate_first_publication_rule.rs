macro_rules! candidate_checkpoint_matches {
    ($state:expr, $expected_state:expr, $digest:expr, $expected_digest:expr, $equal:expr) => {
        ($equal)(&$state, &Some($expected_state))
            && match $digest {
                Some(observed) => ($equal)(observed, $expected_digest),
                None => false,
            }
    };
}
pub(super) use candidate_checkpoint_matches;

macro_rules! may_begin_first_candidate_publication {
    ($prior:expr, $state:expr, $expected_state:expr, $digest:expr, $expected_digest:expr,
     $plan:expr, $expected_plan:expr, $equal:expr $(,)?) => {
        $prior.is_none()
            && candidate_checkpoint_matches!(
                $state,
                $expected_state,
                $digest,
                $expected_digest,
                $equal
            )
            && ($equal)($plan, $expected_plan)
    };
}

macro_rules! may_persist_first_candidate_receipt {
    ($prior:expr, $state:expr, $expected_state:expr, $digest:expr, $expected_digest:expr,
     $plan:expr, $expected_plan:expr, $native_checkpoint:expr, $native_custody:expr, $equal:expr $(,)?) => {
        may_begin_first_candidate_publication!(
            $prior,
            $state,
            $expected_state,
            $digest,
            $expected_digest,
            $plan,
            $expected_plan,
            $equal
        ) && ($native_checkpoint.is_none() || $native_custody.is_some())
    };
}

macro_rules! exact_native_candidate_custody_observation {
    ($stored_runtime:expr, $current_runtime:expr, $worktree:expr, $expected_worktree:expr,
     $git:expr, $expected_git:expr, $common:expr, $expected_common:expr, $opened_git:expr, $equal:expr $(,)?) => {
        ($equal)($stored_runtime, $current_runtime)
            && ($equal)(&$worktree, &Some($expected_worktree))
            && ($equal)(&$git, &Some($expected_git))
            && ($equal)(&$common, &Some($expected_common))
            && ($equal)(&$opened_git, &$expected_git)
    };
}

pub(super) use {
    exact_native_candidate_custody_observation, may_begin_first_candidate_publication,
    may_persist_first_candidate_receipt,
};

#[cfg(test)]
mod tests {
    use cockpit_core::{ActiveWorkItemSummaryState, Digest};
    use cockpit_protocol::{
        LocalMaterialCandidateBinding, LocalMaterialCandidatePlan, RuntimeContext,
    };

    #[test]
    fn first_candidate_requires_absent_prior_exact_checkpoint_plan_and_native_custody() {
        let digest = Digest::sha256_bytes(b"synthetic candidate binding");
        let other_digest = Digest::sha256_bytes(b"changed candidate binding");
        let plan = LocalMaterialCandidatePlan {
            binding: LocalMaterialCandidateBinding {
                schema_version: 1,
                repository_id: "repo".into(),
                work_item_id: "WI-LOCAL".into(),
                contract_digest: digest.clone(),
                checkpoint_digest: digest.clone(),
                admission_digest: digest.clone(),
                runtime_digest: digest.clone(),
                git_worktree: "worktree".into(),
                git_dir: "git-dir".into(),
                git_common_dir: "common-dir".into(),
                branch_ref: "refs/heads/topic".into(),
                parent: "parent".into(),
                staged_index_digest: digest.clone(),
                staged_paths: vec!["README.md".into()],
                git_author: "fixture".into(),
                git_committer: "fixture".into(),
                commit_message: "exact fixture".into(),
            },
            plan_digest: digest.clone(),
        };
        let mut changed_plan = plan.clone();
        changed_plan.binding.commit_message = "changed fixture".into();
        let checkpoint = Some(ActiveWorkItemSummaryState::Checkpointed);
        let native_checkpoint = serde_json::Value::Null;
        for (prior, state, observed, expected_plan, native, custody, begin, persist) in [
            (
                None,
                checkpoint,
                Some(&digest),
                &plan,
                None,
                None,
                true,
                true,
            ),
            (
                None,
                checkpoint,
                Some(&digest),
                &plan,
                Some(&native_checkpoint),
                None,
                true,
                false,
            ),
            (
                None,
                checkpoint,
                Some(&digest),
                &plan,
                Some(&native_checkpoint),
                Some(&digest),
                true,
                true,
            ),
            (
                None,
                checkpoint,
                Some(&digest),
                &changed_plan,
                None,
                None,
                false,
                false,
            ),
            (
                None,
                checkpoint,
                Some(&other_digest),
                &plan,
                None,
                None,
                false,
                false,
            ),
            (None, checkpoint, None, &plan, None, None, false, false),
            (
                None,
                Some(ActiveWorkItemSummaryState::FinishReady),
                Some(&digest),
                &plan,
                None,
                None,
                false,
                false,
            ),
            (
                Some(&digest),
                checkpoint,
                Some(&digest),
                &plan,
                None,
                None,
                false,
                false,
            ),
        ] {
            assert_eq!(
                may_begin_first_candidate_publication!(
                    prior,
                    state,
                    ActiveWorkItemSummaryState::Checkpointed,
                    observed,
                    &digest,
                    &plan,
                    expected_plan,
                    PartialEq::eq
                ),
                begin
            );
            assert_eq!(
                may_persist_first_candidate_receipt!(
                    prior,
                    state,
                    ActiveWorkItemSummaryState::Checkpointed,
                    observed,
                    &digest,
                    &plan,
                    expected_plan,
                    native,
                    custody,
                    PartialEq::eq
                ),
                persist
            );
        }
        let runtime = RuntimeContext {
            runtime_version: "exact fixture".into(),
            protocol_version: 1,
            runtime_digest: digest.clone(),
        };
        let observed_worktree = Some([5, 9]);
        let expected_worktree = [5, 8];
        let expected_git = [5, 10];
        let expected_common = [5, 11];
        let matched = exact_native_candidate_custody_observation!(
            &runtime,
            &runtime,
            observed_worktree,
            expected_worktree,
            Some(expected_git),
            expected_git,
            Some(expected_common),
            expected_common,
            expected_git,
            PartialEq::eq
        );
        assert!(!matched);
        let observed_custody = matched.then_some(&digest);
        let prior: Option<&Digest> = None;
        assert!(may_begin_first_candidate_publication!(
            prior,
            checkpoint,
            ActiveWorkItemSummaryState::Checkpointed,
            Some(&digest),
            &digest,
            &plan,
            &plan,
            PartialEq::eq
        ));
        assert!(!may_persist_first_candidate_receipt!(
            prior,
            checkpoint,
            ActiveWorkItemSummaryState::Checkpointed,
            Some(&digest),
            &digest,
            &plan,
            &plan,
            Some(&native_checkpoint),
            observed_custody,
            PartialEq::eq
        ));
    }

    #[test]
    fn native_candidate_custody_requires_exact_runtime_and_all_directory_identities() {
        let runtime = RuntimeContext {
            runtime_version: "candidate".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"runtime"),
        };
        let mut foreign_runtime = runtime.clone();
        foreign_runtime.runtime_digest = Digest::sha256_bytes(b"foreign runtime");
        let worktree = [10, 20];
        let git = [10, 21];
        let common = [10, 22];
        let foreign = [10, 99];
        for (observed_runtime, w, g, c, opened, expected) in [
            (&runtime, Some(worktree), Some(git), Some(common), git, true),
            (
                &foreign_runtime,
                Some(worktree),
                Some(git),
                Some(common),
                git,
                false,
            ),
            (&runtime, Some(foreign), Some(git), Some(common), git, false),
            (&runtime, None, Some(git), Some(common), git, false),
            (
                &runtime,
                Some(worktree),
                Some(foreign),
                Some(common),
                git,
                false,
            ),
            (
                &runtime,
                Some(worktree),
                Some(git),
                Some(foreign),
                git,
                false,
            ),
            (
                &runtime,
                Some(worktree),
                Some(git),
                Some(common),
                foreign,
                false,
            ),
        ] {
            assert_eq!(
                exact_native_candidate_custody_observation!(
                    observed_runtime,
                    &runtime,
                    w,
                    worktree,
                    g,
                    git,
                    c,
                    common,
                    opened,
                    PartialEq::eq
                ),
                expected
            );
        }
    }
}

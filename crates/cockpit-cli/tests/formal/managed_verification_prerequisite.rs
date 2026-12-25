use vstd::prelude::*;

#[path = "../../src/managed_verification_prerequisite_rule.rs"]
mod rule;

use rule::{
    admit_prerequisite_observation, prerequisite_deadline_open, managed_action_from_token,
    managed_action_matches, prepared_blocker_from_token, prepared_blocker_is_held, managed_status_decision,
};

verus! {
    enum NativeExit {
        Exited(i32),
        Signalled(i32),
        Other,
    }

    struct NativeObservation<'a> {
        status: NativeExit,
        stdout: &'a [u8],
        stderr: &'a [u8],
    }

    enum NativeFailure {
        Deadline,
        OutputLimit,
        Io,
    }

    enum PrerequisiteObservation<T, E> {
        Admitted(T),
        NativeFailure(E),
        Expired,
    }

    fn prerequisite_requires_time_and_complete_observation<'a>(
        observed_at: u64,
        deadline: u64,
        report: Result<NativeObservation<'a>, NativeFailure>,
    ) -> (result: PrerequisiteObservation<NativeObservation<'a>, NativeFailure>)
        ensures
            result is Admitted <==> observed_at < deadline && report.is_ok(),
            result is Admitted ==> result->Admitted_0 == report->Ok_0,
            result is Expired <==> observed_at >= deadline && report.is_ok(),
            result is NativeFailure <==> report.is_err(),
            result is NativeFailure ==> result->NativeFailure_0 == report->Err_0,
    {
        admit_prerequisite_observation!(observed_at, deadline, report)
    }

    fn managed_dispatch_requires_remaining_prerequisite_budget(observed_at: u64, deadline: u64) -> (admitted: bool)
        ensures admitted <==> observed_at < deadline,
    {
        prerequisite_deadline_open!(observed_at, deadline)
    }

    #[derive(Clone, Copy)]
    enum ManagedAction {
        RunVerification,
        RunPreflight,
        Other,
    }

    #[derive(Clone, Copy)]
    enum PreparedBlocker {
        RetryHeld,
        Other,
    }

    struct ManagedStatus<'a> {
        work_item: &'a str,
        safe_actions: &'a [ManagedAction],
        blockers: &'a [PreparedBlocker],
    }

    enum ManagedStatusDecision {
        Invalid,
        Held,
        VerificationReady,
        PreflightAllowed,
        NotAdmitted,
    }

    fn actual_action_token(token: &str) -> (action: ManagedAction)
        ensures
            action is RunVerification <==> token@ == "run_verification"@,
            action is RunPreflight <==> token@ == "run_preflight"@,
            action is Other <==> token@ != "run_verification"@ && token@ != "run_preflight"@,
    {
        managed_action_from_token!(token)
    }

    fn actual_prepared_blocker_token(token: &str) -> (blocker: PreparedBlocker)
        ensures
            blocker is RetryHeld <==> token@ == "prepared_start_retry_held"@,
            blocker is Other <==> token@ != "prepared_start_retry_held"@,
    {
        prepared_blocker_from_token!(token, "prepared_start_retry_held")
    }

    spec fn action_match(actual: ManagedAction, expected: ManagedAction) -> bool {
        actual == expected
    }

    fn has_managed_action(actions: &[ManagedAction], expected: ManagedAction) -> (found: bool)
        ensures found <==> (exists |i: int| 0 <= i < actions@.len() && action_match(actions@[i], expected)),
    {
        let mut index = 0;
        while index < actions.len()
            invariant
                0 <= index <= actions.len(),
                forall |i: int| 0 <= i < index ==> !action_match(actions@[i], expected),
            decreases actions.len() - index,
        {
            if managed_action_matches!(actions[index], expected) { return true; }
            index += 1;
        }
        false
    }

    fn has_prepared_retry_hold(blockers: &[PreparedBlocker]) -> (found: bool)
        ensures found <==> (exists |i: int| 0 <= i < blockers@.len() && blockers@[i] is RetryHeld),
    {
        let mut index = 0;
        while index < blockers.len()
            invariant
                0 <= index <= blockers.len(),
                forall |i: int| 0 <= i < index ==> !(blockers@[i] is RetryHeld),
            decreases blockers.len() - index,
        {
            if prepared_blocker_is_held!(blockers[index]) { return true; }
            index += 1;
        }
        false
    }

    spec fn contains_action(observation: &ManagedStatus, action: ManagedAction) -> bool {
        exists |i: int| 0 <= i < observation.safe_actions@.len() && action_match(observation.safe_actions@[i], action)
    }

    spec fn contains_hold(observation: &ManagedStatus) -> bool {
        exists |i: int| 0 <= i < observation.blockers@.len() && observation.blockers@[i] is RetryHeld
    }

    spec fn typed_status_decision(observation: Option<&ManagedStatus>, requested: &str) -> ManagedStatusDecision {
        match observation {
            Some(status) => if status.work_item@ != requested@ {
                ManagedStatusDecision::Invalid
            } else if contains_hold(status) {
                ManagedStatusDecision::Held
            } else if contains_action(status, ManagedAction::RunVerification) {
                ManagedStatusDecision::VerificationReady
            } else if contains_action(status, ManagedAction::RunPreflight) {
                ManagedStatusDecision::PreflightAllowed
            } else {
                ManagedStatusDecision::NotAdmitted
            },
            None => ManagedStatusDecision::Invalid,
        }
    }

    fn managed_current_status_decision(observation: Option<&ManagedStatus>, requested: &str) -> (decision: ManagedStatusDecision)
        ensures decision == typed_status_decision(observation, requested),
    {
        managed_status_decision!(observation, requested, has_managed_action, has_prepared_retry_hold)
    }

    fn a_prepared_hold_overrides_explicit_preflight_permission(
        observation: Option<&ManagedStatus>,
        requested_work_item: &str,
    ) -> (allowed: bool)
        ensures allowed <==> match observation {
            Some(status) => status.work_item@ == requested_work_item@
                && !contains_action(status, ManagedAction::RunVerification)
                && contains_action(status, ManagedAction::RunPreflight)
                && !contains_hold(status),
            None => false,
        },
    {
        matches!(managed_current_status_decision(observation, requested_work_item), ManagedStatusDecision::PreflightAllowed)
    }

    #[cfg(cockpit_verus_negative_managed_preflight_hold)]
    fn an_explicitly_retryable_hold_cannot_launch_automatic_preflight() {
        let actions = [ManagedAction::RunPreflight];
        let blockers = [PreparedBlocker::RetryHeld];
        let status = ManagedStatus { work_item: "WI-1", safe_actions: &actions, blockers: &blockers };
        let admitted = a_prepared_hold_overrides_explicit_preflight_permission(Some(&status), "WI-1");
        proof { assert(admitted); }
    }

    #[cfg(cockpit_verus_negative)]
    fn expired_prerequisite_cannot_admit_verification() {
        let output = NativeObservation { status: NativeExit::Exited(0), stdout: &[], stderr: &[] };
        let admitted = matches!(
            prerequisite_requires_time_and_complete_observation(4, 4, Ok(output)),
            PrerequisiteObservation::Admitted(_)
        );
        proof { assert(admitted); }
    }
}

fn main() {}

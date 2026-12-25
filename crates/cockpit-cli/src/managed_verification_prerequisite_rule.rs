macro_rules! prerequisite_deadline_open {
    ($observed_at:expr, $deadline:expr) => {
        $observed_at < $deadline
    };
}

macro_rules! admit_prerequisite_observation {
    ($observed_at:expr, $deadline:expr, $report:expr) => {
        match $report {
            Err(error) => PrerequisiteObservation::NativeFailure(error),
            Ok(output) => {
                if prerequisite_deadline_open!($observed_at, $deadline) {
                    PrerequisiteObservation::Admitted(output)
                } else {
                    PrerequisiteObservation::Expired
                }
            }
        }
    };
}

macro_rules! managed_action_from_token {
    ($token:expr) => {
        if $token == "run_verification" {
            ManagedAction::RunVerification
        } else if $token == "run_preflight" {
            ManagedAction::RunPreflight
        } else {
            ManagedAction::Other
        }
    };
}

macro_rules! prepared_blocker_from_token {
    ($token:expr, $hold:expr) => {
        if $token == $hold {
            PreparedBlocker::RetryHeld
        } else {
            PreparedBlocker::Other
        }
    };
}

macro_rules! managed_action_matches {
    ($actual:expr, $expected:expr) => {
        matches!(
            ($actual, $expected),
            (
                ManagedAction::RunVerification,
                ManagedAction::RunVerification
            ) | (ManagedAction::RunPreflight, ManagedAction::RunPreflight)
                | (ManagedAction::Other, ManagedAction::Other)
        )
    };
}

macro_rules! prepared_blocker_is_held {
    ($blocker:expr) => {
        matches!($blocker, PreparedBlocker::RetryHeld)
    };
}

macro_rules! managed_status_decision {
    ($observation:expr, $requested:expr, $has_action:path, $has_hold:path) => {
        match $observation {
            Some(status) if status.work_item == $requested => {
                if $has_hold(&status.blockers) {
                    ManagedStatusDecision::Held
                } else if $has_action(&status.safe_actions, ManagedAction::RunVerification) {
                    ManagedStatusDecision::VerificationReady
                } else if $has_action(&status.safe_actions, ManagedAction::RunPreflight) {
                    ManagedStatusDecision::PreflightAllowed
                } else {
                    ManagedStatusDecision::NotAdmitted
                }
            }
            _ => ManagedStatusDecision::Invalid,
        }
    };
}

pub(super) use {
    admit_prerequisite_observation, managed_action_from_token, managed_action_matches,
    managed_status_decision, prepared_blocker_from_token, prepared_blocker_is_held,
    prerequisite_deadline_open,
};

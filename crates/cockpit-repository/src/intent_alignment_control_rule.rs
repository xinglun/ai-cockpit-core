#[derive(Clone, Copy)]
pub(super) enum IntentAlignmentState {
    Resolved,
    Unknown,
    Unresolved,
}

pub(super) enum IntentAlignmentControl {
    MissingEvidence,
    MissingReason,
    StructurallyComplete,
}

macro_rules! intent_alignment_control {
    ($state:expr, $evidence:expr, $reason:expr) => {
        intent_alignment_control!(
            matches!($state, IntentAlignmentState::Resolved),
            $evidence,
            matches!($state, IntentAlignmentState::Unresolved),
            $reason
        )
    };
    ($resolved:expr, $evidence:expr, $unresolved:expr, $reason:expr) => {
        if $resolved && !$evidence {
            IntentAlignmentControl::MissingEvidence
        } else if $unresolved && !$reason {
            IntentAlignmentControl::MissingReason
        } else {
            IntentAlignmentControl::StructurallyComplete
        }
    };
}

pub(super) use intent_alignment_control;

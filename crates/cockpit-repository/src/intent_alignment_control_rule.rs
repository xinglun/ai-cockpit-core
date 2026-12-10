pub(super) enum IntentAlignmentControl {
    MissingEvidence,
    MissingReason,
    StructurallyComplete,
}

macro_rules! intent_alignment_control {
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

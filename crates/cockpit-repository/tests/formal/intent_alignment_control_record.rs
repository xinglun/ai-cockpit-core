use vstd::prelude::*;

#[path = "../../src/intent_alignment_control_rule.rs"]
mod rule;
use rule::{IntentAlignmentControl, IntentAlignmentState, intent_alignment_control};

verus! {
    #[verifier::external_type_specification]
    struct IntentAlignmentControlSpec(IntentAlignmentControl);

    fn intent_alignment_control_readiness(
        resolved: bool,
        has_evidence: bool,
        unresolved: bool,
        has_reason: bool,
    ) -> (readiness: IntentAlignmentControl)
        ensures
            matches!(readiness, IntentAlignmentControl::StructurallyComplete)
                <==> ((!resolved || has_evidence) && (!unresolved || has_reason)),
            resolved && !has_evidence ==> matches!(readiness, IntentAlignmentControl::MissingEvidence),
            !resolved && unresolved && !has_reason ==> matches!(readiness, IntentAlignmentControl::MissingReason),
    {
        intent_alignment_control!(resolved, has_evidence, unresolved, has_reason)
    }

    #[verifier::external_type_specification]
    struct IntentAlignmentStateSpec(IntentAlignmentState);

    fn validated_intent_alignment_state_requires_the_corresponding_evidence_or_reason(
        state: IntentAlignmentState,
        has_evidence: bool,
        has_reason: bool,
    ) -> (readiness: IntentAlignmentControl)
        ensures
            matches!(readiness, IntentAlignmentControl::MissingEvidence) <==>
                matches!(state, IntentAlignmentState::Resolved) && !has_evidence,
            matches!(readiness, IntentAlignmentControl::MissingReason) <==>
                matches!(state, IntentAlignmentState::Unresolved) && !has_reason,
            matches!(readiness, IntentAlignmentControl::StructurallyComplete) <==>
                (matches!(state, IntentAlignmentState::Unknown)
                    || matches!(state, IntentAlignmentState::Resolved) && has_evidence
                    || matches!(state, IntentAlignmentState::Unresolved) && has_reason),
    {
        intent_alignment_control!(state, has_evidence, has_reason)
    }

    #[cfg(cockpit_verus_negative)]
    fn missing_evidence_cannot_record_resolved_alignment() {
        let result = intent_alignment_control_readiness(true, false, false, true);
        proof {
            assert(matches!(result, IntentAlignmentControl::StructurallyComplete));
        }
    }
}

fn main() {}

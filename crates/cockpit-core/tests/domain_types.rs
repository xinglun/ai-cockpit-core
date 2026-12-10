use cockpit_core::{
    ActiveWorkItemSummaryState, AuthorityState, Blocker, DecisionState, EvidenceState,
    EvolutionClass, HumanDecisionRequirement, SafeAction,
};

#[test]
fn domain_types_expose_governance_vocabulary_without_io() {
    let blocker = Blocker {
        code: "scope_exceeded".into(),
        message: "scope is exceeded".into(),
    };
    let action = SafeAction {
        code: "stop".into(),
        description: "stop and request a new contract".into(),
    };
    let human = HumanDecisionRequirement {
        question: "May this scope change?".into(),
        options: vec!["approve".into(), "reject".into()],
    };
    assert_eq!(blocker.code, "scope_exceeded");
    assert_eq!(action.code, "stop");
    assert_eq!(human.options.len(), 2);
    assert_eq!(EvolutionClass::L2, EvolutionClass::L2);
}

#[test]
fn lifecycle_and_governance_dimensions_keep_compatible_wire_values() {
    use ActiveWorkItemSummaryState::*;

    for (state, wire) in [
        (NotReady, "not_ready"),
        (ImplementationActive, "implementation_active"),
        (Checkpointed, "checkpointed"),
        (FinishReady, "finish_ready"),
    ] {
        assert_eq!(state.as_str(), wire);
        assert_eq!(ActiveWorkItemSummaryState::from_wire(wire), Some(state));
    }
    for old_or_other in ["verification_pending", "closed", "future_state", ""] {
        assert_eq!(ActiveWorkItemSummaryState::from_wire(old_or_other), None);
    }

    assert_eq!(DecisionState::Yellow, DecisionState::Yellow);
    assert_eq!(AuthorityState::Missing, AuthorityState::Missing);
    assert_eq!(EvidenceState::Stale, EvidenceState::Stale);
}

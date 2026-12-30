use cockpit_repository::ordinary_successor_state::{
    CloseRecord, OrdinarySuccessorState, PredecessorBinding, SuccessorEvidence, Verification,
    classify,
};

#[test]
fn independently_closed_successor_classifies_active_and_archived_pending() {
    let active = |verification| SuccessorEvidence::Active {
        terminal_markers: false,
        verification,
        close: CloseRecord::Absent,
    };
    for successor in [
        active(Verification::Absent),
        active(Verification::BoundFailed),
        active(Verification::BoundPassed),
        SuccessorEvidence::Archived {
            archive_bound: true,
            verification: Verification::BoundPassed,
            close: CloseRecord::Absent,
        },
    ] {
        assert_eq!(
            classify(Some(PredecessorBinding::IndependentlyClosed), successor),
            Some(OrdinarySuccessorState::Pending),
            "{successor:?}"
        );
    }
}

#[test]
fn independently_closed_successor_classifies_retired() {
    assert_eq!(
        classify(
            Some(PredecessorBinding::IndependentlyClosed),
            SuccessorEvidence::Retired {
                retirement_and_archive_bound: true,
                close: CloseRecord::Absent,
            },
        ),
        Some(OrdinarySuccessorState::Retired)
    );
}

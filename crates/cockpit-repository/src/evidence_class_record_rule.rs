macro_rules! evidence_class_record_uses_verification {
    ($declared:expr, $state:expr => $implementation:pat, $no_terminal:expr) => {
        evidence_class_record_uses_verification!(
            $declared,
            matches!($state, $implementation),
            $no_terminal
        )
    };
    ($declared:expr, $implementation:expr, $no_terminal:expr) => {
        $declared && $implementation && $no_terminal
    };
}

macro_rules! evidence_class_record_allows {
    ($state:expr, $complete:pat) => {
        matches!($state, $complete)
    };
}

pub(super) use {evidence_class_record_allows, evidence_class_record_uses_verification};

#[cfg(test)]
mod tests {
    use cockpit_core::ActiveWorkItemSummaryState as SummaryState;

    #[test]
    fn early_evidence_boundary_requires_declared_active_or_checkpointed_and_no_terminal_marker() {
        let allowed = |declared: bool, state: Option<SummaryState>, no_terminal: bool| {
            super::evidence_class_record_uses_verification!(
                declared, state => Some(SummaryState::ImplementationActive | SummaryState::Checkpointed), no_terminal
            )
        };
        for state in [
            SummaryState::ImplementationActive,
            SummaryState::Checkpointed,
        ] {
            assert!(allowed(true, Some(state), true));
            assert!(!allowed(false, Some(state), true));
            assert!(!allowed(true, Some(state), false));
        }
        assert!(!allowed(true, Some(SummaryState::NotReady), true));
        assert!(!allowed(true, Some(SummaryState::FinishReady), true));
        assert!(!allowed(true, None, true));
    }
}

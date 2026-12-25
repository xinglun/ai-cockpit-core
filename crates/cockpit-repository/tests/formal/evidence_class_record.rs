use vstd::prelude::*;

#[path = "../../src/evidence_class_record_rule.rs"]
mod rule;

use rule::{evidence_class_record_allows, evidence_class_record_uses_verification};

verus! {
    enum EvidenceState {
        Complete,
        Missing,
        Stale,
        Contradictory,
        Unknown,
    }

    fn verification_boundary(declared: bool, implementation: bool, no_terminal: bool)
        -> (result: bool)
        ensures result == (declared && implementation && no_terminal),
    {
        evidence_class_record_uses_verification!(declared, implementation, no_terminal)
    }

    fn allows_record(state: EvidenceState) -> (result: bool)
        ensures result == (state is Complete),
    {
        evidence_class_record_allows!(state, EvidenceState::Complete)
    }

    fn only_the_staged_active_phase_with_complete_evidence_can_use_early_recording() {
        let active = verification_boundary(true, true, true);
        let legacy = verification_boundary(false, true, true);
        let finished = verification_boundary(true, false, true);
        let terminal = verification_boundary(true, true, false);
        let complete = allows_record(EvidenceState::Complete);
        let missing = allows_record(EvidenceState::Missing);
        let stale = allows_record(EvidenceState::Stale);
        let contradictory = allows_record(EvidenceState::Contradictory);
        let unknown = allows_record(EvidenceState::Unknown);
        proof {
            assert(active && !legacy && !finished && !terminal);
            assert(complete && !missing && !stale && !contradictory && !unknown);
        }
    }

    enum SummaryState {
        NotReady,
        ImplementationActive,
        Checkpointed,
        FinishReady,
    }

    proof fn typed_early_evidence_boundary_requires_declared_current_implementation_phase(
        declared: bool, state: Option<SummaryState>, no_terminal: bool,
    )
        ensures
            evidence_class_record_uses_verification!(
                declared, state => Some(SummaryState::ImplementationActive | SummaryState::Checkpointed), no_terminal
            ) <==> (declared && no_terminal
                && matches!(state, Some(SummaryState::ImplementationActive | SummaryState::Checkpointed))),
    {}

    #[cfg(cockpit_verus_negative)]
    fn stale_evidence_cannot_be_recorded() {
        let allowed = allows_record(EvidenceState::Stale);
        proof {
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative_evidence_phase)]
    fn a_terminal_marker_blocks_the_early_phase() {
        let early = verification_boundary(true, true, false);
        proof {
            assert(early);
        }
    }
}

fn main() {}

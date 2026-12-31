use super::ProofRegistration;

pub(super) const ACTIVATION_PUBLICATION_PREFIX: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/activation_publication_prefix.rs",
    positive: "activation_publication_prefix::select_next_write",
    negative: "activation_publication_prefix::summary_written_before_contract_can_resume",
    assertion: "assert(step.is_some())",
};

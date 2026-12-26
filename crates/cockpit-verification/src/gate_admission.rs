//! Admission of repository gates. The rule is shared with its Verus proof.

mod rule;

use rule::is_no;
pub use rule::{Answer, Assessment, InputEvidence, Territory};

/// A new or changed gate. `unique` means no accepted witness already covers the
/// same fact, `accepted` that someone independent of the author accepted it.
#[must_use]
pub fn new_gate_admitted(
    assessment: Assessment,
    territory: Territory,
    evidence: InputEvidence,
    unique: bool,
    accepted: bool,
) -> bool {
    rule::new_gate_admitted!(assessment, territory, evidence, unique, accepted)
}

/// Whether a gate frozen in the trusted baseline may keep running unchanged.
#[must_use]
pub fn legacy_gate_kept(frozen_identity: bool, unexpired: bool, replaced: bool) -> bool {
    rule::legacy_gate_kept!(frozen_identity, unexpired, replaced)
}

#[must_use]
pub fn gate_removal_admitted(replacement_accepted: bool, requirement_withdrawn: bool) -> bool {
    rule::gate_removal_admitted!(replacement_accepted, requirement_withdrawn)
}

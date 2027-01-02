mod rule;

use rule::is_no;
pub use rule::{Answer, Assessment, InputEvidence, Territory};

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

#[must_use]
pub fn legacy_gate_kept(frozen_identity: bool, releasing: bool, replaced: bool) -> bool {
    rule::legacy_gate_kept!(frozen_identity, releasing, replaced)
}

#[must_use]
pub fn gate_removal_admitted(replacement_accepted: bool, requirement_withdrawn: bool) -> bool {
    rule::gate_removal_admitted!(replacement_accepted, requirement_withdrawn)
}

#[must_use]
pub fn change_reconciled(
    named: bool,
    accepted: bool,
    obliged: bool,
    pure_rule: bool,
    proven: bool,
) -> bool {
    rule::change_reconciled!(named, accepted, obliged, pure_rule, proven)
}

#[must_use]
pub fn scope_correction_kept(only_inputs: bool, dropped_are_gone: bool, accepted: bool) -> bool {
    rule::scope_correction_kept!(only_inputs, dropped_are_gone, accepted)
}

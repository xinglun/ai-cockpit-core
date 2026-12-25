use super::ObservationComparison;
use cockpit_core::{Digest, EvidenceState};
use cockpit_verification::{
    ExplicitEffectObservation, FileObservation, InputObservations, ObservedReference,
    PartialExecutionObservation, ReferenceOrigin, VerificationExecutionRecord,
};
use std::collections::{BTreeMap, BTreeSet};

#[path = "verification_input_observation_rule.rs"]
mod rule;
use rule::*;

#[path = "verification_input_reference_lexical_rule.rs"]
mod reference_lexical_rule;
use reference_lexical_rule::{
    observation_relative_reference_bad_at, observation_relative_reference_lexical,
};

macro_rules! native_expr {
    ($($body:tt)*) => { $($body)* };
}

pub(super) fn first_direct_script_argument(args: &[String]) -> Option<&str> {
    observation_first_argument!(args).map(String::as_str)
}

fn observation_relative_reference_bad_at_fn(bytes: &[u8], i: usize) -> bool {
    observation_relative_reference_bad_at!(bytes, i)
}

pub(super) fn ordinary_reference_lexical_bytes(bytes: &[u8]) -> bool {
    observation_relative_reference_lexical!(native_expr, bytes, i, [], [], [])
}

fn reference_bytes(reference: &ObservedReference) -> &[u8] {
    reference.reference.as_bytes()
}

fn digest_bytes(digest: &Digest) -> &[u8] {
    digest.as_str().as_bytes()
}

fn origin_mask(origins: &BTreeSet<ReferenceOrigin>) -> u8 {
    origins.iter().fold(0, |mask, origin| {
        observation_origin_union!(mask, observation_origin_bit!(origin))
    })
}

fn origin_equal(left: &ObservedReference, right: &ObservedReference) -> bool {
    origin_mask(&left.origins) == origin_mask(&right.origins)
}

fn references(value: &InputObservations) -> &[ObservedReference] {
    &value.references
}

fn observation_bytes_equal_fn(a: &[u8], b: &[u8]) -> bool {
    observation_bytes_equal!(native_expr, a, b, i, [], [])
}

fn observation_first_match_fn(references: &[ObservedReference], key: &[u8]) -> Option<usize> {
    observation_first_match!(native_expr, references, key, i, [])
}

fn observation_payload_changed(left: &FileObservation, right: &FileObservation) -> bool {
    observation_payload_change!(left, right)
}

fn observation_known_reference_change_fn(
    left: &[ObservedReference],
    right: &[ObservedReference],
) -> bool {
    observation_known_reference_change!(native_expr, left, right, i, j, [], [])
}

fn observation_same_entry_fn(left: &ObservedReference, right: &ObservedReference) -> bool {
    observation_same_entry!(left, right)
}

fn observation_same_sequence_fn(left: &[ObservedReference], right: &[ObservedReference]) -> bool {
    observation_same_sequence!(native_expr, left, right, i, [])
}

pub(crate) fn compare_observations(
    recorded: &InputObservations,
    current: &InputObservations,
) -> ObservationComparison {
    observation_compare!(recorded, current)
}

pub(crate) fn candidate_obligation(candidate: &InputObservations) -> bool {
    observation_explicit_obligation!(candidate)
}

fn known_string_change(left: Option<&[u8]>, right: Option<&[u8]>) -> bool {
    observation_known_string_change!(left, right)
}

fn partial_before(observed: &PartialExecutionObservation) -> &InputObservations {
    &observed.inputs_before
}

fn partial_after(observed: &PartialExecutionObservation) -> &InputObservations {
    &observed.inputs_after
}

fn executable_before(observed: &PartialExecutionObservation) -> Option<&[u8]> {
    observed
        .executable_digest_before
        .as_deref()
        .map(str::as_bytes)
}

fn executable_after(observed: &PartialExecutionObservation) -> Option<&[u8]> {
    observed
        .executable_digest_after
        .as_deref()
        .map(str::as_bytes)
}

fn effect_entries(observed: &PartialExecutionObservation) -> &[ExplicitEffectObservation] {
    &observed.effects
}

fn effect_reference(effect: &ExplicitEffectObservation) -> &str {
    &effect.reference
}

fn lookup_current_effect<'a>(
    effects: &'a BTreeMap<String, FileObservation>,
    reference: &str,
) -> Option<&'a FileObservation> {
    effects.get(reference)
}

pub(crate) fn classify_partial_observation(
    record: &VerificationExecutionRecord,
    current_inputs: &InputObservations,
    current_executable_digest: Option<&str>,
    current_explicit_effects: &BTreeMap<String, FileObservation>,
) -> EvidenceState {
    let observed = record.partial_execution_observation.as_ref();
    let inputs = current_inputs;
    let executable = current_executable_digest.map(str::as_bytes);
    let effects = current_explicit_effects;
    observation_partial_classify!(
        native_expr,
        observed,
        inputs,
        executable,
        effects,
        i,
        bound,
        effect,
        current,
        [],
        []
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_origin_mask_matches_every_native_reference_origin_set_pair() {
        let variants = [
            ReferenceOrigin::DeclaredInput,
            ReferenceOrigin::DirectScriptArgument,
            ReferenceOrigin::ExplicitPathArgument,
        ];
        let sets: Vec<BTreeSet<ReferenceOrigin>> = (0u8..8)
            .map(|selector| {
                variants
                    .iter()
                    .enumerate()
                    .filter_map(|(index, origin)| {
                        (selector & (1u8 << index) != 0).then_some(*origin)
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            sets.iter().map(origin_mask).collect::<BTreeSet<_>>().len(),
            8
        );
        for left in &sets {
            for right in &sets {
                let reference = |origins: &BTreeSet<ReferenceOrigin>| ObservedReference {
                    reference: "same".into(),
                    origins: origins.clone(),
                    observation: FileObservation::Observed {
                        content_digest: Digest::sha256_bytes(b"same"),
                        byte_count: 4,
                    },
                };
                let l = reference(left);
                let r = reference(right);
                let expected = left == right;
                assert_eq!(origin_equal(&l, &r), expected);
                assert_eq!(observation_same_entry_fn(&l, &r), expected);
            }
        }
    }
}

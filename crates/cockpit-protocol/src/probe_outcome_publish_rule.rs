macro_rules! may_publish_probe_outcome {
    ($bound:expr, $valid_subject:expr, $has_evidence:expr, $conflicts:expr) => {
        $bound && $valid_subject && $has_evidence && !$conflicts
    };
}
pub(crate) use may_publish_probe_outcome;

macro_rules! probe_outcome_binding_matches {
    ($current:expr, $recorded:expr, $digest_equal:path) => {{
        let current = $current;
        let recorded = $recorded;
        current.repository_id == recorded.repository_id
            && current.work_item_id == recorded.work_item_id
            && $digest_equal(&current.contract_digest, &recorded.contract_digest)
            && $digest_equal(
                &current.source_snapshot_digest,
                &recorded.source_snapshot_digest,
            )
            && $digest_equal(
                &current.declaration_policy_digest,
                &recorded.declaration_policy_digest,
            )
    }};
}
pub(crate) use probe_outcome_binding_matches;

macro_rules! probe_control_character {
    ($code:expr) => {{
        let code = $code as u32;
        matches!(code, 0..=31 | 127..=159)
    }};
}
pub(crate) use probe_control_character;

macro_rules! probe_whitespace_character {
    ($code:expr) => {{
        let code = $code as u32;
        matches!(
            code,
            9..=13 | 32 | 133 | 160 | 5760 | 8192..=8202 | 8232 | 8233 | 8239 | 8287 | 12288
        )
    }};
}
pub(crate) use probe_whitespace_character;

macro_rules! probe_identifier_character_valid {
    ($code:expr, $previous:expr, $next:expr) => {{
        let code = $code;
        !probe_control_character!(code)
            && (!probe_whitespace_character!(code) || ($previous.is_some() && $next.is_some()))
    }};
}
pub(crate) use probe_identifier_character_valid;

macro_rules! probe_reference_character_valid {
    ($code:expr, $previous:expr, $next:expr, $after_next:expr) => {{
        let code = $code;
        let previous = $previous;
        let next = $next;
        let after_next = $after_next;
        let starts_segment = previous.is_none() || previous == Some('/');
        let ends_segment = next.is_none() || next == Some('/');
        if code == '/' {
            !starts_segment && !ends_segment
        } else {
            !probe_control_character!(code)
                && code != ':'
                && code != '\\'
                && (!probe_whitespace_character!(code) || (!starts_segment && !ends_segment))
                && !(code == '.'
                    && starts_segment
                    && (ends_segment
                        || (next == Some('.')
                            && (after_next.is_none() || after_next == Some('/')))))
        }
    }};
}
pub(crate) use probe_reference_character_valid;

macro_rules! probe_subject_valid {
    ($binding:expr, $identifier:path) => {{
        let binding = $binding;
        $identifier(&binding.repository_id) && $identifier(&binding.work_item_id)
    }};
}
pub(crate) use probe_subject_valid;

macro_rules! probe_evidence_item_admitted {
    ($id_valid:expr, $reference_valid:expr, $duplicate:expr) => {
        $id_valid && $reference_valid && !$duplicate
    };
}
pub(crate) use probe_evidence_item_admitted;

macro_rules! probe_evidence_conflicts {
    ($updated:expr, $remaining:expr, $digest_equal:path) => {{
        let updated = $updated;
        let remaining = $remaining;
        updated.probe_id == remaining.probe_id
            && (updated.evidence_ref == remaining.evidence_ref
                || $digest_equal(&updated.evidence_digest, &remaining.evidence_digest))
    }};
}
pub(crate) use probe_evidence_conflicts;

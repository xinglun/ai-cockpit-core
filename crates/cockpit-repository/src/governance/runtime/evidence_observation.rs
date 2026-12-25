use std::path::Path;

#[path = "evidence_observation_rule.rs"]
mod rule;

use rule::{
    evidence_component_fold, evidence_component_is_safe, evidence_reference_kind,
    evidence_reference_namespace_matches, evidence_scalar_control, evidence_scalar_whitespace,
    observe_evidence_record,
};

const EVIDENCE_NAMESPACE: &str = ".ai/evidence/";
const MAX_OBSERVATION_BYTES: usize = 4 * 1024 * 1024;
const UNAVAILABLE: &str =
    "evidence record unavailable or outside the repository evidence namespace";

enum EvidenceReferenceKind {
    Relative,
    BasenameWithSuffix,
    BasenameWithoutSuffix,
}

pub fn read_repository_evidence_record(
    root: &Path,
    requested: &str,
) -> Result<(String, Vec<u8>), &'static str> {
    let kind =
        evidence_reference_kind!(requested, |part: &str| part.contains('/'), |part: &str| {
            part.ends_with(".json")
        });
    let relative = match kind {
        EvidenceReferenceKind::Relative => requested.to_owned(),
        EvidenceReferenceKind::BasenameWithSuffix
        | EvidenceReferenceKind::BasenameWithoutSuffix => {
            let suffix = if matches!(kind, EvidenceReferenceKind::BasenameWithSuffix) {
                ""
            } else {
                ".json"
            };
            if !safe_component(requested) {
                return Err(UNAVAILABLE);
            }
            format!("{EVIDENCE_NAMESPACE}{requested}{suffix}")
        }
    };
    if !observe_evidence_record!(
        relative.as_str(),
        EVIDENCE_NAMESPACE,
        |path: &str, prefix: &str| path.starts_with(prefix),
        canonical_components
    ) {
        return Err(UNAVAILABLE);
    }
    let bytes = crate::registered_worktree_evidence::read_current_evidence_record(
        root,
        &relative,
        MAX_OBSERVATION_BYTES,
    )
    .map_err(|_| UNAVAILABLE)?;
    Ok((relative, bytes))
}

fn canonical_components(relative: &str) -> bool {
    let mut components = true;
    for part in relative.split('/') {
        components = evidence_component_fold!(components, part, safe_component);
        if !components {
            break;
        }
    }
    components
}

fn scalar_whitespace(character: char) -> bool {
    evidence_scalar_whitespace!(character as u32)
}

fn scalar_control(character: char) -> bool {
    evidence_scalar_control!(character as u32)
}

fn safe_component(part: &str) -> bool {
    evidence_component_is_safe!(
        part,
        str::is_empty,
        |part: &str| part.ends_with('.'),
        |part: &str| part
            .chars()
            .next()
            .is_none_or(|first| !scalar_whitespace(first))
            && part
                .chars()
                .next_back()
                .is_none_or(|last| !scalar_whitespace(last)),
        |part: &str| part.contains([':', '\\']),
        |part: &str| part.chars().any(scalar_control)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_evidence_scalar_classification_matches_the_pinned_rust_unicode_domains() {
        for codepoint in 0..=0x10ffff {
            if let Some(character) = char::from_u32(codepoint) {
                assert_eq!(
                    scalar_whitespace(character),
                    character.is_whitespace(),
                    "U+{codepoint:04X}"
                );
                assert_eq!(
                    scalar_control(character),
                    character.is_control(),
                    "U+{codepoint:04X}"
                );
            }
        }
    }

    #[test]
    fn evidence_reference_normalization_keeps_exact_namespace_and_rejects_unsafe_components() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join(".ai/evidence")).unwrap();
        std::fs::write(root.join(".ai/evidence/normal.json"), b"{}").unwrap();
        for requested in ["normal", "normal.json", ".ai/evidence/normal.json"] {
            assert_eq!(
                read_repository_evidence_record(&root, requested).unwrap(),
                (".ai/evidence/normal.json".into(), b"{}".to_vec())
            );
        }
        for requested in [
            "",
            ".",
            "..",
            "normal.",
            " normal",
            "normal ",
            "a:b",
            "a\\b",
            "a\u{0085}b",
            ".ai/evidence//normal.json",
            ".ai/evidence/../normal.json",
            "elsewhere/normal.json",
        ] {
            assert_eq!(
                read_repository_evidence_record(&root, requested),
                Err(UNAVAILABLE)
            );
        }
        assert!(safe_component("日本語.json"));
        assert!(!safe_component("\u{2003}normal.json"));
    }
}

use cockpit_core::Digest;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[path = "probe_outcome_publish_rule.rs"]
mod probe_outcome_publish_rule;
use probe_outcome_publish_rule::{
    may_publish_probe_outcome, probe_control_character, probe_evidence_conflicts,
    probe_evidence_item_admitted, probe_identifier_character_valid, probe_outcome_binding_matches,
    probe_reference_character_valid, probe_subject_valid, probe_whitespace_character,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProbeOutcomeBinding {
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub source_snapshot_digest: Digest,
    pub declaration_policy_digest: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProbeOutcomeEvidence {
    pub probe_id: String,
    pub evidence_ref: String,
    pub evidence_digest: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProbeOutcomeFacts {
    pub binding: ProbeOutcomeBinding,
    pub observed: Vec<ProbeOutcomeEvidence>,
    pub updated: Vec<ProbeOutcomeEvidence>,
    pub remaining: Vec<ProbeOutcomeEvidence>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProbeOutcomeSummary(ProbeOutcomeFacts);

impl ProbeOutcomeSummary {
    pub fn facts(&self) -> &ProbeOutcomeFacts {
        &self.0
    }
}

pub fn project_probe_outcome(
    current: &ProbeOutcomeBinding,
    facts: &ProbeOutcomeFacts,
) -> Option<ProbeOutcomeSummary> {
    let current_binding = probe_outcome_binding_matches!(current, &facts.binding, digest_equal);
    let valid_subject = probe_subject_valid!(current, valid_identifier);
    if !current_binding || !valid_subject {
        return None;
    }
    let observed = evidence_ids(&facts.observed)?;
    let updated = evidence_ids(&facts.updated)?;
    let remaining = evidence_ids(&facts.remaining)?;
    let shared_update_evidence = updated.iter().any(|(id, update)| {
        remaining
            .get(id)
            .is_some_and(|pending| probe_evidence_conflicts!(update, pending, digest_equal))
    });
    let has_evidence = !(observed.is_empty() && updated.is_empty() && remaining.is_empty());
    if !may_publish_probe_outcome!(
        current_binding,
        valid_subject,
        has_evidence,
        shared_update_evidence
    ) {
        return None;
    }
    Some(ProbeOutcomeSummary(facts.clone()))
}

fn digest_equal(left: &Digest, right: &Digest) -> bool {
    left.as_str() == right.as_str()
}

fn valid_text(
    value: &str,
    accepts: impl Fn(char, Option<char>, Option<char>, Option<char>) -> bool,
) -> bool {
    let mut chars = value.chars();
    let mut previous = None;
    let mut current = chars.next();
    let mut next = chars.next();
    let mut after_next = chars.next();
    while let Some(code) = current {
        if !accepts(code, previous, next, after_next) {
            return false;
        }
        previous = Some(code);
        current = next;
        next = after_next;
        after_next = chars.next();
    }
    previous.is_some()
}

fn valid_identifier(value: &str) -> bool {
    valid_text(value, |code, previous, next, _| {
        probe_identifier_character_valid!(code, previous, next)
    })
}

fn valid_reference(value: &str) -> bool {
    valid_text(value, |code, previous, next, after_next| {
        probe_reference_character_valid!(code, previous, next, after_next)
    })
}

fn evidence_ids(items: &[ProbeOutcomeEvidence]) -> Option<BTreeMap<&str, &ProbeOutcomeEvidence>> {
    let mut ids = BTreeMap::new();
    for item in items {
        if !probe_evidence_item_admitted!(
            valid_identifier(&item.probe_id),
            valid_reference(&item.evidence_ref),
            ids.insert(item.probe_id.as_str(), item).is_some()
        ) {
            return None;
        }
    }
    Some(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(label: &str) -> Digest {
        Digest::sha256_bytes(label.as_bytes())
    }

    fn current() -> ProbeOutcomeBinding {
        ProbeOutcomeBinding {
            repository_id: "repository-current".into(),
            work_item_id: "WI-123".into(),
            contract_digest: digest("contract"),
            source_snapshot_digest: digest("source"),
            declaration_policy_digest: digest("declared policy"),
        }
    }

    fn evidence(probe_id: &str, evidence_name: &str) -> ProbeOutcomeEvidence {
        ProbeOutcomeEvidence {
            probe_id: probe_id.into(),
            evidence_ref: format!(".ai/evidence/WI-123/{evidence_name}.json"),
            evidence_digest: digest(evidence_name),
        }
    }

    fn facts() -> ProbeOutcomeFacts {
        ProbeOutcomeFacts {
            binding: current(),
            observed: vec![evidence("test-alpha", "recorded-observation")],
            updated: vec![evidence("test-alpha", "recorded-update")],
            remaining: vec![evidence("test-beta", "recorded-remaining")],
        }
    }

    #[test]
    fn every_unicode_scalar_matches_the_standard_identifier_properties() {
        for code in (0..=0x10ffff).filter_map(char::from_u32) {
            assert_eq!(probe_control_character!(code), code.is_control());
            assert_eq!(probe_whitespace_character!(code), code.is_whitespace());
        }
    }

    #[test]
    fn reference_scanning_matches_independent_split_oracle_for_boundary_combinations() {
        let alphabet = ['.', '/', ':', '\\', ' ', '\u{2003}', '\u{007f}', 'a', '日'];
        let oracle = |reference: &str| {
            reference.split('/').all(|part| {
                !part.is_empty()
                    && part == part.trim()
                    && !part.chars().any(char::is_control)
                    && !matches!(part, "." | "..")
                    && !part.contains([':', '\\'])
            })
        };
        assert!(!valid_reference(""));
        for length in 1..=5 {
            for mut pattern in 0..alphabet.len().pow(length) {
                let mut value = String::new();
                for _ in 0..length {
                    value.push(alphabet[pattern % alphabet.len()]);
                    pattern /= alphabet.len();
                }
                assert_eq!(valid_reference(&value), oracle(&value), "{value:?}");
            }
        }
    }

    #[test]
    fn native_map_projection_agrees_with_pairwise_evidence_model() {
        let entries: Vec<_> = ["alpha", "beta"]
            .into_iter()
            .flat_map(|id| {
                ["one", "two"].into_iter().flat_map(move |reference| {
                    ["digest-a", "digest-b"]
                        .into_iter()
                        .map(move |value| ProbeOutcomeEvidence {
                            probe_id: id.into(),
                            evidence_ref: reference.into(),
                            evidence_digest: digest(value),
                        })
                })
            })
            .collect();
        let mut lists = vec![Vec::new()];
        for item in &entries {
            lists.push(vec![item.clone()]);
            for other in &entries {
                lists.push(vec![item.clone(), other.clone()]);
            }
        }
        let distinct = |items: &[ProbeOutcomeEvidence]| {
            items.iter().enumerate().all(|(i, item)| {
                items[..i]
                    .iter()
                    .all(|prior| prior.probe_id != item.probe_id)
            })
        };
        for observed in [
            Vec::new(),
            vec![entries[0].clone()],
            vec![entries[0].clone(); 2],
        ] {
            for updated in &lists {
                for remaining in &lists {
                    let conflict = updated.iter().any(|update| {
                        remaining.iter().any(|pending| {
                            update.probe_id == pending.probe_id
                                && (update.evidence_ref == pending.evidence_ref
                                    || update.evidence_digest == pending.evidence_digest)
                        })
                    });
                    let expected = distinct(&observed)
                        && distinct(updated)
                        && distinct(remaining)
                        && !(observed.is_empty() && updated.is_empty() && remaining.is_empty())
                        && !conflict;
                    let facts = ProbeOutcomeFacts {
                        binding: current(),
                        observed: observed.clone(),
                        updated: updated.clone(),
                        remaining: remaining.clone(),
                    };
                    assert_eq!(
                        project_probe_outcome(&facts.binding, &facts).is_some(),
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn matching_but_invalid_subject_or_evidence_text_is_rejected() {
        for invalid in ["", " repo", "repo ", "repo\u{0085}", "repo\u{0001}"] {
            let mut sample = facts();
            sample.binding.repository_id = invalid.into();
            assert!(project_probe_outcome(&sample.binding, &sample).is_none());
            sample.binding = current();
            sample.binding.work_item_id = invalid.into();
            assert!(project_probe_outcome(&sample.binding, &sample).is_none());
            sample.binding = current();
            sample.observed[0].probe_id = invalid.into();
            assert!(project_probe_outcome(&sample.binding, &sample).is_none());
        }
        for invalid in [
            "", "/", "a//b", "a/..", "a/.", "a/:b", "a/b\\c", "a/ b", "a/b ",
        ] {
            let mut sample = facts();
            sample.remaining[0].evidence_ref = invalid.into();
            assert!(project_probe_outcome(&sample.binding, &sample).is_none());
        }
    }

    #[test]
    fn actual_text_and_cross_list_conflict_classification_preserves_exact_semantics() {
        for text in [
            "alpha",
            "alpha beta",
            " alpha",
            "alpha ",
            "\u{2003}alpha",
            "alpha\u{007f}",
            "",
            "日本語",
        ] {
            let expected =
                !text.is_empty() && text == text.trim() && !text.chars().any(char::is_control);
            assert_eq!(valid_identifier(text), expected);
        }
        for reference in [
            "good/path",
            "bad/../path",
            "bad/./path",
            "bad//path",
            "bad/path/",
            "bad/a:b",
            "bad/a\\b",
            "bad/ a",
            "bad/a\u{0007}",
        ] {
            let mut sample = facts();
            sample.observed[0].evidence_ref = reference.into();
            let expected = reference.split('/').all(|part| {
                !part.is_empty()
                    && part == part.trim()
                    && !part.chars().any(char::is_control)
                    && !matches!(part, "." | "..")
                    && !part.contains([':', '\\'])
            });
            assert_eq!(
                project_probe_outcome(&current(), &sample).is_some(),
                expected
            );
        }
        let mut sample = facts();
        sample.remaining[0].evidence_digest = sample.updated[0].evidence_digest.clone();
        assert!(project_probe_outcome(&current(), &sample).is_some());
        sample.remaining[0].probe_id = sample.updated[0].probe_id.clone();
        assert!(project_probe_outcome(&current(), &sample).is_none());
    }

    #[test]
    fn projection_emits_only_the_recorded_current_facts() {
        let mut facts = facts();
        assert_eq!(
            project_probe_outcome(&current(), &facts).unwrap().facts(),
            &facts
        );
        facts.updated.clear();
        let observed_without_update = project_probe_outcome(&current(), &facts).unwrap();
        assert!(observed_without_update.facts().updated.is_empty());
        facts.observed.clear();
        facts.remaining.clear();
        assert!(project_probe_outcome(&current(), &facts).is_none());
    }

    #[test]
    fn each_foreign_or_stale_binding_is_rejected() {
        let facts = facts();
        let other = digest("different");
        for wrong in [
            ProbeOutcomeBinding {
                repository_id: "other repository".into(),
                ..current()
            },
            ProbeOutcomeBinding {
                work_item_id: "WI-321".into(),
                ..current()
            },
            ProbeOutcomeBinding {
                contract_digest: other.clone(),
                ..current()
            },
            ProbeOutcomeBinding {
                source_snapshot_digest: other.clone(),
                ..current()
            },
            ProbeOutcomeBinding {
                declaration_policy_digest: other,
                ..current()
            },
        ] {
            assert!(project_probe_outcome(&wrong, &facts).is_none());
        }
    }

    #[test]
    fn ambiguous_or_unsafe_evidence_never_becomes_a_summary() {
        let mut insufficient = facts();
        insufficient
            .remaining
            .push(evidence("test-alpha", "update-did-not-resolve"));
        assert_eq!(
            project_probe_outcome(&current(), &insufficient)
                .unwrap()
                .facts(),
            &insufficient
        );
        let mut reused_evidence = facts();
        reused_evidence
            .remaining
            .push(reused_evidence.updated[0].clone());
        assert!(project_probe_outcome(&current(), &reused_evidence).is_none());
        let mut duplicate = facts();
        duplicate
            .observed
            .push(evidence("test-alpha", "duplicate-observation"));
        assert!(project_probe_outcome(&current(), &duplicate).is_none());
        let mut malformed = facts();
        malformed.updated[0].evidence_ref = ".ai/evidence/../other.json".into();
        assert!(project_probe_outcome(&current(), &malformed).is_none());
    }
}

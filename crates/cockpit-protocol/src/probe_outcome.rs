use cockpit_core::Digest;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[path = "probe_outcome_publish_rule.rs"]
mod probe_outcome_publish_rule;
use probe_outcome_publish_rule::may_publish_probe_outcome;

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
    let current_binding = current == &facts.binding;
    let valid_subject =
        valid_identifier(&current.repository_id) && valid_identifier(&current.work_item_id);
    if !current_binding || !valid_subject {
        return None;
    }
    let observed = evidence_ids(&facts.observed)?;
    let updated = evidence_ids(&facts.updated)?;
    let remaining = evidence_ids(&facts.remaining)?;
    let shared_update_evidence = updated.iter().any(|(id, update)| {
        remaining.get(id).is_some_and(|pending| {
            update.evidence_ref == pending.evidence_ref
                || update.evidence_digest == pending.evidence_digest
        })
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

fn valid_identifier(value: &str) -> bool {
    !value.is_empty() && value == value.trim() && !value.chars().any(char::is_control)
}

fn evidence_ids(items: &[ProbeOutcomeEvidence]) -> Option<BTreeMap<&str, &ProbeOutcomeEvidence>> {
    let mut ids = BTreeMap::new();
    for item in items {
        if !valid_identifier(&item.probe_id)
            || !item.evidence_ref.split('/').all(|part| {
                valid_identifier(part) && !matches!(part, "." | "..") && !part.contains([':', '\\'])
            })
            || ids.insert(item.probe_id.as_str(), item).is_some()
        {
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

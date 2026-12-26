use cockpit_core::Digest;
pub use cockpit_core::governance::governance_rule_change::ConfiguredPublicationBudgetReview;
use serde::Deserialize;
use std::collections::BTreeMap;

const MAX_MEMBERS: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BudgetConfig {
    family: BudgetFamily,
    capacity: u32,
    parent_origin: String,
    original_manifest: Option<String>,
    original_receipt: Option<String>,
    members: Option<Vec<BudgetMember>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum BudgetFamily {
    ConfiguredRulePublication,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetMember {
    work_item: String,
    grant: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfiguredPublicationBudget {
    parent_origin: Digest,
    legacy: Option<LegacyRoster>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct LegacyRoster {
    original_manifest: Digest,
    original_receipt: Digest,
    members: BTreeMap<String, Digest>,
}

impl BudgetConfig {
    pub(super) fn decode(self) -> Option<ConfiguredPublicationBudget> {
        let BudgetFamily::ConfiguredRulePublication = self.family;
        if self.capacity != 1 {
            return None;
        }
        let legacy = match (self.original_manifest, self.original_receipt, self.members) {
            (None, None, None) => None,
            (Some(manifest), Some(receipt), Some(raw_members))
                if !raw_members.is_empty() && raw_members.len() <= MAX_MEMBERS =>
            {
                let mut members = BTreeMap::new();
                for member in raw_members {
                    if member.work_item.len() > 128
                        || !cockpit_core::is_canonical_work_item_id(&member.work_item)
                        || members
                            .insert(member.work_item, member.grant.parse().ok()?)
                            .is_some()
                    {
                        return None;
                    }
                }
                Some(LegacyRoster {
                    original_manifest: manifest.parse().ok()?,
                    original_receipt: receipt.parse().ok()?,
                    members,
                })
            }
            _ => return None,
        };
        Some(ConfiguredPublicationBudget {
            parent_origin: self.parent_origin.parse().ok()?,
            legacy,
        })
    }
}

impl ConfiguredPublicationBudget {
    pub(crate) fn origin(&self) -> &Digest {
        &self.parent_origin
    }

    pub(crate) fn is_capacity_only(&self) -> bool {
        self.legacy.is_none()
    }

    pub(crate) fn original_manifest(&self) -> Option<&Digest> {
        self.legacy.as_ref().map(|legacy| &legacy.original_manifest)
    }

    pub(crate) fn binds_original_receipt(&self, repository: &str, receipt: &Digest) -> bool {
        let Some(legacy) = self.legacy.as_ref() else {
            return false;
        };
        let Ok(encoded) = serde_json::to_vec(&(
            "cockpit-configured-publication-origin-v1",
            repository,
            &legacy.original_manifest,
        )) else {
            return false;
        };
        &legacy.original_receipt == receipt && Digest::sha256_bytes(&encoded) == self.parent_origin
    }

    pub(crate) fn grant_for(&self, work_item: &str) -> Option<&Digest> {
        self.legacy.as_ref()?.members.get(work_item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::governance::project_rule_draft::review_cases::ProjectRuleReviewCases;

    fn review_budget_transition(
        previous: Option<&ConfiguredPublicationBudget>,
        candidate: Option<&ConfiguredPublicationBudget>,
    ) -> ConfiguredPublicationBudgetReview {
        cockpit_core::governance::governance_rule_change::review_optional_publication_budget(
            previous.map(ConfiguredPublicationBudget::origin),
            candidate.map(ConfiguredPublicationBudget::origin),
        )
    }

    fn rules(parent: &str, member: &str, capacity: u32) -> Vec<u8> {
        format!(
            r#"schema_version = 2
rules = []
cases = []
[publication_budget]
family = "configured_rule_publication"
capacity = {capacity}
parent_origin = "{parent}"
original_manifest = "{parent}"
original_receipt = "{parent}"
[[publication_budget.members]]
work_item = "{member}"
grant = "{}"
"#,
            Digest::sha256_bytes(member.as_bytes()),
        )
        .into_bytes()
    }

    #[test]
    fn configured_budget_origin_cannot_be_replaced_or_dropped_and_no_draft_enrolls() {
        use ConfiguredPublicationBudgetReview::*;
        let origin = Digest::sha256_bytes(b"original");
        let other = Digest::sha256_bytes(b"replacement");
        let old = ProjectRuleReviewCases::parse_exact_candidate(&rules(origin.as_str(), "WI-1", 1))
            .unwrap();
        let changed =
            ProjectRuleReviewCases::parse_exact_candidate(&rules(other.as_str(), "WI-2", 1))
                .unwrap();
        let same_origin =
            ProjectRuleReviewCases::parse_exact_candidate(&rules(origin.as_str(), "WI-2", 1))
                .unwrap();
        let old = old.publication_budget();
        assert_eq!(review_budget_transition(None, None), Unenrolled);
        assert_eq!(review_budget_transition(old, None), PreviousOriginChanged);
        assert_eq!(
            review_budget_transition(old, changed.publication_budget()),
            PreviousOriginChanged
        );
        assert_eq!(
            review_budget_transition(old, same_origin.publication_budget()),
            EnrollmentUnavailable
        );
        assert_eq!(review_budget_transition(None, old), EnrollmentUnavailable);
        assert!(
            ProjectRuleReviewCases::parse_exact_candidate(&rules(origin.as_str(), "WI-2", 2))
                .is_err()
        );
        assert!(
            ProjectRuleReviewCases::parse_exact_candidate(&rules(origin.as_str(), "../WI-2", 1))
                .is_err()
        );
    }
}

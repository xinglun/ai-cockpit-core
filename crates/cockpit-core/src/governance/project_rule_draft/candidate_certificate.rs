use super::{
    ProjectRuleDraft, ProjectRuleEffect, ProjectRuleId, ProjectRuleRestriction,
    ProjectRuleSelector,
    candidate_certificate_rule::{
        checked_effect_decision, protected_rule_effect, restriction_floor, review_project_selector,
    },
};
use crate::{
    Digest,
    governance::{governance_assurance::Effect, governance_rule_change::RuleAuthorityVersion},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleFloor {
    Allow,
    RequireReview,
    Deny,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidateRuleDecision {
    Independent,
    Unavailable,
    Protected(RuleFloor),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidateSelectorProblem {
    Unknown,
    ConflictsWithProduct,
}

#[derive(Debug, Eq, PartialEq)]
pub enum RuleCandidateError {
    AuthorityUnavailable,
    Selector {
        id: ProjectRuleId,
        problem: CandidateSelectorProblem,
    },
}

#[derive(Debug, Eq, PartialEq)]
struct ProductRuleAuthority {
    product_policy: Digest,
    principal: RuleAuthorityVersion,
}

pub struct CurrentProductRuleFacts {
    authority: ProductRuleAuthority,
    floors: BTreeMap<ProjectRuleSelector, RuleFloor>,
}

impl CurrentProductRuleFacts {
    pub fn version(&self) -> (&Digest, &RuleAuthorityVersion) {
        (&self.authority.product_policy, &self.authority.principal)
    }
}

#[derive(Debug, Eq, PartialEq)]
struct CheckedRule {
    product_floor: RuleFloor,
    effective: RuleFloor,
}

#[derive(Debug, Eq, PartialEq)]
pub struct CheckedRuleCandidate {
    authority: ProductRuleAuthority,
    rules: BTreeMap<ProjectRuleSelector, CheckedRule>,
}

impl CheckedRuleCandidate {
    pub fn check(
        draft: &ProjectRuleDraft,
        current: Option<&CurrentProductRuleFacts>,
    ) -> Result<Self, RuleCandidateError> {
        let current = current
            .filter(|facts| facts.authority.principal.epoch != 0)
            .ok_or(RuleCandidateError::AuthorityUnavailable)?;
        let mut rules = BTreeMap::new();
        for rule in draft.rules() {
            let selector = rule.selector();
            let floor = current.floors.get(selector).copied();
            let effective =
                review_project_selector!(floor, rule.restriction()).map_err(|problem| {
                    RuleCandidateError::Selector {
                        id: rule.id().clone(),
                        problem,
                    }
                })?;
            let product_floor = floor.ok_or(RuleCandidateError::AuthorityUnavailable)?;
            rules.insert(
                selector.clone(),
                CheckedRule {
                    product_floor,
                    effective,
                },
            );
        }
        Ok(Self {
            authority: ProductRuleAuthority {
                product_policy: current.authority.product_policy.clone(),
                principal: current.authority.principal.clone(),
            },
            rules,
        })
    }

    pub fn evaluate(
        &self,
        effect: Effect,
        selector: Option<&ProjectRuleSelector>,
        current: Option<&CurrentProductRuleFacts>,
    ) -> CandidateRuleDecision {
        let expected = protected_rule_effect!(effect);
        let exact_selector = selector.is_some_and(|selector| Some(selector.effect()) == expected);
        let floor = current
            .zip(selector)
            .and_then(|(facts, selector)| facts.floors.get(selector))
            .copied();
        let checked = selector
            .and_then(|selector| self.rules.get(selector))
            .map(|record| (floor == Some(record.product_floor), record.effective));
        let policy_current = current.is_some_and(|facts| facts.authority == self.authority);
        checked_effect_decision!(effect, exact_selector, policy_current, floor, checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::governance::project_rule_draft::ProjectRule;

    fn selector(effect: ProjectRuleEffect, destination: Option<&str>) -> ProjectRuleSelector {
        ProjectRuleSelector::new(
            effect,
            "sample-resource".parse().unwrap(),
            destination.map(|value| value.parse().unwrap()),
        )
        .unwrap()
    }

    fn product(
        policy: &str,
        epoch: u64,
        authority: &str,
        floors: impl IntoIterator<Item = (ProjectRuleSelector, RuleFloor)>,
    ) -> CurrentProductRuleFacts {
        CurrentProductRuleFacts {
            authority: ProductRuleAuthority {
                product_policy: Digest::sha256_bytes(policy.as_bytes()),
                principal: RuleAuthorityVersion {
                    epoch,
                    snapshot: Digest::sha256_bytes(authority.as_bytes()),
                },
            },
            floors: floors.into_iter().collect(),
        }
    }

    #[test]
    fn sealed_identity_reports_exact_product_policy_and_authority_version() {
        let first = product("policy", 9, "authority", []);
        let next = product("policy", 10, "authority", []);
        let changed_policy = product("other-policy", 9, "authority", []);
        let changed_principal = product("policy", 9, "other-authority", []);
        assert_eq!(
            first.version(),
            (
                &Digest::sha256_bytes(b"policy"),
                &RuleAuthorityVersion {
                    epoch: 9,
                    snapshot: Digest::sha256_bytes(b"authority"),
                }
            ),
        );
        assert_ne!(first.version(), next.version());
        assert_ne!(first.version(), changed_policy.version());
        assert_ne!(first.version(), changed_principal.version());
    }

    #[test]
    fn concrete_rules_require_exact_product_authority_and_preserve_the_floor_at_effect() {
        let export = selector(ProjectRuleEffect::Export, Some("approved-receiver"));
        let write = selector(ProjectRuleEffect::Write, None);
        let unlisted = selector(ProjectRuleEffect::Export, Some("different-receiver"));
        let unknown = selector(ProjectRuleEffect::Export, Some("unverified-receiver"));
        let draft = ProjectRuleDraft::new(vec![
            ProjectRule::new(
                "export-review".parse().unwrap(),
                export.clone(),
                ProjectRuleRestriction::RequireReview,
            ),
            ProjectRule::new(
                "write-deny".parse().unwrap(),
                write.clone(),
                ProjectRuleRestriction::Deny,
            ),
        ])
        .unwrap();
        let ordinary = [
            (write.clone(), RuleFloor::Allow),
            (unlisted.clone(), RuleFloor::Deny),
        ];
        let with_export = |floor| {
            ordinary
                .clone()
                .into_iter()
                .chain([(export.clone(), floor)])
        };
        let missing = product("policy", 1, "current", ordinary.clone());
        let conflict = product("policy", 1, "current", with_export(RuleFloor::Deny));
        let current = product(
            "policy",
            1,
            "current",
            with_export(RuleFloor::RequireReview),
        );
        assert_eq!(
            CheckedRuleCandidate::check(&draft, None).unwrap_err(),
            RuleCandidateError::AuthorityUnavailable
        );
        for (facts, problem) in [
            (&missing, CandidateSelectorProblem::Unknown),
            (&conflict, CandidateSelectorProblem::ConflictsWithProduct),
        ] {
            assert_eq!(
                CheckedRuleCandidate::check(&draft, Some(facts)).unwrap_err(),
                RuleCandidateError::Selector {
                    id: "export-review".parse().unwrap(),
                    problem
                },
            );
        }
        let candidate = CheckedRuleCandidate::check(&draft, Some(&current)).unwrap();
        use CandidateRuleDecision::{Independent, Protected, Unavailable};
        assert_eq!(
            candidate.evaluate(Effect::Export, Some(&export), Some(&current)),
            Protected(RuleFloor::RequireReview)
        );
        assert_eq!(
            candidate.evaluate(Effect::Write, Some(&write), Some(&current)),
            Protected(RuleFloor::Deny)
        );
        assert_eq!(
            candidate.evaluate(Effect::Export, Some(&unlisted), Some(&current)),
            Protected(RuleFloor::Deny)
        );
        assert_eq!(
            candidate.evaluate(Effect::Export, Some(&export), Some(&conflict)),
            Unavailable
        );
        assert_eq!(
            candidate.evaluate(Effect::Export, Some(&unknown), Some(&current)),
            Unavailable
        );
        assert_eq!(
            candidate.evaluate(Effect::Unknown, Some(&export), Some(&current)),
            Unavailable
        );
        assert_eq!(
            candidate.evaluate(Effect::Delete, Some(&write), Some(&current)),
            Unavailable
        );
        assert_eq!(
            candidate.evaluate(Effect::Independent, None, None),
            Independent
        );
        for (policy, epoch, authority) in [
            ("changed-policy", 1, "current"),
            ("policy", 2, "current"),
            ("policy", 1, "new-same-epoch-authority"),
        ] {
            let drifted = product(
                policy,
                epoch,
                authority,
                with_export(RuleFloor::RequireReview),
            );
            assert_eq!(
                candidate.evaluate(Effect::Export, Some(&export), Some(&drifted)),
                Unavailable
            );
        }
        let empty_authority = product(
            "policy",
            0,
            "current",
            with_export(RuleFloor::RequireReview),
        );
        assert_eq!(
            CheckedRuleCandidate::check(&draft, Some(&empty_authority)).unwrap_err(),
            RuleCandidateError::AuthorityUnavailable
        );
    }
}

pub mod acceptance_cases;

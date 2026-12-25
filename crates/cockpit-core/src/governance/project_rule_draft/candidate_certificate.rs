use super::{
    ProjectRuleDraft, ProjectRuleEffect, ProjectRuleId, ProjectRuleRestriction,
    ProjectRuleSelector,
    candidate_certificate_rule::{
        checked_effect_decision, checked_product_authority_matches, checked_rule_selection,
        checked_selector_effect_matches, checked_selector_observation, protected_rule_effect,
        restriction_floor, review_project_selector, reviewed_rule_record,
    },
};
use crate::{
    Digest,
    governance::{
        governance_assurance::Effect, governance_rule_change::RuleAuthorityVersion,
        object_execution::selector_lookup_rule::exact_project_selector_matches,
    },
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
            let floor = checked_selector_observation!(
                Some(selector),
                current.floors.get_key_value(selector)
            )
            .map_err(|_| RuleCandidateError::AuthorityUnavailable)?
            .copied();
            let record = reviewed_rule_record!(floor, rule.restriction())
                .map_err(|problem| RuleCandidateError::Selector {
                    id: rule.id().clone(),
                    problem,
                })?
                .ok_or(RuleCandidateError::AuthorityUnavailable)?;
            rules.insert(selector.clone(), record);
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
        let exact_selector = selector
            .is_some_and(|selector| checked_selector_effect_matches!(expected, selector.effect()));
        let floor_observation = checked_selector_observation!(
            selector,
            current
                .zip(selector)
                .and_then(|(facts, selector)| facts.floors.get_key_value(selector))
        );
        let rule_observation = checked_selector_observation!(
            selector,
            selector.and_then(|selector| self.rules.get_key_value(selector))
        );
        let exact_observations = floor_observation.is_ok() && rule_observation.is_ok();
        let floor = floor_observation.ok().flatten().copied();
        let checked = checked_rule_selection!(floor, rule_observation.ok().flatten());
        let policy_current = exact_observations
            && checked_product_authority_matches!(
                current.map(|facts| &facts.authority),
                &self.authority
            );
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
    fn constructed_checked_rule_record_never_lowers_exact_product_floor() {
        let selector = selector(ProjectRuleEffect::Write, None);
        for product_floor in [RuleFloor::Allow, RuleFloor::RequireReview, RuleFloor::Deny] {
            for restriction in [
                ProjectRuleRestriction::RequireReview,
                ProjectRuleRestriction::Deny,
            ] {
                let draft = ProjectRuleDraft::new(vec![ProjectRule::new(
                    "write-rule".parse().unwrap(),
                    selector.clone(),
                    restriction,
                )])
                .unwrap();
                let facts = product(
                    "policy",
                    1,
                    "authority",
                    [(selector.clone(), product_floor)],
                );
                let candidate = CheckedRuleCandidate::check(&draft, Some(&facts));
                if product_floor == RuleFloor::Deny
                    && restriction == ProjectRuleRestriction::RequireReview
                {
                    assert_eq!(
                        candidate.unwrap_err(),
                        RuleCandidateError::Selector {
                            id: "write-rule".parse().unwrap(),
                            problem: CandidateSelectorProblem::ConflictsWithProduct,
                        }
                    );
                } else {
                    let candidate = candidate.unwrap();
                    let expected = match restriction {
                        ProjectRuleRestriction::Deny => RuleFloor::Deny,
                        ProjectRuleRestriction::RequireReview => RuleFloor::RequireReview,
                    };
                    let record = candidate.rules.get(&selector).unwrap();
                    assert_eq!(record.product_floor, product_floor);
                    assert_eq!(record.effective, expected);
                    assert_eq!(
                        candidate.evaluate(Effect::Write, Some(&selector), Some(&facts)),
                        CandidateRuleDecision::Protected(expected)
                    );
                }
            }
        }
    }

    #[test]
    fn candidate_lookup_keeps_actual_target_destination_and_floor_independent() {
        let exact = ProjectRuleSelector::new(
            ProjectRuleEffect::Export,
            "resource-a".parse().unwrap(),
            Some("receiver-a".parse().unwrap()),
        )
        .unwrap();
        let other_target = ProjectRuleSelector::new(
            ProjectRuleEffect::Export,
            "resource-b".parse().unwrap(),
            Some("receiver-a".parse().unwrap()),
        )
        .unwrap();
        let other_destination = ProjectRuleSelector::new(
            ProjectRuleEffect::Export,
            "resource-a".parse().unwrap(),
            Some("receiver-b".parse().unwrap()),
        )
        .unwrap();
        let draft = ProjectRuleDraft::new(vec![ProjectRule::new(
            "export-deny".parse().unwrap(),
            exact.clone(),
            ProjectRuleRestriction::Deny,
        )])
        .unwrap();
        let current = product(
            "policy",
            7,
            "authority",
            [
                (exact.clone(), RuleFloor::RequireReview),
                (other_target.clone(), RuleFloor::Allow),
                (other_destination.clone(), RuleFloor::RequireReview),
            ],
        );
        let mut checked = CheckedRuleCandidate::check(&draft, Some(&current)).unwrap();
        use CandidateRuleDecision::{Protected, Unavailable};
        assert_eq!(
            checked.evaluate(Effect::Export, Some(&exact), Some(&current)),
            Protected(RuleFloor::Deny)
        );
        assert_eq!(
            checked.evaluate(Effect::Export, Some(&other_target), Some(&current)),
            Protected(RuleFloor::Allow)
        );
        assert_eq!(
            checked.evaluate(Effect::Export, Some(&other_destination), Some(&current)),
            Protected(RuleFloor::RequireReview)
        );
        checked.rules.get_mut(&exact).unwrap().effective = RuleFloor::Allow;
        assert_eq!(
            checked.evaluate(Effect::Export, Some(&exact), Some(&current)),
            Unavailable
        );
        checked.authority.principal.epoch = 0;
        let zero = product(
            "policy",
            0,
            "authority",
            [(exact.clone(), RuleFloor::Allow)],
        );
        assert_eq!(
            checked.evaluate(Effect::Export, Some(&exact), Some(&zero)),
            Unavailable
        );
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

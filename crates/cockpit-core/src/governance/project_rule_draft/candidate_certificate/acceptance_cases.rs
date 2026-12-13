use super::super::{
    ProjectRule,
    candidate_certificate_rule::{restriction_floor, review_project_selector},
};
use super::{
    CandidateRuleDecision, CandidateSelectorProblem, CheckedRuleCandidate, CurrentProductRuleFacts,
    Effect, ProjectRuleDraft, ProjectRuleEffect, ProjectRuleId, ProjectRuleRestriction,
    RuleCandidateError, RuleFloor,
};
use std::collections::BTreeMap;

#[path = "acceptance_case_rule.rs"]
mod acceptance_case_rule;
use acceptance_case_rule::{
    configured_publication_case, required_case_agrees, targets_reserved_rule_maintenance,
};

pub const RULE_MAINTENANCE_EFFECT: &str = "rule_maintenance";

pub fn is_reserved_rule_maintenance_selector(
    effect: &str,
    target: &str,
    destination: Option<&str>,
) -> bool {
    let reserved = |value| matches!(value, "rule-maintenance" | RULE_MAINTENANCE_EFFECT);
    targets_reserved_rule_maintenance!(
        reserved(effect),
        reserved(target),
        destination.is_some_and(reserved)
    )
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CaseScenario {
    ExactSelector,
    WrongEffect,
    MissingAuthority,
}

impl CaseScenario {
    const REQUIRED: [Self; 3] = [
        Self::ExactSelector,
        Self::WrongEffect,
        Self::MissingAuthority,
    ];
    pub const REQUIRED_COUNT: usize = Self::REQUIRED.len();
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaseOutcome {
    Denied,
    ReviewRequired,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleAcceptanceCase {
    pub rule_id: ProjectRuleId,
    pub scenario: CaseScenario,
    pub expect: CaseOutcome,
}

#[derive(Debug, Eq, PartialEq)]
pub enum RuleAcceptanceError {
    Candidate(RuleCandidateError),
    DuplicateCase(ProjectRuleId, CaseScenario),
    MissingCase(ProjectRuleId, CaseScenario),
    UnknownRule(ProjectRuleId),
    CaseDisagrees(ProjectRuleId, CaseScenario),
}

#[derive(Debug, Eq, PartialEq)]
pub struct CheckedRuleAcceptance {
    verified_cases: usize,
}

impl CheckedRuleAcceptance {
    pub fn verified_cases(&self) -> usize {
        self.verified_cases
    }

    pub fn check(
        draft: &ProjectRuleDraft,
        cases: &[RuleAcceptanceCase],
        policy: Option<&CurrentProductRuleFacts>,
    ) -> Result<Self, RuleAcceptanceError> {
        let candidate =
            CheckedRuleCandidate::check(draft, policy).map_err(RuleAcceptanceError::Candidate)?;
        Self::check_observations(draft, cases, |rule, effect, scope_is_current| {
            candidate.evaluate(
                effect,
                Some(rule.selector()),
                policy.filter(|_| scope_is_current),
            )
        })
    }

    pub fn review_configured_publication(
        draft: &ProjectRuleDraft,
        cases: &[RuleAcceptanceCase],
    ) -> Result<Self, RuleAcceptanceError> {
        let configured_publication = super::super::ProjectRuleSelector::configured_publication();
        let mut floors = BTreeMap::new();
        for rule in draft.rules() {
            let configured_publish = rule.selector() == &configured_publication;
            let floor = review_project_selector!(
                configured_publish.then_some(RuleFloor::RequireReview),
                rule.restriction()
            )
            .map_err(|problem| {
                RuleAcceptanceError::Candidate(RuleCandidateError::Selector {
                    id: rule.id().clone(),
                    problem,
                })
            })?;
            floors.insert(rule.id(), floor);
        }
        Self::check_observations(draft, cases, |rule, effect, scope_is_current| {
            configured_publication_case!(
                effect == Effect::Publish,
                scope_is_current,
                floors
                    .get(rule.id())
                    .copied()
                    .map(CandidateRuleDecision::Protected),
                CandidateRuleDecision::Unavailable
            )
        })
    }

    fn check_observations(
        draft: &ProjectRuleDraft,
        cases: &[RuleAcceptanceCase],
        observe: impl Fn(&ProjectRule, Effect, bool) -> CandidateRuleDecision,
    ) -> Result<Self, RuleAcceptanceError> {
        use RuleAcceptanceError::*;
        let mut remaining = BTreeMap::new();
        for case in cases {
            if remaining
                .insert((&case.rule_id, case.scenario), case.expect)
                .is_some()
            {
                return Err(DuplicateCase(case.rule_id.clone(), case.scenario));
            }
        }
        let mut verified_cases = 0;
        for rule in draft.rules() {
            let selector = rule.selector();
            let effect = actual_effect(selector.effect());
            for scenario in CaseScenario::REQUIRED {
                let declared = remaining
                    .remove(&(rule.id(), scenario))
                    .ok_or_else(|| MissingCase(rule.id().clone(), scenario))?;
                let (required, actual) = match scenario {
                    CaseScenario::ExactSelector => (
                        match rule.restriction() {
                            ProjectRuleRestriction::Deny => CaseOutcome::Denied,
                            ProjectRuleRestriction::RequireReview => CaseOutcome::ReviewRequired,
                        },
                        observe(rule, effect, true),
                    ),
                    CaseScenario::WrongEffect => (
                        CaseOutcome::Unavailable,
                        observe(
                            rule,
                            if effect == Effect::Write {
                                Effect::Delete
                            } else {
                                Effect::Write
                            },
                            true,
                        ),
                    ),
                    CaseScenario::MissingAuthority => {
                        (CaseOutcome::Unavailable, observe(rule, effect, false))
                    }
                };
                if !required_case_agrees!(required, declared, observed_case(actual)) {
                    return Err(CaseDisagrees(rule.id().clone(), scenario));
                }
                verified_cases += 1;
            }
        }
        if let Some(((id, _), _)) = remaining.into_iter().next() {
            return Err(UnknownRule(id.clone()));
        }
        Ok(Self { verified_cases })
    }
}

fn actual_effect(effect: ProjectRuleEffect) -> Effect {
    match effect {
        ProjectRuleEffect::ReadProtected => Effect::ReadProtected,
        ProjectRuleEffect::Write => Effect::Write,
        ProjectRuleEffect::Export => Effect::Export,
        ProjectRuleEffect::Publish => Effect::Publish,
        ProjectRuleEffect::Delete => Effect::Delete,
    }
}

fn observed_case(actual: CandidateRuleDecision) -> Option<CaseOutcome> {
    match actual {
        CandidateRuleDecision::Protected(RuleFloor::Deny) => Some(CaseOutcome::Denied),
        CandidateRuleDecision::Protected(RuleFloor::RequireReview) => {
            Some(CaseOutcome::ReviewRequired)
        }
        CandidateRuleDecision::Unavailable => Some(CaseOutcome::Unavailable),
        CandidateRuleDecision::Protected(RuleFloor::Allow) | CandidateRuleDecision::Independent => {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Digest, ProductRuleAuthority, RuleAuthorityVersion};
    use super::*;
    use crate::governance::project_rule_draft::{ProjectRule, ProjectRuleSelector};

    #[test]
    fn configured_publication_read_only_review_checks_the_fixed_scope_and_actual_cases() {
        assert!(is_reserved_rule_maintenance_selector(
            "rule_maintenance",
            "repository-revision",
            Some("configured-branch")
        ));
        assert!(is_reserved_rule_maintenance_selector(
            "publish",
            "rule-maintenance",
            Some("configured-branch")
        ));
        assert!(is_reserved_rule_maintenance_selector(
            "publish",
            "repository-revision",
            Some("rule-maintenance")
        ));
        assert!(!is_reserved_rule_maintenance_selector(
            "publish",
            "repository-revision",
            Some("configured-branch")
        ));

        let id: ProjectRuleId = "publish-rule".parse().unwrap();
        let draft_with = |effect, target: &str, destination: Option<&str>| {
            ProjectRuleDraft::new(vec![ProjectRule::new(
                id.clone(),
                ProjectRuleSelector::new(
                    effect,
                    target.parse().unwrap(),
                    destination.map(|name| name.parse().unwrap()),
                )
                .unwrap(),
                ProjectRuleRestriction::Deny,
            )])
            .unwrap()
        };
        let mut cases = CaseScenario::REQUIRED.map(|scenario| RuleAcceptanceCase {
            rule_id: id.clone(),
            scenario,
            expect: if scenario == CaseScenario::ExactSelector {
                CaseOutcome::Denied
            } else {
                CaseOutcome::Unavailable
            },
        });
        let valid = draft_with(
            ProjectRuleEffect::Publish,
            "repository-revision",
            Some("configured-branch"),
        );
        assert_eq!(
            CheckedRuleAcceptance::review_configured_publication(&valid, &cases)
                .unwrap()
                .verified_cases(),
            3
        );
        for (effect, target, destination) in [
            (
                ProjectRuleEffect::Export,
                "repository-revision",
                Some("configured-branch"),
            ),
            (
                ProjectRuleEffect::Publish,
                "other-revision",
                Some("configured-branch"),
            ),
            (
                ProjectRuleEffect::Publish,
                "repository-revision",
                Some("arbitrary-branch"),
            ),
        ] {
            assert!(
                matches!(
                    CheckedRuleAcceptance::review_configured_publication(
                        &draft_with(effect, target, destination),
                        &cases
                    ),
                    Err(RuleAcceptanceError::Candidate(
                        RuleCandidateError::Selector { .. }
                    ))
                ),
                "{effect:?} {target} {destination:?}"
            );
        }
        cases[0].expect = CaseOutcome::ReviewRequired;
        assert_eq!(
            CheckedRuleAcceptance::review_configured_publication(&valid, &cases).unwrap_err(),
            RuleAcceptanceError::CaseDisagrees(id, CaseScenario::ExactSelector)
        );
    }

    #[test]
    fn every_rule_requires_real_positive_and_negative_cases_and_trusted_facts() {
        let id: ProjectRuleId = "protect-write".parse().unwrap();
        let selector =
            ProjectRuleSelector::new(ProjectRuleEffect::Write, "resource".parse().unwrap(), None)
                .unwrap();
        let draft = ProjectRuleDraft::new(vec![ProjectRule::new(
            id.clone(),
            selector.clone(),
            ProjectRuleRestriction::Deny,
        )])
        .unwrap();
        let facts = CurrentProductRuleFacts {
            authority: ProductRuleAuthority {
                product_policy: Digest::sha256_bytes(b"policy"),
                principal: RuleAuthorityVersion {
                    epoch: 1,
                    snapshot: Digest::sha256_bytes(b"snapshot"),
                },
            },
            floors: BTreeMap::from([(selector, RuleFloor::Allow)]),
        };
        let mut cases = CaseScenario::REQUIRED.map(|scenario| RuleAcceptanceCase {
            rule_id: id.clone(),
            scenario,
            expect: if scenario == CaseScenario::ExactSelector {
                CaseOutcome::Denied
            } else {
                CaseOutcome::Unavailable
            },
        });
        assert_eq!(
            CheckedRuleAcceptance::check(&draft, &cases, Some(&facts))
                .unwrap()
                .verified_cases(),
            3
        );
        assert_eq!(
            CheckedRuleAcceptance::check(&draft, &cases, None).unwrap_err(),
            RuleAcceptanceError::Candidate(RuleCandidateError::AuthorityUnavailable)
        );
        assert_eq!(
            CheckedRuleAcceptance::check(&draft, &cases[..2], Some(&facts)).unwrap_err(),
            RuleAcceptanceError::MissingCase(id.clone(), CaseScenario::MissingAuthority)
        );
        cases[1].expect = CaseOutcome::Denied;
        assert_eq!(
            CheckedRuleAcceptance::check(&draft, &cases, Some(&facts)).unwrap_err(),
            RuleAcceptanceError::CaseDisagrees(id.clone(), CaseScenario::WrongEffect)
        );
        cases[1].expect = CaseOutcome::Unavailable;
        let mut extra = cases.to_vec();
        extra.push(cases[0].clone());
        assert_eq!(
            CheckedRuleAcceptance::check(&draft, &extra, Some(&facts)).unwrap_err(),
            RuleAcceptanceError::DuplicateCase(id, CaseScenario::ExactSelector)
        );
        extra[3].rule_id = "not-a-rule".parse().unwrap();
        assert_eq!(
            CheckedRuleAcceptance::check(&draft, &extra, Some(&facts)).unwrap_err(),
            RuleAcceptanceError::UnknownRule("not-a-rule".parse().unwrap())
        );
    }
}

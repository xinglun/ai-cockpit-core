use super::super::configured_publication_selector_rule::{
    configured_publication_destination, configured_publication_target,
};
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
    acceptance_case_has_scope, accepted_case_count, configured_publication_case,
    configured_publication_identity, duplicate_acceptance_case, required_acceptance_scenarios,
    required_case_agrees, required_case_inputs, reserved_rule_token,
    rule_maintenance_underscore_bytes, targets_reserved_rule_maintenance,
};

pub const RULE_MAINTENANCE_EFFECT: &str =
    match std::str::from_utf8(rule_maintenance_underscore_bytes!()) {
        Ok(token) => token,
        Err(_) => panic!("invalid reserved rule token"),
    };

pub fn is_reserved_rule_maintenance_selector(
    effect: &str,
    target: &str,
    destination: Option<&str>,
) -> bool {
    targets_reserved_rule_maintenance!(
        reserved_rule_token!(effect.as_bytes()),
        reserved_rule_token!(target.as_bytes()),
        destination.is_some_and(|value| reserved_rule_token!(value.as_bytes()))
    )
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CaseScenario {
    ExactSelector,
    WrongEffect,
    MissingAuthority,
}

impl CaseScenario {
    const REQUIRED: [Self; 3] = required_acceptance_scenarios!();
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
        Self::check_observations(draft, cases, |rule, effect, scenario| {
            candidate.evaluate(
                effect,
                Some(rule.selector()),
                policy.filter(|_| acceptance_case_has_scope!(scenario)),
            )
        })
    }

    pub fn review_configured_publication(
        draft: &ProjectRuleDraft,
        cases: &[RuleAcceptanceCase],
    ) -> Result<Self, RuleAcceptanceError> {
        let mut floors = BTreeMap::new();
        for rule in draft.rules() {
            let selector = rule.selector();
            let configured_publish = configured_publication_identity!(
                selector.effect(),
                selector.target().as_str(),
                selector.destination().map(|value| value.as_str())
            );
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
        Self::check_observations(draft, cases, |rule, effect, scenario| {
            configured_publication_case!(
                effect,
                scenario,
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
        observe: impl Fn(&ProjectRule, Effect, CaseScenario) -> CandidateRuleDecision,
    ) -> Result<Self, RuleAcceptanceError> {
        use RuleAcceptanceError::*;
        let mut remaining = BTreeMap::new();
        for case in cases {
            if duplicate_acceptance_case!(
                remaining.insert((&case.rule_id, case.scenario), case.expect)
            ) {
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
                let (required, observed_effect) =
                    required_case_inputs!(scenario, rule.restriction(), effect);
                let actual = observe(rule, observed_effect, scenario);
                verified_cases =
                    accepted_case_count!(required, declared, observed_case(actual), verified_cases)
                        .ok_or_else(|| CaseDisagrees(rule.id().clone(), scenario))?;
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
    fn reserved_maintenance_aliases_match_every_actual_selector_field_exactly() {
        for token in [
            "rule_maintenance",
            "rule-maintenance",
            "rule-maintenance-extra",
            "Rule-maintenance",
            "rule_maintenance ",
            "ordinary",
        ] {
            let expected = matches!(token, "rule_maintenance" | "rule-maintenance");
            assert_eq!(
                is_reserved_rule_maintenance_selector(token, "ordinary", None),
                expected
            );
            assert_eq!(
                is_reserved_rule_maintenance_selector("ordinary", token, None),
                expected
            );
            assert_eq!(
                is_reserved_rule_maintenance_selector("ordinary", "ordinary", Some(token)),
                expected
            );
        }
    }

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
    #[test]
    fn complete_receipt_covers_each_rule_and_scenario_once_independent_of_case_order() {
        let write =
            ProjectRuleSelector::new(ProjectRuleEffect::Write, "resource".parse().unwrap(), None)
                .unwrap();
        let delete =
            ProjectRuleSelector::new(ProjectRuleEffect::Delete, "resource".parse().unwrap(), None)
                .unwrap();
        let write_id: ProjectRuleId = "write-rule".parse().unwrap();
        let delete_id: ProjectRuleId = "delete-rule".parse().unwrap();
        let draft = ProjectRuleDraft::new(vec![
            ProjectRule::new(
                write_id.clone(),
                write.clone(),
                ProjectRuleRestriction::Deny,
            ),
            ProjectRule::new(
                delete_id.clone(),
                delete.clone(),
                ProjectRuleRestriction::RequireReview,
            ),
        ])
        .unwrap();
        let facts = CurrentProductRuleFacts {
            authority: ProductRuleAuthority {
                product_policy: Digest::sha256_bytes(b"policy"),
                principal: RuleAuthorityVersion {
                    epoch: 1,
                    snapshot: Digest::sha256_bytes(b"snapshot"),
                },
            },
            floors: BTreeMap::from([(write, RuleFloor::Allow), (delete, RuleFloor::Allow)]),
        };
        let mut cases = vec![];
        for (id, exact) in [
            (write_id.clone(), CaseOutcome::Denied),
            (delete_id.clone(), CaseOutcome::ReviewRequired),
        ] {
            for scenario in CaseScenario::REQUIRED {
                cases.push(RuleAcceptanceCase {
                    rule_id: id.clone(),
                    scenario,
                    expect: if scenario == CaseScenario::ExactSelector {
                        exact
                    } else {
                        CaseOutcome::Unavailable
                    },
                });
            }
        }
        for _ in 0..cases.len() {
            assert_eq!(
                CheckedRuleAcceptance::check(&draft, &cases, Some(&facts))
                    .unwrap()
                    .verified_cases(),
                6
            );
            cases.rotate_left(1);
        }
        let removed = cases.remove(0);
        assert!(matches!(
            CheckedRuleAcceptance::check(&draft, &cases, Some(&facts)),
            Err(RuleAcceptanceError::MissingCase(_, _))
        ));
        cases.push(removed.clone());
        cases.push(removed);
        assert!(matches!(
            CheckedRuleAcceptance::check(&draft, &cases, Some(&facts)),
            Err(RuleAcceptanceError::DuplicateCase(_, _))
        ));
        cases.pop();
        cases.push(RuleAcceptanceCase {
            rule_id: "foreign-rule".parse().unwrap(),
            scenario: CaseScenario::ExactSelector,
            expect: CaseOutcome::Denied,
        });
        assert!(matches!(
            CheckedRuleAcceptance::check(&draft, &cases, Some(&facts)),
            Err(RuleAcceptanceError::UnknownRule(_))
        ));
        cases.pop();
        cases
            .iter_mut()
            .find(|case| case.rule_id == delete_id && case.scenario == CaseScenario::ExactSelector)
            .unwrap()
            .expect = CaseOutcome::Denied;
        assert_eq!(
            CheckedRuleAcceptance::check(&draft, &cases, Some(&facts)).unwrap_err(),
            RuleAcceptanceError::CaseDisagrees(delete_id, CaseScenario::ExactSelector)
        );
    }
}

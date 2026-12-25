use super::{
    MAX_DRAFT_RULES, ProjectRuleDraft, ProjectRuleDraftError, RuleConfig, decode_draft_config,
    decode_rules,
};
use cockpit_core::{
    Digest,
    governance::governance_rule_change::{RuleAuthorityVersion, RuleChangeBinding},
    governance::project_rule_draft::candidate_certificate::{
        CurrentProductRuleFacts, RuleCandidateError,
        acceptance_cases::{
            CaseOutcome, CaseScenario, CheckedRuleAcceptance, RuleAcceptanceCase,
            RuleAcceptanceError,
        },
    },
};
use serde::Deserialize;
use thiserror::Error;

mod publication_budget;
use publication_budget::BudgetConfig;
pub(crate) use publication_budget::review_budget_transition;
pub use publication_budget::{ConfiguredPublicationBudget, ConfiguredPublicationBudgetReview};

const REVIEW_SCHEMA: u32 = 2;
const MAX_CASES: usize = CaseScenario::REQUIRED_COUNT * MAX_DRAFT_RULES;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewConfig {
    schema_version: u32,
    rules: Vec<RuleConfig>,
    cases: Vec<CaseConfig>,
    publication_budget: Option<BudgetConfig>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseConfig {
    rule: String,
    scenario: WireScenario,
    expect: WireOutcome,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireScenario {
    ExactSelector,
    WrongEffect,
    MissingAuthority,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireOutcome {
    Denied,
    ReviewRequired,
    Unavailable,
}

#[derive(Debug, Eq, Error, PartialEq)]
pub enum ReviewCaseFormatError {
    #[error(transparent)]
    Draft(#[from] ProjectRuleDraftError),
    #[error("rules requiring concrete review must use project-rule schema 2 with explicit cases")]
    SchemaVersion,
    #[error("project rule cases exceed the {MAX_CASES}-case limit")]
    TooManyCases,
    #[error("case {position} must name a canonical rule identifier")]
    InvalidRuleId { position: usize },
    #[error(
        "publication_budget must declare one configured_rule_publication unit, a canonical parent origin, and distinct exact member grants"
    )]
    InvalidPublicationBudget,
    #[error(
        "rule maintenance is controlled by AI Cockpit; project rules can restrict ordinary publication, not the rule-maintenance action"
    )]
    ReservedRuleMaintenance,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ProjectRuleReviewCases {
    candidate_bytes: Digest,
    rules: ProjectRuleDraft,
    cases: Vec<RuleAcceptanceCase>,
    publication_budget: Option<ConfiguredPublicationBudget>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ExactProjectRuleAcceptance {
    candidate_bytes: Digest,
    cases: CheckedRuleAcceptance,
    product_policy: Digest,
    authority: RuleAuthorityVersion,
}

impl ExactProjectRuleAcceptance {
    pub fn candidate_bytes(&self) -> &Digest {
        &self.candidate_bytes
    }
    pub fn verified_cases(&self) -> usize {
        self.cases.verified_cases()
    }

    pub fn matches_rule_version(&self, current: &RuleChangeBinding) -> bool {
        self.candidate_bytes == current.candidate
            && self.product_policy == current.product_policy
            && self.authority == current.authority
    }
}

impl ProjectRuleReviewCases {
    pub fn parse_exact_candidate(bytes: &[u8]) -> Result<Self, ReviewCaseFormatError> {
        let parsed: ReviewConfig = decode_draft_config(bytes)?;
        if parsed.schema_version != REVIEW_SCHEMA {
            return Err(ReviewCaseFormatError::SchemaVersion);
        }
        if parsed.cases.len() > MAX_CASES {
            return Err(ReviewCaseFormatError::TooManyCases);
        }
        if parsed.rules.iter().any(|rule| {
            cockpit_core::governance::project_rule_draft::candidate_certificate::acceptance_cases::is_reserved_rule_maintenance_selector(
                &rule.effect, &rule.target, rule.destination.as_deref()
            )
        }) {
            return Err(ReviewCaseFormatError::ReservedRuleMaintenance);
        }
        let rules = decode_rules(parsed.rules)?;
        let publication_budget = parsed
            .publication_budget
            .map(|budget| {
                budget
                    .decode()
                    .ok_or(ReviewCaseFormatError::InvalidPublicationBudget)
            })
            .transpose()?;
        let cases = parsed
            .cases
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                Ok(RuleAcceptanceCase {
                    rule_id: item.rule.parse().map_err(|_| {
                        ReviewCaseFormatError::InvalidRuleId {
                            position: index + 1,
                        }
                    })?,
                    scenario: match item.scenario {
                        WireScenario::ExactSelector => CaseScenario::ExactSelector,
                        WireScenario::WrongEffect => CaseScenario::WrongEffect,
                        WireScenario::MissingAuthority => CaseScenario::MissingAuthority,
                    },
                    expect: match item.expect {
                        WireOutcome::Denied => CaseOutcome::Denied,
                        WireOutcome::ReviewRequired => CaseOutcome::ReviewRequired,
                        WireOutcome::Unavailable => CaseOutcome::Unavailable,
                    },
                })
            })
            .collect::<Result<_, ReviewCaseFormatError>>()?;
        Ok(Self {
            candidate_bytes: Digest::sha256_bytes(bytes),
            rules,
            cases,
            publication_budget,
        })
    }

    pub fn candidate_bytes(&self) -> &Digest {
        &self.candidate_bytes
    }

    pub(crate) fn publication_budget(&self) -> Option<&ConfiguredPublicationBudget> {
        self.publication_budget.as_ref()
    }

    pub fn rules(&self) -> &ProjectRuleDraft {
        &self.rules
    }

    pub(crate) fn check_configured_publication(
        &self,
    ) -> Result<CheckedRuleAcceptance, RuleAcceptanceError> {
        CheckedRuleAcceptance::review_configured_publication(&self.rules, &self.cases)
    }

    pub fn check(
        &self,
        policy: Option<&CurrentProductRuleFacts>,
    ) -> Result<ExactProjectRuleAcceptance, RuleAcceptanceError> {
        let facts = policy.ok_or(RuleAcceptanceError::Candidate(
            RuleCandidateError::AuthorityUnavailable,
        ))?;
        let cases = CheckedRuleAcceptance::check(&self.rules, &self.cases, Some(facts))?;
        let (product_policy, authority) = facts.version();
        Ok(ExactProjectRuleAcceptance {
            candidate_bytes: self.candidate_bytes.clone(),
            cases,
            product_policy: product_policy.clone(),
            authority: authority.clone(),
        })
    }
}

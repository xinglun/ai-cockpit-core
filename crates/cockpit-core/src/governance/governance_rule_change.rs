use crate::Digest;

mod rule;

use rule::{current_rule_write_block, first_rule_write_block, rule_change_permit};
pub(crate) use rule::{exact_rule_authority_lineage, same_rule_authority};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleChangeBinding {
    pub endpoint: Digest,
    pub parent: Option<Digest>,
    pub product_policy: Digest,
    pub candidate: Digest,
    pub authority: RuleAuthorityVersion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleAuthorityVersion {
    pub epoch: u64,
    pub snapshot: Digest,
}

impl RuleAuthorityVersion {
    pub fn matches_current(&self, current: &Self) -> bool {
        exact_rule_authority_lineage!(self, current)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleWriteState {
    Unknown,
    ObservedConflict,
    NeverPublished,
    Published(Digest),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationEvidence {
    Unverified,
    Verified,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleWriteFacts {
    pub endpoint: Digest,
    pub state: RuleWriteState,
    pub product_policy: Digest,
    pub candidate: Digest,
    pub authority: RuleAuthorityVersion,
    pub evidence: VerificationEvidence,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleChangeBlock {
    EndpointChanged,
    UnknownActiveState,
    ActiveParentChanged,
    ProductPolicyChanged,
    CandidateChanged,
    ReviewChanged,
    AuthorityChanged,
    EvidenceUnverified,
}

impl RuleChangeBinding {
    pub fn check_current_write_facts(&self, facts: &RuleWriteFacts) -> Result<(), RuleChangeBlock> {
        let blocked = current_rule_write_block!(self, facts);
        blocked.map_or(Ok(()), Err)
    }
}

/// Removing or relaxing a rule or its budget needs a recorded approval of
/// that exact change. Adding or tightening does not. A rejection always wins.
/// The submitting Agent's own assessment is not an input.
pub fn rule_change_permitted(
    removes_or_weakens: bool,
    relaxes_budget: bool,
    approved_exact_change: bool,
    rejected: bool,
) -> bool {
    rule_change_permit!(
        removes_or_weakens,
        relaxes_budget,
        approved_exact_change,
        rejected
    )
}

mod publication_budget;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfiguredPublicationBudgetReview {
    Unenrolled,
    EnrollmentUnavailable,
    PreviousOriginChanged,
}

pub fn review_optional_publication_budget(
    previous: Option<&Digest>,
    candidate: Option<&Digest>,
) -> ConfiguredPublicationBudgetReview {
    publication_budget::configured_budget_transition!(previous, candidate)
}

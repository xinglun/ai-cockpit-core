use crate::Digest;

mod rule;

use rule::{first_rule_write_block, same_rule_authority};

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

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleWriteState {
    Unknown,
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
        let same_parent = match &facts.state {
            RuleWriteState::Unknown => None,
            RuleWriteState::NeverPublished => Some(self.parent.is_none()),
            RuleWriteState::Published(actual) => Some(self.parent.as_ref() == Some(actual)),
        };
        let blocked = first_rule_write_block!(
            self.endpoint == facts.endpoint,
            same_parent,
            self.product_policy == facts.product_policy,
            self.candidate == facts.candidate,
            same_rule_authority!(
                self.authority.epoch,
                facts.authority.epoch,
                self.authority.snapshot == facts.authority.snapshot
            ),
            facts.evidence == VerificationEvidence::Verified
        );
        blocked.map_or(Ok(()), Err)
    }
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

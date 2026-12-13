use crate::governance::project_rule_draft::ProjectRuleDraftError;
use cockpit_core::governance::governance_rule_change::RuleChangeBlock;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WireStatus {
    Unsupported,
    InvalidFrame,
    BindingMismatch,
    InvalidRequest,
    AuthorizationUnavailable,
    Published,
    OriginalPublicationObserved,
    AwaitingObservation,
    Denied,
    Revoked,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WireReply<Revision> {
    pub(crate) status: WireStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<RuleSupervisorDenialReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) revision: Option<Revision>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleSupervisorDenialReason {
    EndpointChanged,
    ActiveStateUnknown,
    ActiveParentChanged,
    ProductPolicyChanged,
    CandidateChanged,
    ReviewChanged,
    AuthorityChanged,
    EvidenceUnverified,
    DraftTooLarge,
    DraftNotUtf8,
    InvalidDraftToml,
    UnsupportedDraftSchema,
    TooManyDraftRules,
    InvalidRule,
    DuplicateRuleId,
    DuplicateSelector,
}

impl From<RuleChangeBlock> for RuleSupervisorDenialReason {
    fn from(value: RuleChangeBlock) -> Self {
        match value {
            RuleChangeBlock::EndpointChanged => Self::EndpointChanged,
            RuleChangeBlock::UnknownActiveState => Self::ActiveStateUnknown,
            RuleChangeBlock::ActiveParentChanged => Self::ActiveParentChanged,
            RuleChangeBlock::ProductPolicyChanged => Self::ProductPolicyChanged,
            RuleChangeBlock::CandidateChanged => Self::CandidateChanged,
            RuleChangeBlock::ReviewChanged => Self::ReviewChanged,
            RuleChangeBlock::AuthorityChanged => Self::AuthorityChanged,
            RuleChangeBlock::EvidenceUnverified => Self::EvidenceUnverified,
        }
    }
}

impl From<&ProjectRuleDraftError> for RuleSupervisorDenialReason {
    fn from(value: &ProjectRuleDraftError) -> Self {
        match value {
            ProjectRuleDraftError::TooLarge { .. } => Self::DraftTooLarge,
            ProjectRuleDraftError::NonUtf8 => Self::DraftNotUtf8,
            ProjectRuleDraftError::InvalidToml { .. } => Self::InvalidDraftToml,
            ProjectRuleDraftError::SchemaVersion => Self::UnsupportedDraftSchema,
            ProjectRuleDraftError::TooManyRules { .. } => Self::TooManyDraftRules,
            ProjectRuleDraftError::Rule { .. } => Self::InvalidRule,
            ProjectRuleDraftError::DuplicateRuleId { .. } => Self::DuplicateRuleId,
            ProjectRuleDraftError::DuplicateSelector { .. } => Self::DuplicateSelector,
        }
    }
}

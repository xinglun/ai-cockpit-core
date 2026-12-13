use super::{
    PublicationResult, RulePublicationPort, RulePublicationRequest, inspect_rule_publication,
    publish_project_rules,
};
use cockpit_core::Digest;
use cockpit_core::governance::governance_rule_change::{RuleAuthorityVersion, RuleChangeBinding};
use serde::{Deserialize, Serialize};

pub(crate) const MAX_SUPERVISOR_REQUEST: usize = 128 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Publish {
        review: String,
        rules: String,
    },
    Inspect {
        operation: String,
    },
    Revoke {
        expected_epoch: u64,
        expected_snapshot: String,
    },
}

#[derive(Clone)]
pub struct VerifiedRulePublicationReview {
    pub binding: RuleChangeBinding,
    pub digest: Digest,
}

#[derive(Clone)]
pub struct VerifiedOriginalRulePublication {
    pub review: VerifiedRulePublicationReview,
    pub rules: Vec<u8>,
}

#[derive(Clone)]
pub struct VerifiedRuleRevocation {
    pub endpoint: Digest,
    pub expected: RuleAuthorityVersion,
}

pub trait AuthenticatedRuleSupervisorSession {
    fn authorize_publication(&self, review: &Digest) -> Option<VerifiedRulePublicationReview>;
    fn authorize_inspection(&self, operation: &Digest) -> Option<VerifiedOriginalRulePublication>;
    fn authorize_revocation(
        &self,
        expected: &RuleAuthorityVersion,
    ) -> Option<VerifiedRuleRevocation>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleRevocationOutcome {
    Recorded,
    Denied,
    AwaitingObservation,
}

pub trait RuleSupervisorRevocationPort {
    fn revoke_if_current(&mut self, approved: &VerifiedRuleRevocation) -> RuleRevocationOutcome;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleSupervisorResult {
    Unsupported,
    InvalidRequest,
    AuthorizationUnavailable,
    Publication(PublicationResult),
    Inspection(PublicationResult),
    Revocation(RuleRevocationOutcome),
}

pub fn dispatch_rule_supervisor(
    bytes: &[u8],
    session: Option<&dyn AuthenticatedRuleSupervisorSession>,
    publication: &mut impl RulePublicationPort,
    revocation: &mut impl RuleSupervisorRevocationPort,
) -> RuleSupervisorResult {
    use RuleSupervisorResult as Result;
    let Some(session) = session else {
        return Result::Unsupported;
    };
    if bytes.len() > MAX_SUPERVISOR_REQUEST {
        return Result::InvalidRequest;
    }
    let Ok(request) = serde_json::from_slice(bytes) else {
        return Result::InvalidRequest;
    };
    match request {
        Request::Publish { review, rules } => {
            let Ok(review) = review.parse::<Digest>() else {
                return Result::InvalidRequest;
            };
            let Some(approved) = session.authorize_publication(&review) else {
                return Result::AuthorizationUnavailable;
            };
            if approved.digest != review {
                return Result::AuthorizationUnavailable;
            }
            Result::Publication(publish_project_rules(
                publication,
                &RulePublicationRequest {
                    reviewed: &approved.binding,
                    review_digest: &approved.digest,
                    rules: rules.as_bytes(),
                },
            ))
        }
        Request::Inspect { operation } => {
            let Ok(operation) = operation.parse::<Digest>() else {
                return Result::InvalidRequest;
            };
            let Some(original) = session.authorize_inspection(&operation) else {
                return Result::AuthorizationUnavailable;
            };
            let request = RulePublicationRequest {
                reviewed: &original.review.binding,
                review_digest: &original.review.digest,
                rules: &original.rules,
            };
            if request.check_bytes().ok().as_ref() != Some(&operation) {
                return Result::AuthorizationUnavailable;
            }
            Result::Inspection(inspect_rule_publication(publication, &request))
        }
        Request::Revoke {
            expected_epoch,
            expected_snapshot,
        } => {
            let Ok(snapshot) = expected_snapshot.parse::<Digest>() else {
                return Result::InvalidRequest;
            };
            if expected_epoch == 0 {
                return Result::InvalidRequest;
            }
            let expected = RuleAuthorityVersion {
                epoch: expected_epoch,
                snapshot,
            };
            let Some(approved) = session.authorize_revocation(&expected) else {
                return Result::AuthorizationUnavailable;
            };
            if approved.expected != expected {
                return Result::AuthorizationUnavailable;
            }
            Result::Revocation(revocation.revoke_if_current(&approved))
        }
    }
}

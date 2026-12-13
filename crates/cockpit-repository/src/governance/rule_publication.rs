use cockpit_core::Digest;
use cockpit_core::governance::governance_rule_change::{
    RuleChangeBinding, RuleChangeBlock, RuleWriteFacts,
};

use super::project_rule_draft::{ProjectRuleDraftError, parse_project_rule_draft};

pub use crate::governance::runtime::{managed_review_evidence, ordinary_git, qualified_local};
pub(in crate::governance) mod rule;
pub mod runtime_port;
pub mod runtime_record;
pub mod supervisor_entry;

use rule::attempt_route;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CommitResult {
    Published(Digest),
    Refused(RuleChangeBlock),
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AttemptObservation {
    Absent,
    Observed(CommitResult),
    Unverifiable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttemptClaim {
    NewlyRecorded,
    AlreadyRecorded,
    Unverifiable,
}

pub(in crate::governance) enum AttemptRoute {
    CommitOnce,
    ObserveExisting,
    AwaitEvidence,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublicationResult {
    Published(Digest),
    Blocked(RuleChangeBlock),
    InvalidProjectDraft(ProjectRuleDraftError),
    AwaitingObservation,
}

enum CandidateRejection {
    Draft(ProjectRuleDraftError),
    BytesChanged,
}

pub struct RulePublicationRequest<'a> {
    pub reviewed: &'a RuleChangeBinding,
    pub review_digest: &'a Digest,
    pub rules: &'a [u8],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RulePrecommitObservation {
    pub facts: RuleWriteFacts,
    pub review_digest: Digest,
}

pub trait RulePublicationPort {
    fn observe_for_review(
        &mut self,
        request: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation>;

    fn claim_attempt(&mut self, operation: &Digest) -> AttemptClaim;

    fn commit_guarded(
        &mut self,
        operation: &Digest,
        request: &RulePublicationRequest<'_>,
        observed: &RulePrecommitObservation,
    ) -> CommitResult;

    fn observe_original_result(&mut self, operation: &Digest) -> AttemptObservation;
}

impl RulePublicationRequest<'_> {
    pub(crate) fn operation_id(&self) -> Digest {
        rule_publication_operation_id(self.reviewed, self.review_digest)
    }

    fn check_bytes(&self) -> Result<Digest, RuleChangeBlock> {
        if Digest::sha256_bytes(self.rules) != self.reviewed.candidate {
            Err(RuleChangeBlock::CandidateChanged)
        } else {
            Ok(self.operation_id())
        }
    }
}

pub(crate) fn rule_publication_operation_id(
    reviewed: &RuleChangeBinding,
    review_digest: &Digest,
) -> Digest {
    let mut data = b"ai-cockpit/rule-publication/v2".to_vec();
    for component in [
        Some(&reviewed.endpoint),
        reviewed.parent.as_ref(),
        Some(&reviewed.product_policy),
        Some(&reviewed.candidate),
        Some(review_digest),
        Some(&reviewed.authority.snapshot),
    ] {
        let bytes = component.map_or(&[][..], |digest| digest.as_str().as_bytes());
        data.extend_from_slice(&((bytes.len()) as u64).to_be_bytes());
        data.extend_from_slice(bytes);
    }
    data.extend_from_slice(&reviewed.authority.epoch.to_be_bytes());
    Digest::sha256_bytes(&data)
}

pub fn publish_project_rules(
    host: &mut impl RulePublicationPort,
    request: &RulePublicationRequest<'_>,
) -> PublicationResult {
    match rule::bind_candidate!(
        parse_project_rule_draft(request.rules),
        Digest::sha256_bytes(request.rules) == request.reviewed.candidate
    ) {
        Err(CandidateRejection::Draft(reason)) => {
            return PublicationResult::InvalidProjectDraft(reason);
        }
        Err(CandidateRejection::BytesChanged) => {
            return PublicationResult::Blocked(RuleChangeBlock::CandidateChanged);
        }
        Ok(()) => {}
    }
    let operation = request.operation_id();
    let initial_attempt = host.observe_original_result(&operation);
    if !matches!(initial_attempt, AttemptObservation::Absent) {
        return from_observation(initial_attempt);
    }
    let Some(observed) = host.observe_for_review(request) else {
        return PublicationResult::Blocked(RuleChangeBlock::EvidenceUnverified);
    };
    if !rule::same_review_receipt!(&observed.review_digest == request.review_digest) {
        return PublicationResult::Blocked(RuleChangeBlock::ReviewChanged);
    }
    if let Err(reason) = request.reviewed.check_current_write_facts(&observed.facts) {
        return PublicationResult::Blocked(reason);
    }
    match attempt_route!(host.claim_attempt(&operation)) {
        AttemptRoute::CommitOnce => {
            from_commit(host.commit_guarded(&operation, request, &observed))
        }
        AttemptRoute::ObserveExisting => from_observation(host.observe_original_result(&operation)),
        AttemptRoute::AwaitEvidence => PublicationResult::AwaitingObservation,
    }
}

pub fn inspect_rule_publication(
    host: &mut impl RulePublicationPort,
    request: &RulePublicationRequest<'_>,
) -> PublicationResult {
    match request.check_bytes() {
        Ok(operation) => from_observation(host.observe_original_result(&operation)),
        Err(reason) => PublicationResult::Blocked(reason),
    }
}

fn from_commit(result: CommitResult) -> PublicationResult {
    match result {
        CommitResult::Published(revision) => PublicationResult::Published(revision),
        CommitResult::Refused(reason) => PublicationResult::Blocked(reason),
        CommitResult::Unknown => PublicationResult::AwaitingObservation,
    }
}

fn from_observation(result: AttemptObservation) -> PublicationResult {
    match result {
        AttemptObservation::Observed(result) => from_commit(result),
        AttemptObservation::Absent | AttemptObservation::Unverifiable => {
            PublicationResult::AwaitingObservation
        }
    }
}

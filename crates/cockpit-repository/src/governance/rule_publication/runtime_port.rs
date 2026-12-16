use super::rule::attempt_route;
use super::runtime_record::RuntimeRuleRecord;
use super::{
    AttemptClaim, AttemptObservation, AttemptRoute, CommitResult, RulePrecommitObservation,
    RulePublicationPort, RulePublicationRequest,
};
use cockpit_core::Digest;
use cockpit_core::governance::governance_rule_change::RuleChangeBlock;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupervisorAppend {
    Acknowledged,
    Refused(RuleChangeBlock),
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SupervisorOriginalResult {
    Absent,
    Published {
        revision: Digest,
        record: Vec<u8>,
        rules: Vec<u8>,
    },
    Unverified,
}

pub trait SupervisorRuleSink {
    fn observe_current_review(
        &mut self,
        request: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation>;

    fn append_if_current(
        &mut self,
        expected: &RulePrecommitObservation,
        record: &RuntimeRuleRecord,
        rules: &[u8],
    ) -> SupervisorAppend;

    fn inspect_original(&self, operation: &Digest) -> SupervisorOriginalResult;
}

pub trait RuleAttemptJournalPort {
    fn claim_once(&self, operation: &Digest) -> AttemptClaim;
    fn is_claimed(&self, operation: &Digest) -> Option<bool>;
}

pub struct SupervisorRulePublication<'a, J, S> {
    attempts: &'a J,
    sink: &'a mut S,
    next_commit: Option<Digest>,
}

impl<'a, J: RuleAttemptJournalPort, S: SupervisorRuleSink> SupervisorRulePublication<'a, J, S> {
    pub fn new(attempts: &'a J, sink: &'a mut S) -> Self {
        Self {
            attempts,
            sink,
            next_commit: None,
        }
    }
}

impl<J: RuleAttemptJournalPort, S: SupervisorRuleSink> RulePublicationPort
    for SupervisorRulePublication<'_, J, S>
{
    fn observe_for_review(
        &mut self,
        request: &RulePublicationRequest<'_>,
    ) -> Option<RulePrecommitObservation> {
        self.sink.observe_current_review(request)
    }

    fn claim_attempt(&mut self, operation: &Digest) -> AttemptClaim {
        if self.next_commit.is_some() {
            return AttemptClaim::Unverifiable;
        }
        let claim = self.attempts.claim_once(operation);
        if matches!(attempt_route!(claim), AttemptRoute::CommitOnce) {
            self.next_commit = Some(operation.clone());
        }
        claim
    }

    fn commit_guarded(
        &mut self,
        operation: &Digest,
        request: &RulePublicationRequest<'_>,
        observed: &RulePrecommitObservation,
    ) -> CommitResult {
        if self.next_commit.take().as_ref() != Some(operation)
            || self.attempts.is_claimed(operation) != Some(true)
        {
            return CommitResult::Unknown;
        }
        let Some(current) = self.sink.observe_current_review(request) else {
            return CommitResult::Refused(RuleChangeBlock::EvidenceUnverified);
        };
        let record = match RuntimeRuleRecord::prepare(operation, request, observed, &current) {
            Ok(record) => record,
            Err(reason) => return CommitResult::Refused(reason),
        };
        match self
            .sink
            .append_if_current(&current, &record, request.rules)
        {
            SupervisorAppend::Acknowledged => match self.observe_original_result(operation) {
                AttemptObservation::Observed(published @ CommitResult::Published(_)) => published,
                _ => CommitResult::Unknown,
            },
            SupervisorAppend::Refused(reason) => CommitResult::Refused(reason),
            SupervisorAppend::Unknown => CommitResult::Unknown,
        }
    }

    fn observe_original_result(&mut self, operation: &Digest) -> AttemptObservation {
        let Some(claimed) = self.attempts.is_claimed(operation) else {
            return AttemptObservation::Unverifiable;
        };
        match self.sink.inspect_original(operation) {
            SupervisorOriginalResult::Published {
                revision,
                record,
                rules,
            } if revision.as_str().parse::<Digest>().is_ok()
                && RuntimeRuleRecord::decode_bound(&record, &rules, operation).is_some() =>
            {
                AttemptObservation::Observed(CommitResult::Published(revision))
            }
            SupervisorOriginalResult::Absent if !claimed => AttemptObservation::Absent,
            _ => AttemptObservation::Unverifiable,
        }
    }
}

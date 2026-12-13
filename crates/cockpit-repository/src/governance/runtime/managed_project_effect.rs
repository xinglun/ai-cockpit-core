use crate::governance::audit::{
    BoundGitEffectAuditPort, GitEffectAuditError, OperationId, RecordOutcome,
};
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, HostEvidence},
        object_execution::{
            ObjectExecutionAuthority, ObjectExecutionBinding, ObjectExecutionDecision,
            ObjectExecutionDestination, ObjectExecutionOrigin, ObjectExecutionRefusal,
            ObjectExecutionRuleBinding, ObjectExecutionView, ObjectRuleDecision,
            authorize_object_execution,
        },
    },
};

mod object_effect_lifecycle_rule;
use object_effect_lifecycle_rule::object_effect_step;

enum ObjectEffectStep {
    Return(ObjectEffectTerminal),
    Invoke,
    Reconcile,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ObjectEffectAuthorization {
    Current {
        attempt: OperationId,
        admitted: Box<ObjectExecutionBinding>,
        reviewed_rules: ObjectExecutionRuleBinding,
        live_rules: ObjectExecutionRuleBinding,
        effect: ObjectRuleDecision,
        host: HostEvidence,
    },
    Withdrawn,
    Unverified,
}

pub trait ObjectEffectAuthority {
    fn current(&self, actual: &ObjectExecutionBinding) -> ObjectEffectAuthorization;
}

pub struct BoundObjectEffect<'a> {
    binding: &'a ObjectExecutionBinding,
    rules: &'a ObjectExecutionRuleBinding,
    attempt: OperationId,
    receipt_binding: Digest,
}

impl BoundObjectEffect<'_> {
    pub fn binding(&self) -> &ObjectExecutionBinding {
        self.binding
    }
    pub fn rules(&self) -> &ObjectExecutionRuleBinding {
        self.rules
    }
    pub fn attempt(&self) -> OperationId {
        self.attempt
    }
    pub fn receipt_binding(&self) -> &Digest {
        &self.receipt_binding
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObjectEffectCommit {
    Attempted,
    RejectedBeforeEffect,
    OutcomeUnknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectEffectReceipt {
    attempt: OperationId,
    binding: Digest,
    evidence: Digest,
}

impl ObjectEffectReceipt {
    pub fn new(attempt: OperationId, binding: Digest, evidence: Digest) -> Self {
        Self {
            attempt,
            binding,
            evidence,
        }
    }
}

pub trait ObjectEffectSink {
    fn commit_if_current(&mut self, call: &BoundObjectEffect<'_>) -> ObjectEffectCommit;
    fn observe_exact_receipt(&self, call: &BoundObjectEffect<'_>) -> Option<ObjectEffectReceipt>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ObjectEffectTerminal {
    RejectedAtCommit,
    Recorded { evidence: Digest },
}

pub trait ManagedObjectEffectJournalPort: BoundGitEffectAuditPort {
    fn read_object_effect_terminal(
        &self,
        attempt: OperationId,
        binding: &Digest,
    ) -> Result<Option<ObjectEffectTerminal>, GitEffectAuditError>;
    fn record_object_effect_terminal(
        &self,
        attempt: OperationId,
        binding: &Digest,
        terminal: &ObjectEffectTerminal,
    ) -> Result<RecordOutcome, GitEffectAuditError>;
}

impl ObjectEffectTerminal {
    fn result(self) -> ManagedObjectEffectResult {
        match self {
            Self::RejectedAtCommit => ManagedObjectEffectResult::RejectedAtCommit,
            Self::Recorded { evidence } => ManagedObjectEffectResult::Recorded { evidence },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ManagedObjectEffectResult {
    EnforcementUnavailable,
    ContinueIndependent,
    Blocked(ObjectExecutionRefusal),
    AttemptConflict,
    AuditUnavailableBeforeEffect,
    RejectedAtCommit,
    AwaitingIndependentReceipt,
    Recorded { evidence: Digest },
}

pub struct RegisteredObjectEffect<'a, A, S, J> {
    operation: Digest,
    effect: Effect,
    authority: &'a A,
    sink: &'a mut S,
    journal: &'a J,
}

impl<'a, A, S, J> RegisteredObjectEffect<'a, A, S, J>
where
    A: ObjectEffectAuthority,
    S: ObjectEffectSink,
    J: ManagedObjectEffectJournalPort,
{
    pub fn new(
        operation: Digest,
        effect: Effect,
        authority: &'a A,
        sink: &'a mut S,
        journal: &'a J,
    ) -> Self {
        Self {
            operation,
            effect,
            authority,
            sink,
            journal,
        }
    }

    pub fn execute(
        &mut self,
        origin: ObjectExecutionOrigin,
        actual: &ObjectExecutionBinding,
    ) -> ManagedObjectEffectResult {
        use ManagedObjectEffectResult as Run;
        use ObjectExecutionDecision as Decision;
        use ObjectExecutionRefusal as Refusal;
        if origin != ObjectExecutionOrigin::AuthenticatedTask
            || matches!(actual.effect, Effect::Unknown | Effect::Independent)
        {
            return match authorize_object_execution(ObjectExecutionView {
                origin,
                host: HostEvidence::Unverified,
                actual,
                authority: ObjectExecutionAuthority::Unverified,
            }) {
                Decision::ContinueIndependent => Run::ContinueIndependent,
                Decision::Blocked(reason) => Run::Blocked(reason),
                Decision::PermitExact => Run::EnforcementUnavailable,
            };
        }
        if self.operation != actual.operation || self.effect != actual.effect {
            return Run::EnforcementUnavailable;
        }
        let (attempt, admitted, reviewed_rules, live_rules, effect, host) =
            match self.authority.current(actual) {
                ObjectEffectAuthorization::Current {
                    attempt,
                    admitted,
                    reviewed_rules,
                    live_rules,
                    effect,
                    host,
                } => (attempt, admitted, reviewed_rules, live_rules, effect, host),
                ObjectEffectAuthorization::Withdrawn => {
                    return Run::Blocked(Refusal::AuthorityWithdrawn);
                }
                ObjectEffectAuthorization::Unverified => {
                    return Run::Blocked(Refusal::AuthorityUnverified);
                }
            };
        match authorize_object_execution(ObjectExecutionView {
            origin,
            host,
            actual,
            authority: ObjectExecutionAuthority::Current {
                admitted: &admitted,
                reviewed_rules: &reviewed_rules,
                live_rules: &live_rules,
                effect,
            },
        }) {
            Decision::ContinueIndependent => Run::ContinueIndependent,
            Decision::Blocked(reason) => Run::Blocked(reason),
            Decision::PermitExact => self.claim_and_commit(&BoundObjectEffect {
                binding: actual,
                rules: &live_rules,
                attempt,
                receipt_binding: bind_receipt(attempt, actual, &live_rules),
            }),
        }
    }

    fn claim_and_commit(&mut self, call: &BoundObjectEffect<'_>) -> ManagedObjectEffectResult {
        use ManagedObjectEffectResult as Run;
        let attempt = call.attempt();
        let binding = call.receipt_binding();
        let fresh_claim = match self.journal.claim_bound(attempt, binding) {
            Ok(RecordOutcome::Installed) => true,
            Ok(RecordOutcome::AlreadyRecorded) => false,
            Err(GitEffectAuditError::ConflictingOrInvalidRecord) => return Run::AttemptConflict,
            Err(GitEffectAuditError::StoreUnavailable) => return Run::AuditUnavailableBeforeEffect,
        };
        let terminal = match self.journal.read_object_effect_terminal(attempt, binding) {
            Ok(terminal) => terminal,
            Err(GitEffectAuditError::ConflictingOrInvalidRecord) => return Run::AttemptConflict,
            Err(GitEffectAuditError::StoreUnavailable) if fresh_claim => {
                return Run::AuditUnavailableBeforeEffect;
            }
            Err(GitEffectAuditError::StoreUnavailable) => return Run::AwaitingIndependentReceipt,
        };
        match object_effect_step!(fresh_claim, terminal) {
            ObjectEffectStep::Return(terminal) => return terminal.result(),
            ObjectEffectStep::Invoke => {
                if self.sink.commit_if_current(call) == ObjectEffectCommit::RejectedBeforeEffect {
                    return self.settle(call, ObjectEffectTerminal::RejectedAtCommit);
                }
            }
            ObjectEffectStep::Reconcile => {}
        }
        let Some(receipt) = self.sink.observe_exact_receipt(call) else {
            return Run::AwaitingIndependentReceipt;
        };
        if receipt.attempt != attempt || &receipt.binding != binding {
            return Run::AwaitingIndependentReceipt;
        }
        self.settle(
            call,
            ObjectEffectTerminal::Recorded {
                evidence: receipt.evidence,
            },
        )
    }

    fn settle(
        &self,
        call: &BoundObjectEffect<'_>,
        terminal: ObjectEffectTerminal,
    ) -> ManagedObjectEffectResult {
        if self
            .journal
            .record_object_effect_terminal(call.attempt(), call.receipt_binding(), &terminal)
            .is_err()
        {
            return ManagedObjectEffectResult::AwaitingIndependentReceipt;
        }
        terminal.result()
    }
}

fn bind_receipt(
    attempt: OperationId,
    binding: &ObjectExecutionBinding,
    rules: &ObjectExecutionRuleBinding,
) -> Digest {
    fn append_digest(bytes: &mut Vec<u8>, digest: &Digest) {
        let text = digest.as_str().as_bytes();
        bytes.extend_from_slice(&(text.len() as u64).to_be_bytes());
        bytes.extend_from_slice(text);
    }
    let mut bytes = b"ai-cockpit/managed-object-effect-receipt/v1".to_vec();
    bytes.extend_from_slice(&attempt.as_number().to_be_bytes());
    bytes.push(match binding.effect {
        Effect::Independent => 0,
        Effect::ReadProtected => 1,
        Effect::Write => 2,
        Effect::Export => 3,
        Effect::Publish => 4,
        Effect::Delete => 5,
        Effect::Unknown => 6,
    });
    for digest in [
        &binding.repository,
        &binding.work_item,
        &binding.actor,
        &binding.scope,
        &binding.operation,
        &binding.object,
        &rules.product_policy,
        &rules.authority.snapshot,
    ] {
        append_digest(&mut bytes, digest);
    }
    bytes.extend_from_slice(&rules.authority.epoch.to_be_bytes());
    match &rules.effective_project_rule {
        Some(rule) => {
            bytes.push(1);
            append_digest(&mut bytes, rule);
        }
        None => bytes.push(0),
    }
    match &binding.destination {
        Some(ObjectExecutionDestination::Repository(destination)) => {
            bytes.push(1);
            append_digest(&mut bytes, destination);
        }
        Some(ObjectExecutionDestination::Endpoint(destination)) => {
            bytes.push(2);
            append_digest(&mut bytes, destination);
        }
        None => bytes.push(0),
    }
    Digest::sha256_bytes(&bytes)
}

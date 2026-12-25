use super::effective_project_rule::ConfiguredRuleReviewBase;
use crate::governance::audit::{
    BoundGitEffectAuditPort, GitEffectAuditError, OperationId, RecordOutcome,
};
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, HostEvidence},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::{
            ObjectExecutionAuthority, ObjectExecutionBinding, ObjectExecutionDecision,
            ObjectExecutionDestination, ObjectExecutionOrigin, ObjectExecutionProjectRules,
            ObjectExecutionRefusal, ObjectExecutionRuleBinding, ObjectExecutionView,
            authorize_object_execution,
        },
        project_rule_draft::{ProjectRuleEffect, ProjectRuleSelector},
    },
};
use std::path::Path;

mod configured_policy_session;
use configured_policy_session::{
    exact_project_rule_enrollment, route_synced_policy_version_diagnostic,
};
pub(crate) mod contract_scope_policy;
pub use configured_policy_session::{
    ConfiguredObjectPolicySession, ConfiguredObjectPolicySyncError,
    ConfiguredScopeEnrollmentAuthority, ConfiguredScopeRuleAuthority, LocalObjectRuleConsistency,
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
        admitted: Box<ObjectExecutionBinding>,
        reviewed_rules: ObjectExecutionRuleBinding,
        live_rules: ObjectExecutionRuleBinding,
        host: HostEvidence,
    },
    Withdrawn,
    Unverified,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ObjectRuleEnrollmentState {
    NeverEnrolled,
    Current(Digest),
    PreviouslyEnrolledMissing,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObjectRuleEnrollment {
    pub repository: Digest,
    pub endpoint: Digest,
    pub reference: String,
    pub authority: RuleAuthorityVersion,
    pub state: ObjectRuleEnrollmentState,
}

pub trait ObjectEffectAuthority {
    fn current(&self, actual: &ObjectExecutionBinding) -> ObjectEffectAuthorization;
    fn project_rule_enrollment(&self) -> Option<ObjectRuleEnrollment> {
        None
    }
}

pub struct BoundObjectEffect<'a> {
    binding: &'a ObjectExecutionBinding,
    rules: &'a ObjectExecutionRuleBinding,
    attempt: OperationId,
    receipt_binding: Digest,
    local_rule_consistency: LocalObjectRuleConsistency,
}

impl BoundObjectEffect<'_> {
    pub fn binding(&self) -> &ObjectExecutionBinding {
        self.binding
    }
    pub fn rules(&self) -> &ObjectExecutionRuleBinding {
        self.rules
    }
    pub fn local_rule_consistency(&self) -> LocalObjectRuleConsistency {
        self.local_rule_consistency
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
    policy_selector: Option<(ObjectExecutionBinding, ProjectRuleSelector)>,
    policy_session: Option<&'a ConfiguredObjectPolicySession>,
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
            policy_selector: None,
            policy_session: None,
        }
    }

    pub fn with_synced_policy(mut self, policy: &'a ConfiguredObjectPolicySession) -> Self {
        self.policy_session = Some(policy);
        self
    }

    pub fn is_policy_bound_to(&self, repository: &crate::AttachedCheckoutIdentity) -> bool {
        self.policy_session
            .is_some_and(|policy| policy.is_bound_to(repository))
    }

    pub fn with_policy_selector(
        mut self,
        registered: ObjectExecutionBinding,
        selector: ProjectRuleSelector,
    ) -> Option<Self> {
        if self.operation != registered.operation
            || self.effect != registered.effect
            || ProjectRuleEffect::try_from(registered.effect).ok()? != selector.effect()
            || matches!(registered.effect, Effect::Export | Effect::Publish)
                != registered.destination.is_some()
        {
            return None;
        }
        self.policy_selector = Some((registered, selector));
        Some(self)
    }

    pub fn execute(
        &mut self,
        checkout: &Path,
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
        let (admitted, reviewed_rules, live_rules, host) = match self.authority.current(actual) {
            ObjectEffectAuthorization::Current {
                admitted,
                reviewed_rules,
                live_rules,
                host,
            } => (admitted, reviewed_rules, live_rules, host),
            ObjectEffectAuthorization::Withdrawn => {
                return Run::Blocked(Refusal::AuthorityWithdrawn);
            }
            ObjectEffectAuthorization::Unverified => {
                return Run::Blocked(Refusal::AuthorityUnverified);
            }
        };
        let selector = self
            .policy_selector
            .as_ref()
            .and_then(|(registered, selector)| (registered == actual).then_some(selector));
        if self.policy_selector.is_some() && selector.is_none() {
            return Run::Blocked(Refusal::BindingMismatch);
        }
        let Some(session) = self.policy_session else {
            return Run::Blocked(Refusal::PolicyUnverified);
        };
        let Some(observation) = session.observe_local(checkout, &actual.repository) else {
            return Run::Blocked(Refusal::PolicyUnverified);
        };
        let (project_rules, synchronized_digest) = match observation.base() {
            ConfiguredRuleReviewBase::NoProjectRules { .. } => {
                (ObjectExecutionProjectRules::VerifiedAbsent, None)
            }
            ConfiguredRuleReviewBase::Current {
                rules_digest,
                rules,
                ..
            } => (
                match selector {
                    Some(selector) => ObjectExecutionProjectRules::Current {
                        digest: rules_digest,
                        rules,
                        selector,
                    },
                    None => ObjectExecutionProjectRules::Unavailable,
                },
                Some(rules_digest),
            ),
        };
        let attempt = OperationId::new(actual.attempt);
        let decision = authorize_object_execution(ObjectExecutionView {
            origin,
            host,
            actual,
            authority: ObjectExecutionAuthority::Current {
                admitted: &admitted,
                reviewed_rules: &reviewed_rules,
                live_rules: &live_rules,
                project_rules,
            },
        });
        let decision = route_synced_policy_version_diagnostic!(
            decision,
            synchronized_digest,
            live_rules.effective_project_rule.as_ref(),
            Decision::Blocked(Refusal::PolicyUnverified),
            Decision::Blocked(Refusal::RuleVersionChanged),
            |left, right| left == right
        );
        match decision {
            Decision::ContinueIndependent => Run::ContinueIndependent,
            Decision::Blocked(reason) => Run::Blocked(reason),
            Decision::PermitExact => {
                if !exact_project_rule_enrollment!(
                    self.authority.project_rule_enrollment(),
                    &actual.repository,
                    observation.endpoint(),
                    observation.reference(),
                    &live_rules.authority,
                    synchronized_digest,
                    live_rules.effective_project_rule.as_ref(),
                    |left: &Digest, right: &Digest| left == right,
                    |left: &str, right: &str| left == right,
                    |left: &RuleAuthorityVersion, right: &RuleAuthorityVersion| left
                        .matches_current(right)
                ) {
                    return Run::Blocked(Refusal::PolicyUnverified);
                }
                self.claim_and_commit(&BoundObjectEffect {
                    binding: actual,
                    rules: &live_rules,
                    attempt,
                    receipt_binding: bind_receipt(
                        attempt,
                        actual,
                        &live_rules,
                        selector,
                        observation.identity(),
                    ),
                    local_rule_consistency: observation.local_rule_consistency(),
                })
            }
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
    selector: Option<&ProjectRuleSelector>,
    policy_snapshot: &Digest,
) -> Digest {
    fn append_text(bytes: &mut Vec<u8>, text: &str) {
        bytes.extend_from_slice(&(text.len() as u64).to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
    }

    fn append_digest(bytes: &mut Vec<u8>, digest: &Digest) {
        append_text(bytes, digest.as_str());
    }

    let mut bytes = b"ai-cockpit/managed-object-effect-receipt/v2".to_vec();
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
    append_digest(&mut bytes, policy_snapshot);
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
    match selector {
        Some(selector) => {
            bytes.push(1);
            append_text(&mut bytes, selector.target().as_str());
            match selector.destination() {
                Some(destination) => {
                    bytes.push(1);
                    append_text(&mut bytes, destination.as_str());
                }
                None => bytes.push(0),
            }
        }
        None => bytes.push(0),
    }
    Digest::sha256_bytes(&bytes)
}

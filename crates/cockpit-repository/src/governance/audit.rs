use std::num::NonZeroU128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationId(NonZeroU128);

impl OperationId {
    pub fn new(value: NonZeroU128) -> Self {
        Self(value)
    }

    pub(crate) fn as_number(self) -> u128 {
        self.0.get()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AuditedGitEffect {
    PublishOneRevision = 1,
    ChangeDestinationConfiguration = 2,
    ExportRepositoryHistory = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DecisionRecorded {
    UntrustedIntent = 1,
    MissingAuthorization = 2,
    ScopeMismatch = 3,
    AuthorityUnverified = 4,
    AuthorityChanged = 5,
    Recorded = 6,
    OutcomeUncertain = 7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GitEffectAuditReceipt {
    operation: OperationId,
    effect: AuditedGitEffect,
    decision: DecisionRecorded,
}

impl GitEffectAuditReceipt {
    pub fn new(
        operation: OperationId,
        effect: AuditedGitEffect,
        decision: DecisionRecorded,
    ) -> Self {
        Self {
            operation,
            effect,
            decision,
        }
    }

    pub fn operation(self) -> OperationId {
        self.operation
    }

    pub fn effect(self) -> AuditedGitEffect {
        self.effect
    }

    pub fn decision(self) -> DecisionRecorded {
        self.decision
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordOutcome {
    Installed,
    AlreadyRecorded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitEffectAuditError {
    StoreUnavailable,
    ConflictingOrInvalidRecord,
}

pub trait GitEffectAuditPort {
    fn claim(
        &self,
        operation: OperationId,
        effect: AuditedGitEffect,
    ) -> Result<RecordOutcome, GitEffectAuditError>;

    fn record(&self, receipt: GitEffectAuditReceipt) -> Result<RecordOutcome, GitEffectAuditError>;
}

pub trait BoundGitEffectAuditPort {
    fn claim_bound(
        &self,
        operation: OperationId,
        binding: &cockpit_core::Digest,
    ) -> Result<RecordOutcome, GitEffectAuditError>;

    fn read_bound_receipt(
        &self,
        operation: OperationId,
        binding: &cockpit_core::Digest,
    ) -> Result<Option<cockpit_core::Digest>, GitEffectAuditError>;

    fn record_bound_receipt(
        &self,
        operation: OperationId,
        binding: &cockpit_core::Digest,
        evidence: &cockpit_core::Digest,
    ) -> Result<RecordOutcome, GitEffectAuditError>;
}

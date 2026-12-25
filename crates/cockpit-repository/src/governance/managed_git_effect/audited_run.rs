use super::super::audit::{
    AuditedGitEffect, BoundGitEffectAuditPort, DecisionRecorded, GitEffectAuditError,
    GitEffectAuditPort, GitEffectAuditReceipt, OperationId, RecordOutcome,
};
use super::{
    GitEffectBoundary, GitEffectBoundaryObservation, ManagedGitEffectOutcome,
    ProtectedActionNotice, apply_managed_git_effect, evaluate_before_effect,
};
use cockpit_core::Digest;
use cockpit_core::governance::git_effect_authority::{
    AuthorizedGitIntent, GitEffect, GitEffectRequest, GitEffectVerdict, GitIntentSource,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditedGitEffectRun {
    AuditUnavailableBeforeEffect,
    CheckOriginalAttempt,
    Observed {
        receipt: GitEffectAuditReceipt,
        notice: Option<ProtectedActionNotice>,
    },
}

pub fn run_audited_git_effect(
    audit: &impl GitEffectAuditPort,
    operation: OperationId,
    boundary: &mut impl GitEffectBoundary,
    request: &GitEffectRequest,
    grant: Option<&AuthorizedGitIntent>,
) -> AuditedGitEffectRun {
    use AuditedGitEffectRun as Run;

    let effect = match &request.effect {
        GitEffect::PublishOneRevision { .. } => AuditedGitEffect::PublishOneRevision,
        GitEffect::ChangeDestinationConfiguration { .. } => {
            AuditedGitEffect::ChangeDestinationConfiguration
        }
        GitEffect::ExportRepositoryHistory { .. } => AuditedGitEffect::ExportRepositoryHistory,
    };
    match audit.claim(operation, effect) {
        Ok(RecordOutcome::Installed) => {}
        Ok(RecordOutcome::AlreadyRecorded) => return Run::CheckOriginalAttempt,
        Err(_) => return Run::AuditUnavailableBeforeEffect,
    }
    let outcome = apply_managed_git_effect(boundary, request, grant);
    let receipt = GitEffectAuditReceipt::new(operation, effect, decision(outcome));
    if !matches!(audit.record(receipt), Ok(RecordOutcome::Installed)) {
        return Run::CheckOriginalAttempt;
    }
    Run::Observed {
        receipt,
        notice: ProtectedActionNotice::at_boundary(outcome),
    }
}

fn decision(outcome: ManagedGitEffectOutcome) -> DecisionRecorded {
    use DecisionRecorded as Decision;
    use GitEffectVerdict as Verdict;
    use ManagedGitEffectOutcome as Outcome;

    match outcome {
        Outcome::Recorded => Decision::Recorded,
        Outcome::AwaitingIndependentReceipt
        | Outcome::Denied(Verdict::CheckAtProtectedBoundary) => Decision::OutcomeUncertain,
        Outcome::Denied(Verdict::UntrustedIntent) => Decision::UntrustedIntent,
        Outcome::Denied(Verdict::MissingAuthorization) => Decision::MissingAuthorization,
        Outcome::Denied(Verdict::ScopeMismatch) => Decision::ScopeMismatch,
        Outcome::Denied(Verdict::AuthorityUnverified) => Decision::AuthorityUnverified,
        Outcome::Denied(Verdict::AuthorityChanged) => Decision::AuthorityChanged,
    }
}

pub struct TrustedGitEffectAdmission {
    pub operation: OperationId,
    pub grant: AuthorizedGitIntent,
}

pub trait TrustedGitEffectAuthority {
    fn authorize_effect(
        &self,
        repository: &cockpit_core::Digest,
        effect: &GitEffect,
    ) -> Option<TrustedGitEffectAdmission>;
}

pub struct BoundGitEffectHost<'a, A, B> {
    authority: &'a dyn TrustedGitEffectAuthority,
    audit: &'a A,
    boundary: &'a mut B,
}

impl<'a, A: BoundGitEffectAuditPort, B: TrustedGitEffectBoundary> BoundGitEffectHost<'a, A, B> {
    pub fn new(
        authority: &'a dyn TrustedGitEffectAuthority,
        audit: &'a A,
        boundary: &'a mut B,
    ) -> Self {
        Self {
            authority,
            audit,
            boundary,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndependentGitEffectReceipt {
    pub operation: OperationId,
    pub binding: Digest,
    pub verified_evidence: Digest,
}

pub trait TrustedGitEffectBoundary: GitEffectBoundary + TrustedGitEffectReceiptObserver {
    fn apply_bound_if_authority_unchanged(
        &mut self,
        request: &GitEffectRequest,
        expected: &GitEffectBoundaryObservation,
        operation: OperationId,
        binding: &Digest,
    ) -> ManagedGitEffectOutcome;
}

pub trait TrustedGitEffectReceiptObserver {
    fn observe_independent_commit(
        &self,
        operation: OperationId,
        expected: &Digest,
    ) -> Option<IndependentGitEffectReceipt>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrustedGitEffectRun {
    HostUnavailable,
    AuthorizationUnavailable,
    Denied(GitEffectVerdict),
    AttemptConflict,
    AuditUnavailableBeforeEffect,
    AwaitingIndependentReceipt,
    Recorded { evidence: Digest },
}

pub fn git_effect_receipt_binding(
    operation: OperationId,
    request: &GitEffectRequest,
    grant: &AuthorizedGitIntent,
) -> Digest {
    let mut data = b"ai-cockpit/git-effect-receipt/v1".to_vec();
    data.extend_from_slice(&operation.as_number().to_be_bytes());
    let (kind, destination, subject, extra) = match &request.effect {
        GitEffect::PublishOneRevision {
            destination_repository,
            destination_ref,
            revision,
        } => (1, destination_repository, destination_ref, Some(revision)),
        GitEffect::ChangeDestinationConfiguration {
            destination_repository,
            exact_change,
        } => (2, destination_repository, exact_change, None),
        GitEffect::ExportRepositoryHistory {
            destination_repository,
            exact_export_scope,
        } => (3, destination_repository, exact_export_scope, None),
    };
    data.push(kind);
    for component in [
        &request.repository,
        destination,
        subject,
        &grant.policy,
        &grant.authority,
    ]
    .into_iter()
    .chain(extra)
    {
        let bytes = component.as_str().as_bytes();
        data.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
        data.extend_from_slice(bytes);
    }
    Digest::sha256_bytes(&data)
}

pub fn dispatch_trusted_git_effect<A: BoundGitEffectAuditPort, B: TrustedGitEffectBoundary>(
    host: Option<&mut BoundGitEffectHost<'_, A, B>>,
    repository: Digest,
    effect: GitEffect,
) -> TrustedGitEffectRun {
    use TrustedGitEffectRun as Run;
    let Some(host) = host else {
        return Run::HostUnavailable;
    };
    let Some(admission) = host.authority.authorize_effect(&repository, &effect) else {
        return Run::AuthorizationUnavailable;
    };
    let request = GitEffectRequest {
        repository,
        effect,
        source: GitIntentSource::Authority,
    };
    if admission.grant.repository != request.repository || admission.grant.effect != request.effect
    {
        return Run::Denied(GitEffectVerdict::ScopeMismatch);
    }
    let operation = admission.operation;
    let binding = git_effect_receipt_binding(operation, &request, &admission.grant);
    match host.audit.claim_bound(operation, &binding) {
        Ok(RecordOutcome::Installed) => {
            if let ManagedGitEffectOutcome::Denied(reason) = evaluate_before_effect(
                host.boundary,
                &request,
                Some(&admission.grant),
                |boundary, request, live| {
                    boundary.apply_bound_if_authority_unchanged(request, live, operation, &binding)
                },
            ) {
                return Run::Denied(reason);
            }
        }
        Ok(RecordOutcome::AlreadyRecorded) => {}
        Err(GitEffectAuditError::ConflictingOrInvalidRecord) => return Run::AttemptConflict,
        Err(GitEffectAuditError::StoreUnavailable) => return Run::AuditUnavailableBeforeEffect,
    }

    match host.audit.read_bound_receipt(operation, &binding) {
        Ok(Some(evidence)) => return Run::Recorded { evidence },
        Ok(None) => {}
        Err(GitEffectAuditError::ConflictingOrInvalidRecord) => return Run::AttemptConflict,
        Err(GitEffectAuditError::StoreUnavailable) => return Run::AwaitingIndependentReceipt,
    }
    let Some(evidence) = matching_commit(host.boundary, operation, &binding) else {
        return Run::AwaitingIndependentReceipt;
    };
    if host
        .audit
        .record_bound_receipt(operation, &binding, &evidence)
        .is_err()
    {
        return Run::AwaitingIndependentReceipt;
    }
    Run::Recorded { evidence }
}

pub trait TrustedGitEffectObservationAuthority {
    fn authorized_original_binding(&self, operation: OperationId) -> Option<Digest>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TrustedGitEffectInspection {
    Unavailable,
    AwaitingIndependentReceipt,
    Observed { evidence: Digest },
    Recorded { evidence: Digest },
}

pub fn inspect_trusted_git_effect(
    authority: Option<&dyn TrustedGitEffectObservationAuthority>,
    audit: &impl BoundGitEffectAuditPort,
    observer: &impl TrustedGitEffectReceiptObserver,
    operation: OperationId,
) -> TrustedGitEffectInspection {
    use TrustedGitEffectInspection as Inspection;
    let Some(binding) =
        authority.and_then(|provider| provider.authorized_original_binding(operation))
    else {
        return Inspection::Unavailable;
    };
    match audit.read_bound_receipt(operation, &binding) {
        Ok(Some(evidence)) => Inspection::Recorded { evidence },
        Ok(None) => match matching_commit(observer, operation, &binding) {
            Some(evidence) => Inspection::Observed { evidence },
            None => Inspection::AwaitingIndependentReceipt,
        },
        Err(_) => Inspection::Unavailable,
    }
}

fn matching_commit(
    observer: &impl TrustedGitEffectReceiptObserver,
    operation: OperationId,
    binding: &Digest,
) -> Option<Digest> {
    use super::boundary_rule::exact_external_receipt;
    let observed = observer.observe_independent_commit(operation, binding)?;
    exact_external_receipt!(operation, observed.operation, binding, &observed.binding)
        .then(|| observed.verified_evidence.as_str().parse().ok())
        .flatten()
}

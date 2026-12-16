use cockpit_core::governance::git_effect_authority::{
    AuthorizedGitIntent, GitEffect, GitEffectRequest, GitEffectVerdict, GitIntentSource,
    LiveGitAuthority, evaluate_git_effect,
};
use cockpit_core::governance::governance_assurance::{Effect, GovernanceAction, HostEvidence};

mod boundary_rule;

use boundary_rule::require_enforced_boundary;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitEffectBoundaryObservation {
    pub authority: LiveGitAuthority,
    pub enforcement: HostEvidence,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManagedGitEffectOutcome {
    Recorded,
    Denied(GitEffectVerdict),
    AwaitingIndependentReceipt,
}

pub trait GitEffectBoundary {
    fn observe_current_boundary(&mut self) -> GitEffectBoundaryObservation;

    fn apply_if_authority_unchanged(
        &mut self,
        request: &GitEffectRequest,
        expected: &GitEffectBoundaryObservation,
    ) -> ManagedGitEffectOutcome;
}

pub fn apply_managed_git_effect(
    boundary: &mut impl GitEffectBoundary,
    request: &GitEffectRequest,
    grant: Option<&AuthorizedGitIntent>,
) -> ManagedGitEffectOutcome {
    evaluate_before_effect(boundary, request, grant, |boundary, request, live| {
        boundary.apply_if_authority_unchanged(request, live)
    })
}

fn evaluate_before_effect<B: GitEffectBoundary>(
    boundary: &mut B,
    request: &GitEffectRequest,
    grant: Option<&AuthorizedGitIntent>,
    commit: impl FnOnce(
        &mut B,
        &GitEffectRequest,
        &GitEffectBoundaryObservation,
    ) -> ManagedGitEffectOutcome,
) -> ManagedGitEffectOutcome {
    if request.source != GitIntentSource::Authority {
        return ManagedGitEffectOutcome::Denied(GitEffectVerdict::UntrustedIntent);
    }
    let effect = match &request.effect {
        GitEffect::PublishOneRevision { .. } => Effect::Publish,
        GitEffect::ChangeDestinationConfiguration { .. } => Effect::Write,
        GitEffect::ExportRepositoryHistory { .. } => Effect::Export,
    };
    let live = boundary.observe_current_boundary();
    let verdict = evaluate_git_effect(request, grant, &live.authority);
    let enforced = matches!(
        effect.assess(live.enforcement).action(),
        GovernanceAction::CheckAtCommit
    );
    match require_enforced_boundary!(verdict, enforced) {
        GitEffectVerdict::CheckAtProtectedBoundary => commit(boundary, request, &live),
        blocked => ManagedGitEffectOutcome::Denied(blocked),
    }
}

mod protected_action_notice;
pub use protected_action_notice::{
    ProtectedActionDisposition, ProtectedActionNext, ProtectedActionNotice, ProtectedActionReason,
};

mod audited_run;
pub use audited_run::{AuditedGitEffectRun, run_audited_git_effect};

pub use audited_run::{
    BoundGitEffectHost, IndependentGitEffectReceipt, TrustedGitEffectAdmission,
    TrustedGitEffectAuthority, TrustedGitEffectBoundary, TrustedGitEffectInspection,
    TrustedGitEffectObservationAuthority, TrustedGitEffectReceiptObserver, TrustedGitEffectRun,
    dispatch_trusted_git_effect, git_effect_receipt_binding, inspect_trusted_git_effect,
};

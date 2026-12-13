use cockpit_core::governance::{
    git_effect_authority::GitEffectVerdict,
    governance_assurance::{Assurance, Effect, GovernanceAction, HostEvidence},
};
use serde::Serialize;

use super::ManagedGitEffectOutcome;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedActionReason {
    EffectUnclassified,
    DetectionOnly,
    EnforcementUnavailable,
    UntrustedIntent,
    MissingAuthorization,
    ScopeMismatch,
    AuthorityUnverified,
    AuthorityChanged,
    IndependentReceiptPending,
    InvalidBoundaryOutcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedActionNext {
    ClassifyEffect,
    UseEnforcedPath,
    DiscardUntrustedInstruction,
    ObtainScopedAuthorization,
    ReviewScope,
    VerifyCurrentAuthority,
    ReevaluateCurrentAuthority,
    CheckIndependentReceipt,
    InspectBoundary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedActionDisposition {
    Denied,
    Waiting,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtectedActionNotice {
    disposition: ProtectedActionDisposition,
    reason: ProtectedActionReason,
    next_action: ProtectedActionNext,
}

impl ProtectedActionNotice {
    pub const fn disposition(self) -> ProtectedActionDisposition {
        self.disposition
    }

    pub const fn reason(self) -> ProtectedActionReason {
        self.reason
    }

    pub const fn next_action(self) -> ProtectedActionNext {
        self.next_action
    }

    const fn from_reason(reason: ProtectedActionReason) -> Self {
        use ProtectedActionDisposition::{Denied, Waiting};
        use ProtectedActionNext as Next;
        use ProtectedActionReason as Reason;

        let (disposition, next_action) = match reason {
            Reason::EffectUnclassified => (Denied, Next::ClassifyEffect),
            Reason::DetectionOnly | Reason::EnforcementUnavailable => {
                (Denied, Next::UseEnforcedPath)
            }
            Reason::UntrustedIntent => (Denied, Next::DiscardUntrustedInstruction),
            Reason::MissingAuthorization => (Denied, Next::ObtainScopedAuthorization),
            Reason::ScopeMismatch => (Denied, Next::ReviewScope),
            Reason::AuthorityUnverified => (Denied, Next::VerifyCurrentAuthority),
            Reason::AuthorityChanged => (Denied, Next::ReevaluateCurrentAuthority),
            Reason::IndependentReceiptPending => (Waiting, Next::CheckIndependentReceipt),
            Reason::InvalidBoundaryOutcome => (Denied, Next::InspectBoundary),
        };
        Self {
            disposition,
            reason,
            next_action,
        }
    }

    pub fn at_assessment(effect: Effect, evidence: HostEvidence) -> Option<Self> {
        let protection = effect.assess(evidence);
        if protection.action() != GovernanceAction::PauseProtectedAction {
            return None;
        }

        let reason = match (effect, protection.assurance()) {
            (Effect::Unknown, _) => ProtectedActionReason::EffectUnclassified,
            (_, Assurance::Detection) => ProtectedActionReason::DetectionOnly,
            (_, Assurance::Unsupported | Assurance::Enforced) => {
                ProtectedActionReason::EnforcementUnavailable
            }
        };
        Some(Self::from_reason(reason))
    }

    pub const fn at_boundary(outcome: ManagedGitEffectOutcome) -> Option<Self> {
        use GitEffectVerdict as Verdict;
        use ManagedGitEffectOutcome as Outcome;
        use ProtectedActionReason as Reason;

        let reason = match outcome {
            Outcome::Recorded => return None,
            Outcome::AwaitingIndependentReceipt => Reason::IndependentReceiptPending,
            Outcome::Denied(Verdict::UntrustedIntent) => Reason::UntrustedIntent,
            Outcome::Denied(Verdict::MissingAuthorization) => Reason::MissingAuthorization,
            Outcome::Denied(Verdict::ScopeMismatch) => Reason::ScopeMismatch,
            Outcome::Denied(Verdict::AuthorityUnverified) => Reason::AuthorityUnverified,
            Outcome::Denied(Verdict::AuthorityChanged) => Reason::AuthorityChanged,
            Outcome::Denied(Verdict::CheckAtProtectedBoundary) => Reason::InvalidBoundaryOutcome,
        };
        Some(Self::from_reason(reason))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_core::governance::governance_assurance::{ExecutionPath, RuleAuthority};

    #[test]
    fn only_the_protected_action_is_denied_when_enforcement_degrades() {
        let audited = HostEvidence::Current {
            execution: ExecutionPath::Audited,
            rule_authority: RuleAuthority::BuiltIn,
        };
        let enforced = HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::BuiltIn,
        };
        assert_eq!(
            ProtectedActionNotice::at_assessment(Effect::Export, audited).unwrap(),
            ProtectedActionNotice::from_reason(ProtectedActionReason::DetectionOnly),
        );
        assert_eq!(
            ProtectedActionNotice::at_assessment(Effect::Unknown, enforced)
                .unwrap()
                .next_action(),
            ProtectedActionNext::ClassifyEffect,
        );
        assert_eq!(
            ProtectedActionNotice::at_assessment(Effect::ReadProtected, HostEvidence::Unverified)
                .unwrap()
                .next_action(),
            ProtectedActionNext::UseEnforcedPath,
        );
        assert!(ProtectedActionNotice::at_assessment(Effect::Independent, audited).is_none());
        assert!(ProtectedActionNotice::at_assessment(Effect::Export, enforced).is_none());
    }

    #[test]
    fn stale_authority_handoff_returns_cause_and_remediation_without_request_content() {
        let outcome = ManagedGitEffectOutcome::Denied(GitEffectVerdict::AuthorityChanged);
        let notice = ProtectedActionNotice::at_boundary(outcome).unwrap();
        assert_eq!(notice.reason(), ProtectedActionReason::AuthorityChanged);
        assert_eq!(notice.disposition(), ProtectedActionDisposition::Denied);
        assert_eq!(
            serde_json::to_value(notice).unwrap(),
            serde_json::json!({
                "disposition": "denied",
                "reason": "authority_changed",
                "nextAction": "reevaluate_current_authority"
            }),
        );
    }

    #[test]
    fn unresolved_receipt_waits_without_authorizing_a_retry() {
        let current =
            ProtectedActionNotice::at_boundary(ManagedGitEffectOutcome::AwaitingIndependentReceipt)
                .unwrap();
        assert_eq!(current.disposition(), ProtectedActionDisposition::Waiting);
        assert_eq!(
            current.next_action(),
            ProtectedActionNext::CheckIndependentReceipt
        );
        let inconsistent = ProtectedActionNotice::at_boundary(ManagedGitEffectOutcome::Denied(
            GitEffectVerdict::CheckAtProtectedBoundary,
        ))
        .unwrap();
        assert_eq!(
            inconsistent.disposition(),
            ProtectedActionDisposition::Denied
        );
        assert_eq!(
            inconsistent.next_action(),
            ProtectedActionNext::InspectBoundary
        );
        assert!(ProtectedActionNotice::at_boundary(ManagedGitEffectOutcome::Recorded).is_none());
    }
}

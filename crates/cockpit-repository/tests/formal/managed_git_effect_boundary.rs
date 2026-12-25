use vstd::prelude::*;

#[path = "../../src/governance/managed_git_effect/boundary_rule.rs"]
mod rule;
use rule::{exact_external_receipt, require_enforced_boundary};

#[path = "../../../cockpit-core/src/governance/governance_assurance/rule.rs"]
mod assurance_rule;
use assurance_rule::{effect_protection, host_assurance, protected_commit_check, strong_path};

verus! {
    enum GitEffectVerdict {
        UntrustedIntent,
        MissingAuthorization,
        ScopeMismatch,
        AuthorityUnverified,
        AuthorityChanged,
        CheckAtProtectedBoundary,
    }

    fn callable_boundary_requires_both_approval_and_enforcement(
        prior: GitEffectVerdict, enforced: bool, operation_matches: bool, binding_matches: bool,
    ) -> (decided: (GitEffectVerdict, bool))
        ensures
            (decided.0 is CheckAtProtectedBoundary) <==> (prior is CheckAtProtectedBoundary) && enforced,
            (prior is UntrustedIntent) ==> (decided.0 is UntrustedIntent),
            (prior is MissingAuthorization) ==> (decided.0 is MissingAuthorization),
            (prior is ScopeMismatch) ==> (decided.0 is ScopeMismatch),
            (prior is AuthorityUnverified) ==> (decided.0 is AuthorityUnverified),
            (prior is AuthorityChanged) ==> (decided.0 is AuthorityChanged),
            (prior is CheckAtProtectedBoundary) && !enforced ==> (decided.0 is AuthorityUnverified),
            decided.1 <==> operation_matches && binding_matches,
    {
        (require_enforced_boundary!(prior, enforced), exact_external_receipt!(operation_matches, binding_matches))
    }

    enum GitEffectKind {
        PublishOneRevision,
        ChangeDestinationConfiguration,
        ExportRepositoryHistory,
    }

    enum Effect { Independent, ReadProtected, Write, Export, Publish, Delete, Unknown }
    enum ExecutionPath { Enforced, Audited, Unmanaged }
    enum RuleAuthority { BuiltIn, Enforced, Audited, Unverified }
    enum HostEvidence {
        Current { execution: ExecutionPath, rule_authority: RuleAuthority },
        Unverified,
    }
    enum Assurance { Enforced, Detection, Unsupported }
    enum GovernanceAction { ContinueIndependent, CheckAtCommit, PauseProtectedAction }

    fn actual_callable_boundary_and_receipt_require_exact_host_operation_and_binding(
        prior: GitEffectVerdict,
        effect: GitEffectKind,
        host: HostEvidence,
        operation: u128,
        observed_operation: u128,
        binding: &str,
        observed_binding: &str,
    ) -> (decided: (GitEffectVerdict, bool))
        ensures
            (decided.0 is CheckAtProtectedBoundary) <==> (prior is CheckAtProtectedBoundary)
                && matches!(host, HostEvidence::Current {
                    execution: ExecutionPath::Enforced,
                    rule_authority: RuleAuthority::BuiltIn | RuleAuthority::Enforced,
                }),
            (prior is UntrustedIntent) ==> (decided.0 is UntrustedIntent),
            (prior is MissingAuthorization) ==> (decided.0 is MissingAuthorization),
            (prior is ScopeMismatch) ==> (decided.0 is ScopeMismatch),
            (prior is AuthorityUnverified) ==> (decided.0 is AuthorityUnverified),
            (prior is AuthorityChanged) ==> (decided.0 is AuthorityChanged),
            (prior is CheckAtProtectedBoundary)
                && !matches!(host, HostEvidence::Current {
                    execution: ExecutionPath::Enforced,
                    rule_authority: RuleAuthority::BuiltIn | RuleAuthority::Enforced,
                }) ==> (decided.0 is AuthorityUnverified),
            decided.1 <==> operation == observed_operation && binding@ == observed_binding@,
    {
        let effect = match effect {
            GitEffectKind::PublishOneRevision => Effect::Publish,
            GitEffectKind::ChangeDestinationConfiguration => Effect::Write,
            GitEffectKind::ExportRepositoryHistory => Effect::Export,
        };
        let (_, action) = effect_protection!(effect, host_assurance!(host));
        let enforced = matches!(action, GovernanceAction::CheckAtCommit);
        (
            require_enforced_boundary!(prior, enforced),
            exact_external_receipt!(operation, observed_operation, binding, observed_binding),
        )
    }

    #[cfg(cockpit_verus_negative_typed_detection_boundary)]
    fn audited_execution_cannot_commit_an_approved_protected_git_effect() {
        let (decided, _) = actual_callable_boundary_and_receipt_require_exact_host_operation_and_binding(
            GitEffectVerdict::CheckAtProtectedBoundary, GitEffectKind::PublishOneRevision,
            HostEvidence::Current { execution: ExecutionPath::Audited, rule_authority: RuleAuthority::Enforced },
            71, 71,
            "sha256:1111111111111111111111111111111111111111111111111111111111111111",
            "sha256:1111111111111111111111111111111111111111111111111111111111111111",
        );
        proof {
            assert(decided is AuthorityUnverified);
            assert(decided is CheckAtProtectedBoundary);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn detection_only_cannot_commit_a_protected_effect() {
        let (decided, _) = callable_boundary_requires_both_approval_and_enforcement(
            GitEffectVerdict::CheckAtProtectedBoundary, false, true, true,
        );
        proof { assert(decided is CheckAtProtectedBoundary); }
    }

}

fn main() {}

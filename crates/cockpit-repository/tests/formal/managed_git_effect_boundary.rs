use vstd::prelude::*;

#[path = "../../src/governance/managed_git_effect/boundary_rule.rs"]
mod rule;
use rule::{exact_external_receipt, require_enforced_boundary};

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
            (prior is AuthorityChanged) ==> (decided.0 is AuthorityChanged),
            decided.1 <==> operation_matches && binding_matches,
    {
        (require_enforced_boundary!(prior, enforced), exact_external_receipt!(operation_matches, binding_matches))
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

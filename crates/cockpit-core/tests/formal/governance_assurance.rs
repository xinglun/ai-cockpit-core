use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/governance_assurance/rule.rs"]
mod rule;
use rule::{effect_protection, host_assurance, protected_commit_check, strong_path};

verus! {
    enum Effect { Independent, ReadProtected, Write, Export, Publish, Delete, Unknown }
    enum ExecutionPath { Enforced, Audited, Unmanaged }
    enum RuleAuthority { BuiltIn, Enforced, Audited, Unverified }
    enum HostEvidence {
        Current { execution: ExecutionPath, rule_authority: RuleAuthority },
        Unverified,
    }
    enum Assurance { Enforced, Detection, Unsupported }
    enum GovernanceAction { ContinueIndependent, CheckAtCommit, PauseProtectedAction }

    fn a_protected_effect_requires_known_effect_and_strong_path(
        effect: Effect, host: HostEvidence,
    ) -> (result: (Assurance, GovernanceAction))
        ensures
            (result.0 is Enforced) <==> effect != Effect::Unknown
                && matches!(host, HostEvidence::Current {
                    execution: ExecutionPath::Enforced,
                    rule_authority: RuleAuthority::BuiltIn | RuleAuthority::Enforced,
                }),
            (result.0 is Detection) <==> effect != Effect::Unknown
                && (matches!(host, HostEvidence::Current {
                    execution: ExecutionPath::Audited, ..
                }) || matches!(host, HostEvidence::Current {
                    execution: ExecutionPath::Enforced, rule_authority: RuleAuthority::Audited,
                })),
            (result.0 is Unsupported) <==> !(result.0 is Enforced) && !(result.0 is Detection),
            (result.1 is CheckAtCommit) <==> effect != Effect::Independent && effect != Effect::Unknown
                && (result.0 is Enforced),
            (result.1 is ContinueIndependent) <==> effect == Effect::Independent,
            (result.1 is PauseProtectedAction) <==> !(result.1 is CheckAtCommit)
                && !(result.1 is ContinueIndependent),
    {
        effect_protection!(effect, host_assurance!(host))
    }

    #[cfg(cockpit_verus_negative)]
    fn a_downgraded_path_cannot_still_check_at_commit() {
        let result = a_protected_effect_requires_known_effect_and_strong_path(
            Effect::Publish,
            HostEvidence::Current {
                execution: ExecutionPath::Audited,
                rule_authority: RuleAuthority::Enforced,
            },
        );
        let checked = matches!(result.1, GovernanceAction::CheckAtCommit);
        proof { assert(checked); }
    }

}

fn main() {}

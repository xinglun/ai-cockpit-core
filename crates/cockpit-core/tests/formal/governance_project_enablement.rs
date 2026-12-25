use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/governance_assurance/rule.rs"]
mod rule;
use rule::{host_project_rules_enabled, project_rule_enablement, strong_path};

verus! {
    enum ExecutionPath { Enforced, Audited, Unmanaged }
    enum RuleAuthority { BuiltIn, Enforced, Audited, Unverified }
    enum HostEvidence {
        Current { execution: ExecutionPath, rule_authority: RuleAuthority },
        Unverified,
    }

    fn project_rules_require_a_trusted_project_write(host: HostEvidence) -> (enabled: bool)
        ensures enabled <==> matches!(host, HostEvidence::Current {
            execution: ExecutionPath::Enforced, rule_authority: RuleAuthority::Enforced,
        }),
    {
        host_project_rules_enabled!(host)
    }

    #[cfg(cockpit_verus_negative)]
    fn detection_only_cannot_enable_project_rules() {
        let enabled = project_rules_require_a_trusted_project_write(HostEvidence::Current {
            execution: ExecutionPath::Audited, rule_authority: RuleAuthority::Enforced,
        });
        proof { assert(enabled); }
    }
}

fn main() {}

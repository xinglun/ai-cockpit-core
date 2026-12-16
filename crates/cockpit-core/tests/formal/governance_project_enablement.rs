use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/governance_assurance/rule.rs"]
mod rule;
use rule::{project_rule_enablement, strong_path};

verus! {
    fn project_rules_require_a_trusted_project_write(enforced_execution: bool, enforced_rules: bool) -> (enabled: bool)
        ensures enabled <==> (enforced_execution && enforced_rules),
    {
        project_rule_enablement!(strong_path!(enforced_execution, enforced_rules))
    }

    #[cfg(cockpit_verus_negative)]
    fn detection_only_cannot_enable_project_rules() {
        let enabled = project_rules_require_a_trusted_project_write(false, true);
        proof { assert(enabled); }
    }
}

fn main() {}

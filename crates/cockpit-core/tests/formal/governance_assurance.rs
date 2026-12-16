use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/governance_assurance/rule.rs"]
mod rule;
use rule::{protected_commit_check, strong_path};

verus! {
    fn a_protected_effect_requires_known_effect_and_strong_path(
        recognized: bool, enforced_execution: bool, trusted_policy: bool,
    ) -> (checked: bool)
        ensures checked <==> recognized && enforced_execution && trusted_policy,
    {
        let strong = strong_path!(enforced_execution, trusted_policy);
        protected_commit_check!(recognized, strong)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_downgraded_path_cannot_still_check_at_commit() {
        let checked = a_protected_effect_requires_known_effect_and_strong_path(true, false, true);
        proof { assert(checked); }
    }

}

fn main() {}

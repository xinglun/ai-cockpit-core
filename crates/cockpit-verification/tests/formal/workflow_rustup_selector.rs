use vstd::prelude::*;

#[path = "../../src/workflow_structure/rustup_selector_rule.rs"]
mod rule;
use rule::workflow_rustup_selector_allowed;

verus! {
    fn explicit_selector_needs_exact_committed_authority(present: bool, declared: bool, same: bool) -> (allowed: bool)
        ensures allowed <==> (!present || (declared && same)),
    {
        workflow_rustup_selector_allowed!(present, declared, same)
    }

    #[cfg(cockpit_verus_negative)]
    proof fn checked_setup_cannot_authorize_a_conflicting_effective_selector() {
        assert(workflow_rustup_selector_allowed!(true, true, false));
    }
}

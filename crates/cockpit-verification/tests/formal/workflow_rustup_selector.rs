use vstd::prelude::*;

#[path = "../../src/workflow_structure/rustup_selector_rule.rs"]
mod rule;
use rule::{workflow_exact_rustup_selector_allowed, workflow_rustup_selector_allowed};

verus! {
    fn explicit_selector_needs_exact_committed_authority(present: bool, declared: bool, same: bool) -> (allowed: bool)
        ensures allowed <==> (!present || (declared && same)),
    {
        workflow_rustup_selector_allowed!(present, declared, same)
    }

    fn effective_selector_requires_exact_committed_channel(
        present: bool, expected: Option<u64>, selected: Result<u64, u8>,
    ) -> (allowed: bool)
        ensures allowed <==> !present || match expected {
            Some(channel) => selected == Ok(channel),
            None => false,
        },
    {
        workflow_exact_rustup_selector_allowed!(present, expected, selected)
    }

    #[cfg(cockpit_verus_negative_effective_selector)]
    fn malformed_explicit_selector_cannot_receive_committed_authority() {
        let allowed = effective_selector_requires_exact_committed_channel(true, Some(1), Err(1));
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn checked_setup_cannot_authorize_a_conflicting_effective_selector() {
        assert(workflow_rustup_selector_allowed!(true, true, false));
    }
}

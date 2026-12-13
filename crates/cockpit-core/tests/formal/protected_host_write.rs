#[path = "../../src/governance/protected_host_write/rule.rs"]
mod rule;
use rule::protected_host_write_matches;
use vstd::prelude::*;

verus! {
proof fn a_current_protected_host_write_requires_all_exact_inputs(
    actor: bool, endpoint: bool, authority: bool, old: bool,
)
    ensures
        protected_host_write_matches!(actor, endpoint, authority, old)
            ==> actor && endpoint && authority && old,
        !protected_host_write_matches!(false, endpoint, authority, old),
        !protected_host_write_matches!(actor, endpoint, authority, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn current_executor_cannot_bypass_a_changed_old_rule() {
    let accepted = protected_host_write_matches!(true, true, true, false);
    assert(accepted);
}
}

#[path = "../../src/governance/runtime/effective_project_rule/configured/push_target_rule.rs"]
mod push_target_rule;
use push_target_rule::same_push_target;
use vstd::prelude::*;

verus! {
proof fn observed_push_target_requires_initial_and_current_alignment(initial: bool, current: bool)
    ensures same_push_target!(initial, current) == (initial && current),
        !same_push_target!(initial, false), !same_push_target!(false, current),
{
}

#[cfg(cockpit_verus_negative)]
proof fn changed_push_destination_can_keep_prior_observation() {
    let matched = same_push_target!(true, false);
    assert(matched);
}
}

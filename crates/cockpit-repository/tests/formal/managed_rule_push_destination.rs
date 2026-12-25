#[path = "../../src/governance/runtime/effective_project_rule/configured/push_target_rule.rs"]
mod push_target_rule;
use push_target_rule::{local_rule_push_target_matches, same_push_target};
use vstd::prelude::*;

verus! {
proof fn observed_push_target_requires_initial_and_current_alignment(initial: bool, current: bool)
    ensures same_push_target!(initial, current) == (initial && current),
        !same_push_target!(initial, false), !same_push_target!(false, current),
{
}

proof fn actual_unique_local_push_urls_must_align_with_the_same_expected_destination(
    initial: Option<u128>, current: Option<u128>, expected: u128,
)
    ensures
        same_push_target!(local_rule_push_target_matches!(initial, expected), local_rule_push_target_matches!(current, expected))
            <==> (initial == Some(expected) && current == Some(expected)),
{
}

#[cfg(cockpit_verus_negative)]
proof fn changed_push_destination_can_keep_prior_observation() {
    let matched = same_push_target!(true, false);
    assert(matched);
}
}

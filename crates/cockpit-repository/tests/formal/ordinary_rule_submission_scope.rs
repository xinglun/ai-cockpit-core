#[path = "../../src/governance/rule_publication/qualified_local/ordinary_scope_rule.rs"]
mod ordinary_scope_rule;
use ordinary_scope_rule::ordinary_submission_scope;
use vstd::prelude::*;

verus! {
proof fn ordinary_submission_requires_no_delegated_policy(
    no_caller: bool, authorized: bool, same_wi: bool, no_delegation: bool,
)
    ensures
        ordinary_submission_scope!(no_caller, authorized, same_wi, no_delegation)
            == (no_caller && authorized && same_wi && no_delegation),
        !ordinary_submission_scope!(no_caller, authorized, same_wi, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn matching_work_item_can_submit_delegated_policy_without_caller() {
    let admitted = ordinary_submission_scope!(true, true, true, false);
    assert(admitted);
}
}

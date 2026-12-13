#[path = "../../src/governance/runtime/ordinary_git/commit_rule.rs"]
mod commit_rule;
use commit_rule::{
    confirmed_rule_push, exact_reviewed_git_commit, final_rule_send_is_authorized, same_reviewed_remote_base, same_rule_push_target,
};
use vstd::prelude::*;

verus! {
proof fn exact_commit_requires_reviewed_parent_tree_and_rules(
    parent: bool, tree: bool, rules: bool, revision: bool,
    approved_tip: bool, observed_tip: bool, active_rule_bytes: bool,
    repository: bool, endpoint: bool, reference: bool, target: bool, tip: bool, bytes: bool,
    live_scope: bool,
)
    ensures
        exact_reviewed_git_commit!(parent, tree, rules, revision)
            ==> parent && tree && rules && revision,
        !exact_reviewed_git_commit!(false, tree, rules, revision),
        !exact_reviewed_git_commit!(parent, false, rules, revision),
        same_reviewed_remote_base!(approved_tip, observed_tip, active_rule_bytes)
            <==> approved_tip && observed_tip && active_rule_bytes,
        !same_reviewed_remote_base!(false, observed_tip, true),
        !same_reviewed_remote_base!(approved_tip, false, true),
        !same_reviewed_remote_base!(approved_tip, observed_tip, false),
        same_reviewed_remote_base!(true, true, true),
        same_rule_push_target!(repository, endpoint, reference)
            <==> repository && endpoint && reference,
        confirmed_rule_push!(target, tip, bytes) <==> target && tip && bytes,
        final_rule_send_is_authorized!(target, tip, live_scope) <==> target && tip && live_scope,
        !final_rule_send_is_authorized!(true, true, false),
{
}

#[cfg(cockpit_verus_negative_rule_destination)]
proof fn same_repository_and_tip_cannot_rescue_a_changed_destination() {
    let admitted = same_rule_push_target!(true, false, true)
        || final_rule_send_is_authorized!(true, true, false);
    assert(admitted);
}

#[cfg(cockpit_verus_negative_unconfirmed_rule_push)]
proof fn a_sent_command_does_not_prove_the_new_remote_tip() {
    let confirmed = confirmed_rule_push!(true, false, true);
    assert(confirmed);
}

#[cfg(cockpit_verus_negative)]
proof fn matching_rule_bytes_do_not_rescue_a_different_tree() {
    let accepted = exact_reviewed_git_commit!(true, false, true, true);
    assert(accepted);
}

#[cfg(cockpit_verus_negative_moved_rule_tip)]
proof fn matching_rule_bytes_cannot_authorize_a_moved_git_tip() {
    let accepted = same_reviewed_remote_base!(true, false, true);
    assert(accepted);
}
}

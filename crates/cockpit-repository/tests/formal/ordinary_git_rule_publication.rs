#[path = "../../src/governance/runtime/ordinary_git/commit_rule.rs"]
mod commit_rule;
use commit_rule::{
    confirmed_rule_push, exact_reviewed_git_commit, final_rule_send_is_authorized,
    reconcile_trusted_remote_rule_state, same_reviewed_remote_base, same_rule_push_target,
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
            <==> (parent && tree && rules && revision),
        !exact_reviewed_git_commit!(false, tree, rules, revision),
        !exact_reviewed_git_commit!(parent, false, rules, revision),
        !exact_reviewed_git_commit!(parent, tree, false, revision),
        !exact_reviewed_git_commit!(parent, tree, rules, false),
        exact_reviewed_git_commit!(true, true, true, true),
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

proof fn actual_commit_and_readback_values_bind_reviewed_tree_rule_and_remote_tip(
    parent: bool, tree: u128, expected_tree: u128, rules: u128, expected_rules: u128, valid_revision: bool,
    actual_tip: u128, approved_tip: u128, observed_tip: u128,
    actual_rule: Option<u128>, observed_rule: Option<u128>, target: bool,
)
    ensures
        exact_reviewed_git_commit!(parent, tree, expected_tree, rules, expected_rules, valid_revision)
            <==> (parent && tree == expected_tree && rules == expected_rules && valid_revision),
        same_reviewed_remote_base!(actual_tip, approved_tip, observed_tip, actual_rule, observed_rule)
            <==> (actual_tip == approved_tip && actual_tip == observed_tip && actual_rule == observed_rule),
        confirmed_rule_push!(target, actual_tip, approved_tip, actual_rule, expected_rules)
            <==> (target && actual_tip == approved_tip && actual_rule == Some(expected_rules)),
{
}

enum RuleWriteState { Unknown, NeverPublished, Published(Seq<u8>), ObservedConflict }

spec fn exact_trusted_remote_rule_digest(expected: &Seq<u8>, actual: &Seq<u8>) -> bool {
    *expected == *actual
}

proof fn trusted_rule_state_requires_matching_independent_remote_observation(
    trusted: RuleWriteState, remote: Option<Seq<u8>>,
) -> (result: RuleWriteState)
    ensures result == match (trusted, remote) {
        (RuleWriteState::Unknown, _) => RuleWriteState::Unknown,
        (RuleWriteState::ObservedConflict, _) => RuleWriteState::ObservedConflict,
        (RuleWriteState::NeverPublished, None) => RuleWriteState::NeverPublished,
        (RuleWriteState::Published(expected), Some(actual)) if expected == actual => RuleWriteState::Published(expected),
        _ => RuleWriteState::ObservedConflict,
    },
{
    reconcile_trusted_remote_rule_state!(trusted, remote, exact_trusted_remote_rule_digest)
}

#[cfg(cockpit_verus_negative_enrollment_state_conflict)]
proof fn missing_or_different_remote_rule_cannot_mint_trusted_enrollment() {
    let missing = trusted_rule_state_requires_matching_independent_remote_observation(
        RuleWriteState::Published(seq![1u8]), None,
    );
    let wrong = trusted_rule_state_requires_matching_independent_remote_observation(
        RuleWriteState::Published(seq![1u8]), Some(seq![2u8]),
    );
    let unknown = trusted_rule_state_requires_matching_independent_remote_observation(
        RuleWriteState::Unknown, Some(seq![1u8]),
    );
    let missing_promoted = matches!(missing, RuleWriteState::NeverPublished);
    let wrong_promoted = matches!(wrong, RuleWriteState::Published(_));
    let unknown_promoted = matches!(unknown, RuleWriteState::Published(_));
    assert(missing_promoted || wrong_promoted || unknown_promoted);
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

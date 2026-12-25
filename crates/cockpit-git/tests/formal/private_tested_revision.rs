#[path = "../../src/private_tested_revision/selection_rule.rs"]
mod selection_rule;
use selection_rule::{
    exact_optional_identity, matches_private_commit_content, final_authority_send_ready,
    final_commit_at_reviewed_source, local_ordinary_send_ready, matches_private_revision, private_head_still_current,
};
use vstd::prelude::*;

verus! {
proof fn private_tested_revision_requires_exact_head_tree_parent(
    head: bool, tree: bool, parent: bool,
    checkout: bool, branch: bool, final_head: bool, not_test_commit: bool,
    bare: bool, source: bool, prior: bool, config: bool, target: bool, time: bool,
)
    ensures matches_private_revision!(head, tree, parent) == (head && tree && parent),
        !matches_private_revision!(false, tree, parent),
        !matches_private_revision!(head, false, parent),
        !matches_private_revision!(head, tree, false),
        final_commit_at_reviewed_source!(checkout, branch, final_head, not_test_commit)
            <==> checkout && branch && final_head && not_test_commit,
        !final_commit_at_reviewed_source!(true, true, true, false),
        local_ordinary_send_ready!(bare, source, prior, config, target, time)
            <==> bare && source && prior && config && target && time,
        !local_ordinary_send_ready!(true, true, true, true, false, true),
{
}

spec fn exact_text(left: Seq<char>, right: Seq<char>) -> bool { left == right }
spec fn exact_value<T>(left: &T, right: &T) -> bool { *left == *right }

spec fn single_parent(parents: Seq<Seq<char>>) -> Option<Seq<char>> {
    if parents.len() == 1 { Some(parents[0]) } else { None }
}

proof fn actual_private_revision_requires_exact_head_tree_and_single_parent(
    head: Seq<char>, expected_head: Seq<char>, tree: Seq<char>, expected_tree: Seq<char>,
    parents: Seq<Seq<char>>, expected_parent: Seq<char>,
) -> (admitted: bool)
    ensures admitted <==> head == expected_head && tree == expected_tree
        && parents =~= seq![expected_parent],
{
    let admitted = matches_private_revision!(
        typed, head, expected_head, tree, expected_tree,
        parents, expected_parent, exact_text, single_parent
    );
    if parents.len() == 1 && parents[0] == expected_parent {
        assert(parents =~= seq![expected_parent]);
    }
    admitted
}

proof fn private_revision_return_requires_current_rechecked_head(
    head: Seq<char>, expected_head: Seq<char>, tree: Seq<char>, expected_tree: Seq<char>,
    parents: Seq<Seq<char>>, expected_parent: Seq<char>, rechecked_head: Seq<char>,
) -> (admitted: bool)
    ensures admitted <==> head == expected_head && tree == expected_tree
        && parents =~= seq![expected_parent] && rechecked_head == expected_head,
{
    actual_private_revision_requires_exact_head_tree_and_single_parent(
        head, expected_head, tree, expected_tree, parents, expected_parent
    ) && private_head_still_current!(head, rechecked_head, exact_text)
}

ghost struct GitTopology {
    repository_root: Seq<char>,
    git_dir: Seq<char>,
    common_dir: Seq<char>,
    branch: Option<Seq<char>>,
    head: Option<Seq<char>>,
}

spec fn exact_head_identity(observed: &Option<Seq<char>>, expected: &Seq<char>) -> bool {
    *observed == Some(*expected)
}

proof fn actual_final_commit_source_binds_three_checkout_paths_branch_and_head(
    current: GitTopology, expected: GitTopology, revision: Seq<char>, tested: Seq<char>,
) -> (admitted: bool)
    ensures admitted <==> current.repository_root == expected.repository_root
        && current.git_dir == expected.git_dir && current.common_dir == expected.common_dir
        && current.branch == expected.branch && current.head == Some(revision) && revision != tested,
{
    final_commit_at_reviewed_source!(typed, &current, &expected, &revision, &tested, exact_value, exact_head_identity)
}

proof fn final_commit_source_and_imported_content_require_actual_current_subject(
    current: GitTopology, expected: GitTopology, revision: Seq<char>, tested: Seq<char>,
    observed_tree: Seq<char>, expected_tree: Seq<char>, parents: Seq<Seq<char>>, expected_parent: Seq<char>,
) -> (admitted: bool)
    ensures admitted <==> current.repository_root == expected.repository_root
        && current.git_dir == expected.git_dir && current.common_dir == expected.common_dir
        && current.branch == expected.branch && current.head == Some(revision) && revision != tested
        && observed_tree == expected_tree && parents =~= seq![expected_parent],
{
    let source = actual_final_commit_source_binds_three_checkout_paths_branch_and_head(
        current, expected, revision, tested
    );
    let content = matches_private_commit_content!(
        observed_tree, expected_tree, parents, expected_parent, exact_text, single_parent
    );
    if parents.len() == 1 && parents[0] == expected_parent {
        assert(parents =~= seq![expected_parent]);
    }
    source && content
}

proof fn actual_local_send_requires_exact_prior_fetch_push_and_strict_time(
    bare: bool, source: bool, prior: Option<Seq<char>>, expected_parent: Seq<char>,
    private_config: bool, fetch: Option<Seq<char>>, push: Option<Seq<char>>, target: Seq<char>,
    now: u64, deadline: u64,
) -> (admitted: bool)
    ensures admitted <==> bare && source && prior == Some(expected_parent) && private_config
        && fetch == Some(target) && push == Some(target) && now < deadline,
{
    let configured = exact_optional_identity!(fetch, target, exact_text)
        && exact_optional_identity!(push, target, exact_text);
    local_ordinary_send_ready!(
        typed, bare, source, prior, expected_parent, private_config, configured, now, deadline, exact_text
    )
}

proof fn final_authority_send_requires_rechecked_exact_source_and_configured_target(
    authority: bool, current_transport: bool, current: GitTopology, expected: GitTopology,
    revision: Seq<char>, tested: Seq<char>, private_config: bool,
    fetch: Option<Seq<char>>, push: Option<Seq<char>>, configured_target: Seq<char>,
    now: u64, deadline: u64,
) -> (admitted: bool)
    ensures admitted <==> authority && current_transport && current.repository_root == expected.repository_root
        && current.git_dir == expected.git_dir && current.common_dir == expected.common_dir
        && current.branch == expected.branch && current.head == Some(revision) && revision != tested
        && private_config && fetch == Some(configured_target) && push == Some(configured_target)
        && now < deadline,
{
    let source = actual_final_commit_source_binds_three_checkout_paths_branch_and_head(
        current, expected, revision, tested,
    );
    let target = exact_optional_identity!(fetch, configured_target, exact_text)
        && exact_optional_identity!(push, configured_target, exact_text);
    final_authority_send_ready!(authority, current_transport, source, private_config, target, now, deadline)
}

#[cfg(cockpit_verus_negative_final_authority_drift)]
proof fn final_authority_drift_cannot_admit_any_send() {
    let expected = GitTopology {
        repository_root: seq!['r'], git_dir: seq!['g'], common_dir: seq!['c'],
        branch: Some(seq!['b']), head: Some(seq!['p']),
    };
    let target = seq!['r'];
    let wrong = seq!['x'];
    let revision = seq!['f'];
    let tested = seq!['t'];
    assert(target[0] == 'r' && wrong[0] == 'x' && revision[0] == 'f' && tested[0] == 't');
    assert(target != wrong && revision != wrong);
    let current = GitTopology { head: Some(revision), ..expected };
    let wrong_source = GitTopology { head: Some(wrong), ..current };
    let target_drift = final_authority_send_requires_rechecked_exact_source_and_configured_target(
        true, true, current, expected, revision, tested, true,
        Some(target), Some(wrong), target, 0, 1
    );
    let source_drift = final_authority_send_requires_rechecked_exact_source_and_configured_target(
        true, true, wrong_source, expected, revision, tested, true,
        Some(target), Some(target), target, 0, 1
    );
    let config_drift = final_authority_send_requires_rechecked_exact_source_and_configured_target(
        true, true, current, expected, revision, tested, false,
        Some(target), Some(target), target, 0, 1
    );
    let transport_drift = final_authority_send_requires_rechecked_exact_source_and_configured_target(
        true, false, current, expected, revision, tested, true,
        Some(target), Some(target), target, 0, 1
    );
    assert(!target_drift && !source_drift && !config_drift && !transport_drift);
    assert(target_drift || source_drift || config_drift);
}

#[cfg(cockpit_verus_negative_final_transport_drift)]
proof fn lost_bare_transport_cannot_admit_send_after_authority() {
    let expected = GitTopology {
        repository_root: seq!['r'], git_dir: seq!['g'], common_dir: seq!['c'],
        branch: Some(seq!['b']), head: Some(seq!['p']),
    };
    let current = GitTopology { head: Some(seq!['f']), ..expected };
    let admitted = final_authority_send_requires_rechecked_exact_source_and_configured_target(
        true, false, current, expected, seq!['f'], seq!['t'], true,
        Some(seq!['r']), Some(seq!['r']), seq!['r'], 0, 1
    );
    assert(!admitted);
    assert(admitted);
}

#[cfg(cockpit_verus_negative_wrong_private_head)]
proof fn wrong_head_cannot_admit_exact_tree_and_parent() {
    let admitted = actual_private_revision_requires_exact_head_tree_and_single_parent(
        seq!['x'], seq!['h'], seq!['t'], seq!['t'], seq![seq!['p']], seq!['p']
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative_wrong_private_tree)]
proof fn wrong_tree_cannot_admit_exact_head_and_parent() {
    let admitted = actual_private_revision_requires_exact_head_tree_and_single_parent(
        seq!['h'], seq!['h'], seq!['x'], seq!['t'], seq![seq!['p']], seq!['p']
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative_extra_private_parent)]
proof fn first_exact_parent_cannot_hide_an_additional_parent() {
    let admitted = actual_private_revision_requires_exact_head_tree_and_single_parent(
        seq!['h'], seq!['h'], seq!['t'], seq!['t'], seq![seq!['p'], seq!['x']], seq!['p']
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative_wrong_final_checkout)]
proof fn matching_final_head_cannot_hide_another_git_directory() {
    let expected = GitTopology {
        repository_root: seq!['r'], git_dir: seq!['g'], common_dir: seq!['c'],
        branch: Some(seq!['b']), head: Some(seq!['p']),
    };
    let current = GitTopology { git_dir: seq!['x'], head: Some(seq!['f']), ..expected };
    let admitted = actual_final_commit_source_binds_three_checkout_paths_branch_and_head(
        current, expected, seq!['f'], seq!['t']
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative_stale_private_head)]
proof fn a_changed_private_head_cannot_return_a_previously_valid_revision() {
    let admitted = private_revision_return_requires_current_rechecked_head(
        seq!['h'], seq!['h'], seq!['t'], seq!['t'], seq![seq!['p']], seq!['p'], seq!['x']
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative_wrong_send_target)]
proof fn different_configured_push_target_cannot_admit_exact_prior_and_deadline() {
    let admitted = actual_local_send_requires_exact_prior_fetch_push_and_strict_time(
        true, true, Some(seq!['p']), seq!['p'], true, Some(seq!['r']), Some(seq!['x']), seq!['r'], 0, 1
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative_wrong_send_prior)]
proof fn stale_remote_parent_cannot_admit_a_current_local_send() {
    let admitted = actual_local_send_requires_exact_prior_fetch_push_and_strict_time(
        true, true, Some(seq!['x']), seq!['p'], true, Some(seq!['r']), Some(seq!['r']), seq!['r'], 0, 1
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative_expired_send)]
proof fn exactly_expired_send_cannot_admit_even_with_exact_target_and_parent() {
    let admitted = actual_local_send_requires_exact_prior_fetch_push_and_strict_time(
        true, true, Some(seq!['p']), seq!['p'], true, Some(seq!['r']), Some(seq!['r']), seq!['r'], 1, 1
    );
    assert(admitted);
}

#[cfg(cockpit_verus_negative)]
proof fn exact_head_and_tree_allow_an_unrelated_parent() {
    let admitted = matches_private_revision!(true, true, false);
    assert(admitted);
}
}

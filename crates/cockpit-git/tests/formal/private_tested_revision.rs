#[path = "../../src/private_tested_revision/selection_rule.rs"]
mod selection_rule;
use selection_rule::{
    final_commit_at_reviewed_source, local_ordinary_send_ready, matches_private_revision,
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

#[cfg(cockpit_verus_negative)]
proof fn exact_head_and_tree_allow_an_unrelated_parent() {
    let admitted = matches_private_revision!(true, true, false);
    assert(admitted);
}
}

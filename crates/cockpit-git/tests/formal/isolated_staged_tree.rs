#[path = "../../src/isolated_staged_tree/selection_rule.rs"]
mod selection_rule;
use selection_rule::exact_private_tree_returned;
use vstd::prelude::*;

verus! {
proof fn returned_tree_binds_actual_index_delta_and_current_stage(
    full_tree_index_match: bool, exact_delta: bool, stage_still_current: bool,
)
    ensures
        exact_private_tree_returned!(full_tree_index_match, exact_delta, stage_still_current)
            == (full_tree_index_match && exact_delta && stage_still_current),
        !exact_private_tree_returned!(false, exact_delta, stage_still_current),
        !exact_private_tree_returned!(full_tree_index_match, false, stage_still_current),
        !exact_private_tree_returned!(full_tree_index_match, exact_delta, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn stale_stage_alone_may_return_tree() {
    let exact_tree = exact_private_tree_returned!(true, true, false);
    assert(exact_tree);
}
}

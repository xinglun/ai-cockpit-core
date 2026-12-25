#[path = "../../src/isolated_staged_tree/selection_rule.rs"]
mod selection_rule;
use selection_rule::{exact_private_tree_returned, exact_staged_review_matches};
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

ghost struct StagedRegularFileReview {
    head_oid: Seq<char>,
    index_digest: Seq<char>,
    blob_oid: Seq<char>,
    bytes: Seq<u8>,
}

spec fn exact_value<T>(left: &T, right: &T) -> bool { *left == *right }

spec fn strip_final_nul(delta: Seq<u8>) -> Option<Seq<u8>> {
    if delta.len() > 0 && delta.last() == 0u8 {
        Some(delta.drop_last())
    } else {
        None
    }
}

proof fn actual_tree_return_requires_exact_review_digest_and_one_raw_delta(
    actual_index: Seq<char>, expected: StagedRegularFileReview,
    delta: Seq<u8>, path: Seq<u8>, current: Option<StagedRegularFileReview>,
) -> (accepted: bool)
    ensures accepted <==> actual_index == expected.index_digest
        && delta =~= path.push(0u8) && current == Some(expected),
{
    let current_ref = match current { Some(value) => Some(&value), None => None };
    let accepted = exact_private_tree_returned!(
        typed, &actual_index, &expected, delta, path, current_ref, exact_value, strip_final_nul
    );
    if delta.len() > 0 && delta.last() == 0u8 {
        assert(delta =~= delta.drop_last().push(0u8));
    }
    if delta =~= path.push(0u8) {
        assert(delta.len() > 0 && delta.last() == 0u8);
        assert(delta.drop_last() =~= path);
    }
    accepted
}

#[cfg(cockpit_verus_negative_staged_delta_substitution)]
proof fn another_raw_path_cannot_return_a_tree_with_the_same_index_and_review() {
    let expected = StagedRegularFileReview {
        head_oid: seq!['h'], index_digest: seq!['i'], blob_oid: seq!['b'], bytes: seq![1u8],
    };
    let exact_tree = actual_tree_return_requires_exact_review_digest_and_one_raw_delta(
        seq!['i'], expected, seq![b'b', 0u8], seq![b'a'], Some(expected)
    );
    assert(exact_tree);
}

#[cfg(cockpit_verus_negative_staged_index_substitution)]
proof fn another_index_digest_cannot_return_a_tree_with_the_same_delta_and_review() {
    let expected = StagedRegularFileReview {
        head_oid: seq!['h'], index_digest: seq!['i'], blob_oid: seq!['b'], bytes: seq![1u8],
    };
    let exact_tree = actual_tree_return_requires_exact_review_digest_and_one_raw_delta(
        seq!['j'], expected, seq![b'a', 0u8], seq![b'a'], Some(expected)
    );
    assert(exact_tree);
}

#[cfg(cockpit_verus_negative)]
proof fn stale_stage_alone_may_return_tree() {
    let exact_tree = exact_private_tree_returned!(true, true, false);
    assert(exact_tree);
}
}

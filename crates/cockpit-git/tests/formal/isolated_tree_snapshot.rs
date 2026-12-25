#[path = "../../src/isolated_tree_snapshot/selection_rule.rs"]
mod selection_rule;
use selection_rule::exact_snapshot_observed;
use vstd::prelude::*;

verus! {
proof fn snapshot_acceptance_requires_paths_and_raw_blob_identities(paths: bool, hashes: bool)
    ensures exact_snapshot_observed!(paths, hashes) == (paths && hashes),
        !exact_snapshot_observed!(false, hashes),
        !exact_snapshot_observed!(paths, false),
{
}

ghost struct TreeEntry {
    path: Seq<char>,
    oid: Seq<char>,
    executable: bool,
    size: nat,
}

spec fn path_sequence(entries: Seq<TreeEntry>) -> Seq<Seq<char>> {
    entries.map_values(|entry: TreeEntry| entry.path)
}

spec fn expected_paths(entries: Seq<TreeEntry>) -> Set<Seq<char>> {
    path_sequence(entries).to_set()
}

spec fn ordered_paths_equal(observed: Set<Seq<char>>, expected: Set<Seq<char>>) -> bool {
    observed == expected
}

spec fn ordered_hashes_equal(observed: Seq<Seq<char>>, entries: Seq<TreeEntry>) -> bool {
    observed == entries.map_values(|entry: TreeEntry| entry.oid)
}

proof fn path_set_cardinality_excludes_duplicate_paths(paths: Seq<Seq<char>>)
    ensures paths.to_set().len() <= paths.len(),
        paths.to_set().len() == paths.len() ==> paths.no_duplicates(),
    decreases paths.len(),
{
    if paths.len() > 0 {
        let tail = paths.drop_first();
        path_set_cardinality_excludes_duplicate_paths(tail);
        let set = tail.to_set();
        assert forall |item: Seq<char>| #[trigger] paths.to_set().contains(item) <==> set.insert(paths[0]).contains(item) by {
            if paths.to_set().contains(item) {
                assert(paths.contains(item));
                let position = choose |position: int| 0 <= position < paths.len() && paths[position] == item;
                if position > 0 {
                    assert(tail[position-1] == paths[position]);
                    assert(tail.contains(item));
                    assert(set.contains(item));
                }
            }
            if set.insert(paths[0]).contains(item) {
                if item == paths[0] {
                    assert(paths.contains(item));
                } else {
                    assert(tail.contains(item));
                    let position = choose |position: int| 0 <= position < tail.len() && tail[position] == item;
                    assert(paths[position+1] == item);
                    assert(paths.contains(item));
                }
            }
        }
        assert(paths.to_set() =~= set.insert(paths[0]));
        if set.contains(paths[0]) {
            assert(set.insert(paths[0]) =~= set);
        } else {
            assert(paths.to_set().len() == set.len() + 1);
            if paths.to_set().len() == paths.len() {
                assert(tail.no_duplicates());
                assert forall |i: int, j: int| 0 <= i < j < paths.len() implies
                    paths[i] != paths[j] by {
                    if i == 0 {
                        assert(tail[j-1] == paths[j]);
                        assert(tail.contains(paths[j]));
                    } else {
                        assert(tail[i-1] != tail[j-1]);
                    }
                }
            }
        }
    } else {
        assert(paths.to_set() =~= Set::empty());
        assert(paths.no_duplicates());
    }
}

proof fn actual_snapshot_requires_all_paths_and_ordered_hash_per_requested_entry(
    observed_paths: Set<Seq<char>>,
    observed_hashes: Option<Seq<Seq<char>>>,
    entries: Seq<TreeEntry>,
) -> (accepted: bool)
    ensures accepted <==> observed_paths == expected_paths(entries)
        && expected_paths(entries).len() == entries.len()
        && observed_hashes.is_some() && observed_hashes.unwrap().len() == entries.len()
        && (forall |i: int| 0 <= i < entries.len() ==> observed_hashes.unwrap()[i] == entries[i].oid),
        accepted ==> observed_paths.len() == entries.len(),
        accepted ==> (forall |i: int| 0 <= i < entries.len() ==> observed_paths.contains(entries[i].path)),
        accepted ==> (forall |i: int, j: int| 0 <= i < j < entries.len() ==> entries[i].path != entries[j].path),
{
    let paths = expected_paths(entries);
    let accepted = exact_snapshot_observed!(
        typed, observed_paths, paths, observed_hashes, entries, ordered_paths_equal, ordered_hashes_equal
    );
    if observed_hashes.is_some() {
        let expected = entries.map_values(|entry: TreeEntry| entry.oid);
        assert(expected.len() == entries.len());
        assert forall |i: int| 0 <= i < entries.len() implies expected[i] == entries[i].oid by {}
        if observed_hashes.unwrap().len() == entries.len()
            && (forall |i: int| 0 <= i < entries.len() ==> observed_hashes.unwrap()[i] == entries[i].oid)
        {
            assert(observed_hashes.unwrap() =~= expected);
        }
    }
    if accepted {
        path_set_cardinality_excludes_duplicate_paths(path_sequence(entries));
        assert(path_sequence(entries).len() == entries.len());
        assert(path_sequence(entries).no_duplicates());
        assert forall |i: int| 0 <= i < entries.len() implies observed_paths.contains(entries[i].path) by {
            assert(path_sequence(entries)[i] == entries[i].path);
            assert(path_sequence(entries).contains(entries[i].path));
        }
        assert forall |i: int, j: int| 0 <= i < j < entries.len() implies entries[i].path != entries[j].path by {
            assert(path_sequence(entries)[i] == entries[i].path);
            assert(path_sequence(entries)[j] == entries[j].path);
        }
    }
    accepted
}

#[cfg(cockpit_verus_negative_snapshot_reordered_blobs)]
proof fn reordered_expected_blob_identities_cannot_be_accepted_as_exact_snapshot() {
    let entries = seq![
        TreeEntry { path: seq!['a'], oid: seq!['1'], executable: false, size: 1 },
        TreeEntry { path: seq!['b'], oid: seq!['2'], executable: false, size: 1 },
    ];
    assert(path_sequence(entries) =~= seq![seq!['a'], seq!['b']]);
    assert(path_sequence(entries)[0][0] == 'a');
    assert(path_sequence(entries)[1][0] == 'b');
    assert(path_sequence(entries)[0] != path_sequence(entries)[1]);
    assert forall |i: int, j: int| 0 <= i < j < path_sequence(entries).len() implies
        path_sequence(entries)[i] != path_sequence(entries)[j] by {
        assert(i == 0 && j == 1);
    }
    assert(path_sequence(entries).no_duplicates());
    let reversed = seq![seq!['2'], seq!['1']];
    assert(reversed[0][0] == '2');
    assert(entries[0].oid[0] == '1');
    assert(reversed[0] != entries[0].oid);
    let verified = actual_snapshot_requires_all_paths_and_ordered_hash_per_requested_entry(
        expected_paths(entries), Some(reversed), entries
    );
    if verified { assert(reversed[0] == entries[0].oid); }
    assert(!verified);
    assert(verified);
}

#[cfg(cockpit_verus_negative_snapshot_extra_path)]
proof fn an_extra_path_cannot_be_accepted_even_with_exact_requested_blob_identity() {
    let entries = seq![TreeEntry { path: seq!['a'], oid: seq!['1'], executable: false, size: 1 }];
    assert(path_sequence(entries) =~= seq![seq!['a']]);
    let extra = seq!['b'];
    let observed = set![seq!['a'], extra];
    assert(extra[0] == 'b');
    assert(entries[0].path[0] == 'a');
    assert(extra != entries[0].path);
    assert(!path_sequence(entries).contains(extra));
    assert(!expected_paths(entries).contains(extra));
    assert(observed.contains(extra));
    let verified = actual_snapshot_requires_all_paths_and_ordered_hash_per_requested_entry(
        observed, Some(seq![seq!['1']]), entries
    );
    assert(!verified);
    assert(verified);
}

#[cfg(cockpit_verus_negative_snapshot_duplicate_path)]
proof fn duplicate_path_cannot_claim_two_exact_blob_observations() {
    let entries = seq![
        TreeEntry { path: seq!['a'], oid: seq!['1'], executable: false, size: 1 },
        TreeEntry { path: seq!['a'], oid: seq!['2'], executable: false, size: 1 },
    ];
    assert(path_sequence(entries) =~= seq![seq!['a'], seq!['a']]);
    let verified = actual_snapshot_requires_all_paths_and_ordered_hash_per_requested_entry(
        expected_paths(entries), Some(seq![seq!['1'], seq!['2']]), entries
    );
    assert(!verified);
    assert(verified);
}

#[cfg(cockpit_verus_negative)]
proof fn exact_blob_hashes_without_exact_paths_can_be_a_snapshot() {
    let verified = exact_snapshot_observed!(false, true);
    assert(verified);
}
}

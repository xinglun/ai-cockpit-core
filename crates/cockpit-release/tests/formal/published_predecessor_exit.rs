use vstd::prelude::*;

#[path = "../../src/published_predecessor/rule.rs"]
mod rule;

use rule::{predecessor_exact_exit, predecessor_exit, retain_latest_eligible_version, version_precedes};

verus! {
    enum PublishedPredecessorExit {
        RetryInventory,
        UseExactPredecessor,
        RetryWithExpectedTag,
        ReviewInventory,
        RetryWithoutPredecessor,
        FirstRelease,
    }

    fn select_exit(
        observed: bool,
        expected: bool,
        selected: bool,
        matches: bool,
        first_verified: bool,
    ) -> (exit: PublishedPredecessorExit)
        ensures
            (exit is RetryInventory) <==> !observed,
            (exit is UseExactPredecessor) <==> observed && expected && selected && matches,
            (exit is RetryWithExpectedTag) <==> observed && expected && !(selected && matches),
            (exit is ReviewInventory) <==> observed && !expected && !first_verified,
            (exit is RetryWithoutPredecessor) <==> observed && !expected && first_verified && selected,
            (exit is FirstRelease) <==> observed && !expected && first_verified && !selected,
    {
        predecessor_exit!(observed, expected, selected, matches, first_verified)
    }

    fn release_selection_has_explicit_retry_exits() {
        let initial = select_exit(false, false, false, false, false);
        let stale = select_exit(true, true, true, false, false);
        let corrected = select_exit(true, true, true, true, false);
        let first_with_tag = select_exit(true, false, true, false, true);
        let first_without_tag = select_exit(true, false, false, false, true);
        let mut tags = Vec::new();
        tags.push(([2u64, 0, 1], "v2.0.1"));
        tags.push(([1u64, 9, 9], "v1.9.9"));
        tags.push(([2u64, 0, 3], "v2.0.3"));
        let ghost observed = tags@;
        let best = latest_eligible_release_fold(tags, [2, 0, 2]);
        proof {
            assert(initial is RetryInventory);
            assert(stale is RetryWithExpectedTag);
            assert(corrected is UseExactPredecessor);
            assert(first_with_tag is RetryWithoutPredecessor);
            assert(first_without_tag is FirstRelease);
            assert(observed.len() == 3);
            assert(ordered_version_less(observed[0].0, [2, 0, 2]));
            assert(best.is_some());
            let found = best.unwrap();
            assert(!ordered_version_less(found.0, observed[0].0));
            let index = choose |j: int| 0 <= j < observed.len() && observed[j] == found;
            assert(index == 0);
            assert(found.1@ == "v2.0.1"@);
        }
    }

    spec fn ordered_version_less(left: [u64; 3], right: [u64; 3]) -> bool {
        left[0] < right[0]
            || (left[0] == right[0] && left[1] < right[1])
            || (left[0] == right[0] && left[1] == right[1] && left[2] < right[2])
    }

    fn retain_exact_latest_prior_release<T: Copy>(
        previous: Option<([u64; 3], T)>,
        incoming: ([u64; 3], T),
        target: [u64; 3],
    ) -> (selected: Option<([u64; 3], T)>)
        requires match previous {
            Some(prior) => ordered_version_less(prior.0, target),
            None => true,
        },
        ensures
            !ordered_version_less(incoming.0, target) ==> selected == previous,
            ordered_version_less(incoming.0, target) ==> (
                match previous {
                    Some(prior) if ordered_version_less(incoming.0, prior.0) => selected == previous,
                    _ => selected == Some(incoming),
                }),
            match selected {
                Some(found) => ordered_version_less(found.0, target),
                None => !ordered_version_less(incoming.0, target) && previous.is_none(),
            },
    {
        retain_latest_eligible_version!(previous, incoming, target)
    }

    fn latest_eligible_release_fold<T: Copy>(
        entries: Vec<([u64; 3], T)>,
        target: [u64; 3],
    ) -> (selected: Option<([u64; 3], T)>)
        ensures
            match selected {
                Some(found) => ordered_version_less(found.0, target)
                    && (exists |j: int| 0 <= j < entries@.len() && #[trigger] entries@[j] == found)
                    && (forall |j: int| 0 <= j < entries@.len() && ordered_version_less(#[trigger] entries@[j].0, target)
                        ==> !ordered_version_less(found.0, entries@[j].0)),
                None => forall |j: int| 0 <= j < entries@.len() ==> !ordered_version_less(#[trigger] entries@[j].0, target),
            },
    {
        let mut selected = None::<([u64; 3], T)>;
        let mut index: usize = 0;
        while index < entries.len()
            invariant
                index <= entries.len(),
                match selected {
                    Some(found) => ordered_version_less(found.0, target)
                        && (exists |j: int| 0 <= j < index && #[trigger] entries@[j] == found)
                        && (forall |j: int| 0 <= j < index && ordered_version_less(#[trigger] entries@[j].0, target)
                            ==> !ordered_version_less(found.0, entries@[j].0)),
                    None => forall |j: int| 0 <= j < index ==> !ordered_version_less(#[trigger] entries@[j].0, target),
                },
            decreases entries.len() - index,
        {
            let incoming = entries[index];
            let ghost prior = selected;
            selected = retain_exact_latest_prior_release(selected, incoming, target);
            proof {
                if selected == prior {
                    match selected {
                        Some(found) => {
                            assert forall |j: int| 0 <= j < index + 1 && ordered_version_less(#[trigger] entries@[j].0, target)
                                implies !ordered_version_less(found.0, entries@[j].0) by {
                                if j == index {
                                    assert(incoming == entries@[j]);
                                    assert(!ordered_version_less(found.0, incoming.0));
                                }
                            }
                            assert(exists |j: int| 0 <= j < index + 1 && #[trigger] entries@[j] == found);
                        }
                        None => {
                            assert forall |j: int| 0 <= j < index + 1 implies
                                !ordered_version_less(#[trigger] entries@[j].0, target) by {
                                if j == index {
                                    assert(incoming == entries@[j]);
                                }
                            }
                        }
                    }
                } else {
                    assert(selected == Some(incoming));
                    assert(ordered_version_less(incoming.0, target));
                    assert(exists |j: int| 0 <= j < index + 1 && #[trigger] entries@[j] == incoming) by {
                        assert(entries@[index as int] == incoming);
                    }
                    assert forall |j: int| 0 <= j < index + 1 && ordered_version_less(#[trigger] entries@[j].0, target)
                        implies !ordered_version_less(incoming.0, entries@[j].0) by {
                        if j == index {
                            assert(incoming == entries@[j]);
                        } else {
                            match prior {
                                Some(found) => {
                                    assert(!ordered_version_less(incoming.0, found.0));
                                    assert(!ordered_version_less(found.0, entries@[j].0));
                                }
                                None => {}
                            }
                        }
                    }
                }
            }
            index += 1;
        }
        selected
    }

    fn exact_published_predecessor_tag_selects_the_only_valid_exit(
        observed: bool, expected: Option<&str>, selected: Option<&str>, first_verified: bool,
    ) -> (exit: PublishedPredecessorExit)
        ensures
            (exit is RetryInventory) <==> !observed,
            (exit is UseExactPredecessor) <==> observed && match (expected, selected) {
                (Some(expected), Some(selected)) => expected@ == selected@,
                _ => false,
            },
            (exit is RetryWithExpectedTag) <==> observed && expected.is_some()
                && !(match (expected, selected) {
                    (Some(expected), Some(selected)) => expected@ == selected@,
                    _ => false,
                }),
            (exit is ReviewInventory) <==> observed && expected.is_none() && !first_verified,
            (exit is RetryWithoutPredecessor) <==> observed && expected.is_none() && first_verified && selected.is_some(),
            (exit is FirstRelease) <==> observed && expected.is_none() && first_verified && selected.is_none(),
    {
        predecessor_exact_exit!(observed, expected, selected, first_verified)
    }

    #[cfg(cockpit_verus_negative_exact_predecessor_tag)]
    fn distinct_selected_tag_cannot_be_the_expected_predecessor() {
        let exit = exact_published_predecessor_tag_selects_the_only_valid_exit(
            true, Some("v2.0.1"), Some("v2.0.0"), false,
        );
        proof { assert(exit is UseExactPredecessor); }
    }

    #[cfg(cockpit_verus_negative_whole_predecessor_fold)]
    fn fold_cannot_return_a_submaximal_eligible_release() {
        let mut entries = Vec::new();
        entries.push(([2u64, 0, 1], 21u64));
        entries.push(([1u64, 9, 9], 19u64));
        entries.push(([2u64, 0, 3], 23u64));
        let selected = latest_eligible_release_fold(entries, [2, 0, 2]);
        proof { assert(selected == Some(([1, 9, 9], 19u64))); }
    }

    #[cfg(cockpit_verus_negative_predecessor_order)]
    fn older_prior_cannot_displace_the_latest_eligible_release() {
        let selected = retain_exact_latest_prior_release(
            Some(([2, 0, 1], 21)), ([1, 9, 9], 19), [2, 0, 2],
        );
        proof {
            assert(selected == Some(([1, 9, 9], 19u64)));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn another_older_release_can_satisfy_n_minus_one() {
        let exit = select_exit(true, true, true, false, false);
        proof {
            assert(exit is UseExactPredecessor);
        }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../src/published_predecessor/rule.rs"]
mod rule;

use rule::predecessor_exit;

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
        proof {
            assert(initial is RetryInventory);
            assert(stale is RetryWithExpectedTag);
            assert(corrected is UseExactPredecessor);
            assert(first_with_tag is RetryWithoutPredecessor);
            assert(first_without_tag is FirstRelease);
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

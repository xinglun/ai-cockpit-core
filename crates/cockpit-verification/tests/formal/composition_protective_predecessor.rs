use vstd::prelude::*;

#[allow(unused_macros)]
#[path = "../../src/composition/protective_predecessor_rule.rs"]
mod rule;

use rule::keep_protective_predecessor;

verus! {
    fn refusal_cannot_displace_retained_cleanup(
        latest_is_no_worktree_refusal: bool,
        preceding_effect_retains_cleanup: bool,
    ) -> (keep: bool)
        ensures
            latest_is_no_worktree_refusal && preceding_effect_retains_cleanup ==> keep,
            !latest_is_no_worktree_refusal || !preceding_effect_retains_cleanup ==> !keep,
    {
        keep_protective_predecessor!(latest_is_no_worktree_refusal, preceding_effect_retains_cleanup)
    }

    #[cfg(cockpit_verus_negative)]
    fn refusal_can_displace_retained_cleanup() {
        let keep = refusal_cannot_displace_retained_cleanup(true, true);
        proof {
            assert(!keep);
        }
    }
}

fn main() {}

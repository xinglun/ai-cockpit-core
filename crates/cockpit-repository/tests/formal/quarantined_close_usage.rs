use vstd::prelude::*;

#[path = "../../src/repository_facade/close_usage_rule.rs"]
mod rule;

use rule::{may_read_live_close_usage, must_validate_live_archive_usage};

verus! {
    fn use_live_usage(has_finish_snapshot: bool, quarantined: bool) -> (use_live: bool)
        ensures
            quarantined ==> !use_live,
            has_finish_snapshot ==> !use_live,
            !quarantined && !has_finish_snapshot ==> use_live,
    {
        may_read_live_close_usage!(has_finish_snapshot, quarantined)
    }

    fn archive_requires_current_usage_unless_exactly_bound_advisory(
        bound: bool, advisory: bool,
    ) -> (use_live: bool)
        ensures use_live == (!bound || !advisory),
    {
        must_validate_live_archive_usage!(bound, advisory)
    }

    #[cfg(cockpit_verus_negative)]
    fn quarantined_close_can_reread_live_usage() {
        let use_live = use_live_usage(false, true);
        let unbound = archive_requires_current_usage_unless_exactly_bound_advisory(false, true);
        let measured = archive_requires_current_usage_unless_exactly_bound_advisory(true, false);
        proof {
            assert(use_live || !unbound || !measured);
        }
    }
}

fn main() {}

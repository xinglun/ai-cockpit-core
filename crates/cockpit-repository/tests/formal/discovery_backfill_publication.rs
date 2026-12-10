use vstd::prelude::*;

#[path = "../../src/cleanup_recheck/discovery_backfill_rule.rs"]
mod rule;

use rule::may_publish_backfill;

verus! {
    fn backfill_stage_and_commit_are_fenced(
        directory_current_at_admission: bool,
        lock_current_at_admission: bool,
        generation_current_at_admission: bool,
        directory_current_at_commit: bool,
        lock_current_at_commit: bool,
        generation_current_at_commit: bool,
    ) -> (effects: (bool, bool))
        ensures
            effects.0 <==> (directory_current_at_admission && lock_current_at_admission && generation_current_at_admission),
            effects.1 <==> (effects.0 && directory_current_at_commit && lock_current_at_commit && generation_current_at_commit),
    {
        let stage = may_publish_backfill!(directory_current_at_admission, lock_current_at_admission, generation_current_at_admission);
        let commit = stage && may_publish_backfill!(directory_current_at_commit, lock_current_at_commit, generation_current_at_commit);
        (stage, commit)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_stale_backfill_writer_can_commit() {
        let effects = backfill_stage_and_commit_are_fenced(true, true, true, true, true, false);
        proof {
            assert(effects.1);
        }
    }
}

fn main() {}

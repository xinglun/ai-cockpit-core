use vstd::prelude::*;

#[path = "../../src/cleanup_recheck/discovery_backfill_rule.rs"]
mod rule;

use rule::may_publish_backfill;

verus! {
    fn backfill_stage_and_commit_are_fenced(
        pinned_directory: (u64, u64),
        pinned_lock: Option<(u64, u64)>,
        observed_generation: Option<(u64, u64)>,
        admission_directory: (u64, u64),
        admission_lock: Option<(u64, u64)>,
        admission_generation: Option<(u64, u64)>,
        commit_directory: (u64, u64),
        commit_lock: Option<(u64, u64)>,
        commit_generation: Option<(u64, u64)>,
    ) -> (effects: (bool, bool))
        ensures
            effects.0 <==> (
                pinned_directory == admission_directory
                && pinned_lock.is_some() && pinned_lock == admission_lock
                && observed_generation == admission_generation
            ),
            effects.1 <==> (
                effects.0
                && pinned_directory == commit_directory
                && pinned_lock.is_some() && pinned_lock == commit_lock
                && observed_generation == commit_generation
            ),
    {
        let stage = may_publish_backfill!(
            pinned_directory => admission_directory,
            pinned_lock => admission_lock,
            observed_generation => admission_generation
        );
        let commit = stage && may_publish_backfill!(
            pinned_directory => commit_directory,
            pinned_lock => commit_lock,
            observed_generation => commit_generation
        );
        (stage, commit)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_stale_backfill_writer_can_commit() {
        let effects = backfill_stage_and_commit_are_fenced(
            (1, 2), Some((1, 3)), Some((1, 4)),
            (1, 2), Some((1, 3)), Some((1, 4)),
            (1, 2), Some((1, 3)), Some((1, 5)),
        );
        proof {
            assert(effects.1);
        }
    }
}

fn main() {}

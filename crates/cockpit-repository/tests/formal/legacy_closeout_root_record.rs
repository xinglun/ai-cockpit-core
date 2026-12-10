use vstd::prelude::*;

#[path = "../../src/legacy_closeout_root_record_rule.rs"]
mod rule;

use rule::{matches_registered_legacy_source, may_record_exact_legacy_root_plan};

verus! {
    fn exact_root_plan(
        prepared: bool,
        exact_subject: bool,
        exact_plan: bool,
        exact_registration: bool,
        exact_requirement: bool,
    ) -> (admitted: bool)
        ensures admitted == (
            prepared && exact_subject && exact_plan && exact_registration && exact_requirement
        ),
    {
        may_record_exact_legacy_root_plan!(
            prepared,
            exact_subject,
            exact_plan,
            exact_registration,
            exact_requirement
        )
    }

    fn exact_registered_source(
        exact_directory: bool,
        exact_head: bool,
        exact_snapshot: bool,
        exact_common_dir: bool,
    ) -> (admitted: bool)
        ensures admitted == (exact_directory && exact_head && exact_snapshot && exact_common_dir),
    {
        matches_registered_legacy_source!(exact_directory, exact_head, exact_snapshot, exact_common_dir)
    }

    #[cfg(cockpit_verus_negative)]
    fn wrong_source_snapshot_must_not_authorize_legacy_root() {
        let admitted = exact_registered_source(true, true, false, true);
        proof {
            assert(admitted);
        }
    }
}

fn main() {}

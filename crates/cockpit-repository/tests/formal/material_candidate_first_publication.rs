use vstd::prelude::*;

#[path = "../../src/material_candidate_first_publication_rule.rs"]
mod rule;

use rule::{may_begin_first_candidate_publication, may_persist_first_candidate_receipt};

verus! {
    fn begin_first_publication(
        exact_checkpoint: bool,
        exact_current_plan: bool,
    ) -> (admitted: bool)
        ensures admitted == (exact_checkpoint && exact_current_plan),
    {
        may_begin_first_candidate_publication!(exact_checkpoint, exact_current_plan)
    }

    fn persist_first_receipt(
        exact_checkpoint: bool,
        exact_current_plan: bool,
        requires_native_custody: bool,
        native_custody_matches: bool,
    ) -> (admitted: bool)
        ensures
            admitted == ((exact_checkpoint && exact_current_plan)
                && (!requires_native_custody || native_custody_matches)),
            admitted ==> exact_checkpoint && exact_current_plan,
            admitted && requires_native_custody ==> native_custody_matches,
    {
        may_persist_first_candidate_receipt!(
            exact_checkpoint,
            exact_current_plan,
            requires_native_custody,
            native_custody_matches
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn wrong_custody_must_not_publish_first_receipt() {
        let admitted = persist_first_receipt(true, true, true, false);
        proof {
            assert(admitted);
        }
    }
}

fn main() {}

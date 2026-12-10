use vstd::prelude::*;

#[path = "../../src/material_candidate_binding_rule.rs"]
mod rule;

use rule::may_preserve_after_capture;

verus! {
    fn preserve_after_capture(
        contract_matches: bool,
        summary_matches: bool,
        worktree_matches: bool,
    ) -> (preserve: bool)
        ensures
            preserve <==> (contract_matches && summary_matches && worktree_matches),
            (!contract_matches || !summary_matches || !worktree_matches) ==> !preserve,
    {
        may_preserve_after_capture!(contract_matches, summary_matches, worktree_matches)
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_worktree_must_not_be_preserved_as_current() {
        let preserve = preserve_after_capture(true, true, false);
        proof {
            assert(preserve);
        }
    }
}

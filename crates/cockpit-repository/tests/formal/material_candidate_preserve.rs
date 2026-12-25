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

    fn preserve_requires_the_exact_observed_contract_summary_and_worktree(
        contract: u128, expected_contract: u128, summary: u128, expected_summary: u128,
        worktree: u128, expected_worktree: u128,
    ) -> (preserve: bool)
        ensures preserve <==> (contract == expected_contract && summary == expected_summary && worktree == expected_worktree),
    {
        may_preserve_after_capture!(contract, expected_contract, summary, expected_summary, worktree, expected_worktree)
    }

    #[cfg(cockpit_verus_negative)]
    fn changed_worktree_must_not_be_preserved_as_current() {
        let preserve = preserve_after_capture(true, true, false);
        proof {
            assert(preserve);
        }
    }
}

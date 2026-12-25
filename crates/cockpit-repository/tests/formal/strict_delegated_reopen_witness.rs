use vstd::prelude::*;

#[path = "../../src/archived_reopen/strict_delegated/witness_rule.rs"]
mod rule;

use rule::exact_delegated_reopen_witness;

verus! {
    fn exact_current_witness_and_approval_before_mutation(
        target_approval: bool,
        checkout: bool,
        owner: bool,
        manifest: bool,
        finish: bool,
        tag: bool,
        decision_approval: bool,
    ) -> (accepted: bool)
        ensures
            accepted <==> (
                target_approval && checkout && owner && manifest && finish && tag
                    && decision_approval
            ),
    {
        exact_delegated_reopen_witness!(
            target_approval, checkout, owner, manifest, finish, tag, decision_approval
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_decision_approval_cannot_authorize_mutation() {
        let accepted = exact_current_witness_and_approval_before_mutation(
            true, true, true, true, true, true, false,
        );
        proof {
            assert(accepted);
        }
    }
}

fn main() {}

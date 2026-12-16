use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/governance_rule_change/rule.rs"]
mod rule;
use rule::same_rule_authority;

verus! {
    fn exact_authority_lineage_is_required(
        reviewed_epoch: u64, current_epoch: u64, snapshot_matches: bool,
    ) -> (matched: bool)
        ensures matched <==> reviewed_epoch != 0 && reviewed_epoch == current_epoch && snapshot_matches,
    {
        same_rule_authority!(reviewed_epoch, current_epoch, snapshot_matches)
    }

    #[cfg(cockpit_verus_negative)]
    fn same_epoch_does_not_authorize_another_lineage() {
        let matched = exact_authority_lineage_is_required(1, 1, false);
        proof { assert(matched); }
    }
}

fn main() {}

use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/governance_rule_change/rule.rs"]
mod rule;
use rule::{exact_rule_authority_lineage, same_rule_authority};

verus! {
    struct RuleAuthorityVersion<'a> { epoch: u64, snapshot: &'a str }

    fn exact_authority_lineage_is_required(
        reviewed: &RuleAuthorityVersion, current: &RuleAuthorityVersion,
    ) -> (matched: bool)
        ensures matched <==> reviewed.epoch != 0 && reviewed.epoch == current.epoch
            && reviewed.snapshot@ == current.snapshot@,
    {
        exact_rule_authority_lineage!(reviewed, current)
    }

    #[cfg(cockpit_verus_negative)]
    fn same_epoch_does_not_authorize_another_lineage() {
        let reviewed = RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000002" };
        let current = RuleAuthorityVersion { epoch: 1, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000003" };
        let matched = exact_authority_lineage_is_required(&reviewed, &current);
        proof { assert(matched); }
    }

    #[cfg(cockpit_verus_negative_lineage_zero_epoch)]
    fn an_exact_snapshot_never_authorizes_the_zero_epoch() {
        let reviewed = RuleAuthorityVersion { epoch: 0, snapshot: "sha256:0000000000000000000000000000000000000000000000000000000000000002" };
        let current = RuleAuthorityVersion { epoch: 0, snapshot: reviewed.snapshot };
        let matched = exact_authority_lineage_is_required(&reviewed, &current);
        proof { assert(matched); }
    }

}

fn main() {}

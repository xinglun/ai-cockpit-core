use vstd::prelude::*;

#[path = "../../src/incremental_impact/skip_rule.rs"]
mod rule;

use rule::{
    matches_hosted_impact_route, may_accept_unchanged_native_gate,
    may_use_hosted_workspace_subset,
};

verus! {
    fn unchanged_gate_requires_verified_quality_scope(
        quality_route: bool,
        independently_verified: bool,
        is_selected: bool,
    ) -> (may_skip: bool)
        ensures may_skip <==> (quality_route && independently_verified && !is_selected),
                is_selected ==> !may_skip,
    {
        may_accept_unchanged_native_gate!(quality_route, independently_verified, is_selected)
    }

    fn only_matching_events_can_use_hosted_impact(
        pr_event: bool, pr_stage: bool, push_event: bool, merge_stage: bool,
    ) -> (matched: bool)
        ensures matched <==> ((pr_event && pr_stage) || (push_event && merge_stage)),
                !pr_stage && !merge_stage ==> !matched,
    {
        matches_hosted_impact_route!(pr_event, pr_stage, push_event, merge_stage)
    }

    fn hosted_workspace_requires_reconfirmed_ordinary_quality_scope(
        source_quality_route: bool, exact_ordinary_gate: bool, same_tested_scope: bool,
    ) -> (admitted: bool)
        ensures admitted <==> (source_quality_route && exact_ordinary_gate && same_tested_scope),
                !source_quality_route || !same_tested_scope ==> !admitted,
    {
        may_use_hosted_workspace_subset!(source_quality_route, exact_ordinary_gate, same_tested_scope)
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_scope_cannot_skip_native_gate() {
        let may_skip = unchanged_gate_requires_verified_quality_scope(true, false, false);
        proof {
            assert(may_skip);
        }
    }
}

fn main() {}

#[path = "../../src/local_repository_gates/hosted/linux_fanout_rule.rs"]
#[macro_use]
mod linux_fanout_rule;

use vstd::prelude::*;

verus! {
    fn match_each_lane(version: bool, role: bool, identity: bool) -> (matched: bool)
        ensures matched <==> (version && role && identity),
    {
        linux_fanout_lane_matches!(version, role, identity)
    }

    #[cfg(cockpit_verus_negative)]
    fn mismatched_workspace_leaves_quality_unverified() {
        let matched = match_each_lane(true, true, false);
        proof { assert(matched); }
    }
}

fn main() {}

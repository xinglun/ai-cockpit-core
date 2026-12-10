use vstd::prelude::*;

#[path = "../../src/incremental_impact/skip_rule.rs"]
mod rule;

use rule::may_accept_unchanged_native_gate;

verus! {
    fn unchanged_gate_requires_verified_quality_scope(
        quality_route: bool,
        independently_verified: bool,
        is_selected: bool,
    ) -> (may_skip: bool)
        ensures may_skip <==> (quality_route && independently_verified && !is_selected),
    {
        may_accept_unchanged_native_gate!(quality_route, independently_verified, is_selected)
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

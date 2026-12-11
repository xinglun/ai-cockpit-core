use vstd::prelude::*;

#[path = "../../src/repository_facade/scope_compatibility/observation_rule.rs"]
mod rule;
use rule::parallel_compatibility_proven;

verus! {
    fn projected_compatibility(declared: bool, complete: bool, deps: bool, no_conflict: bool, paths: bool)
        -> (result: bool)
        ensures result == (declared && complete && deps && no_conflict && paths),
    {
        parallel_compatibility_proven!(declared, complete, deps, no_conflict, paths)
    }

    #[cfg(cockpit_verus_negative)]
    fn a_missing_sibling_cannot_be_assumed_compatible() {
        let result = projected_compatibility(true, false, true, true, true);
        proof { assert(result); }
    }
}

fn main() {}

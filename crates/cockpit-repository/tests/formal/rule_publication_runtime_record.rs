use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/rule_publication/rule.rs"]
mod rule;
use rule::exact_rule_runtime_record;

verus! {
    fn exact_runtime_record_is_required(
        version: u32, expected_version: u32, stored: u64, expected: u64, derived: u64,
    ) -> (matched: bool)
        ensures matched <==> version == expected_version && stored == expected && derived == expected,
    {
        exact_rule_runtime_record!(version, expected_version, stored, expected, derived)
    }

    #[cfg(cockpit_verus_negative)]
    fn edited_rule_material_cannot_keep_the_original_receipt() {
        let matched = exact_runtime_record_is_required(1, 1, 5, 5, 6);
        proof { assert(matched); }
    }
}

fn main() {}

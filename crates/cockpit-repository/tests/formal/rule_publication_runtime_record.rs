use vstd::prelude::*;

#[allow(unused_macros, unused_imports)]
#[path = "../../src/governance/rule_publication/rule.rs"]
mod rule;
use rule::exact_rule_runtime_record;

verus! {
    fn exact_runtime_record_is_required(
        supported: bool, stored_matches: bool, derived_matches: bool,
    ) -> (matched: bool)
        ensures matched <==> supported && stored_matches && derived_matches,
    {
        exact_rule_runtime_record!(supported, stored_matches, derived_matches)
    }

    #[cfg(cockpit_verus_negative)]
    fn edited_rule_material_cannot_keep_the_original_receipt() {
        let matched = exact_runtime_record_is_required(true, true, false);
        proof { assert(matched); }
    }
}

fn main() {}

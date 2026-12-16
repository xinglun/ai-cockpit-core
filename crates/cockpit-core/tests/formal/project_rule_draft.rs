use vstd::prelude::*;

#[path = "../../src/governance/project_rule_draft/selector_rule.rs"]
mod selector_rule;

use selector_rule::has_exact_destination_shape;

verus! {
    fn accepts_destination_shape(destination_required: bool, destination_present: bool) -> (accepted: bool)
        ensures accepted <==> destination_required == destination_present,
    {
        has_exact_destination_shape!(destination_required, destination_present)
    }

    #[cfg(cockpit_verus_negative)]
    fn destination_effect_cannot_pass_with_an_implicit_destination() {
        let accepted = accepts_destination_shape(true, false);
        proof { assert(accepted); }
    }
}

fn main() {}

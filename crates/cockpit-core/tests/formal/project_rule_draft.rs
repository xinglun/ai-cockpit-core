use vstd::prelude::*;

#[path = "../../src/governance/project_rule_draft/selector_rule.rs"]
mod selector_rule;

use selector_rule::{has_exact_destination_shape, project_rule_effect_uses_destination};

verus! {
    enum ProjectRuleEffect { ReadProtected, Write, Export, Publish, Delete }

    fn accepts_destination_shape(effect: ProjectRuleEffect, destination_present: bool) -> (accepted: bool)
        ensures
            accepted <==> ((effect == ProjectRuleEffect::Export || effect == ProjectRuleEffect::Publish)
                == destination_present),
    {
        has_exact_destination_shape!(project_rule_effect_uses_destination!(effect), destination_present)
    }

    #[cfg(cockpit_verus_negative)]
    fn destination_effect_cannot_pass_with_an_implicit_destination() {
        let accepted = accepts_destination_shape(ProjectRuleEffect::Export, false);
        proof { assert(accepted); }
    }
}

fn main() {}

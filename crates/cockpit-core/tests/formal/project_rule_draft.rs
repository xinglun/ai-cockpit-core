use vstd::prelude::*;

#[path = "../../src/governance/project_rule_draft/selector_rule.rs"]
mod selector_rule;

use selector_rule::{
    has_exact_destination_shape, project_rule_effect_uses_destination, project_rule_retained,
};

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

    fn retains_rule(same_selector: bool, prior_denies: bool, next_denies: bool) -> (kept: bool)
        ensures
            kept <==> (same_selector && (prior_denies ==> next_denies)),
    {
        project_rule_retained!(same_selector, prior_denies, next_denies)
    }

    #[cfg(cockpit_verus_negative_retention_removed)]
    fn a_removed_rule_is_retained() {
        let removed_kept = retains_rule(false, true, true);
        proof { assert(removed_kept); }
    }

    #[cfg(cockpit_verus_negative_retention_weakened)]
    fn a_weakened_rule_is_retained() {
        let weakened_kept = retains_rule(true, true, false);
        proof { assert(weakened_kept); }
    }
}

fn main() {}

use vstd::prelude::*;

#[path = "../../src/repository_facade/repository_attachment/template_offer_rule.rs"]
mod rule;
use rule::allow_inert_project_rule_template;

verus! {
    proof fn only_an_initial_primary_attachment_may_offer_an_absent_template(
        initial_primary: bool, already_present: bool,
    ) ensures
        allow_inert_project_rule_template!(initial_primary, already_present)
            <==> initial_primary && !already_present,
    {}

    #[cfg(cockpit_verus_negative)]
    proof fn an_existing_template_cannot_be_replaced() {
        let allowed = allow_inert_project_rule_template!(true, true);
        assert(allowed);
    }
}

use vstd::prelude::*;

#[path = "../../src/lifecycle/scaffold_start_rule.rs"]
mod rule;
use rule::{may_resume_scaffold, native_scaffold_is_complete};

verus! {
    fn scaffold_resume_and_replay(
        schema_matches: bool,
        checkout_matches: bool,
        intent_digest_matches: bool,
        contract_matches: bool,
        summary_matches: bool,
        native_intent: bool,
        exact_contract_exists: bool,
        exact_summary_exists: bool,
    ) -> (route: (bool, bool))
        ensures
            route.0 <==> (
                schema_matches && checkout_matches && intent_digest_matches &&
                contract_matches && summary_matches
            ),
            route.1 <==> (
                route.0 && native_intent && exact_contract_exists && exact_summary_exists
            ),
            (!intent_digest_matches || !contract_matches) ==> !route.0 && !route.1,
            (!exact_contract_exists || !exact_summary_exists) ==> !route.1,
    {
        let may_resume = may_resume_scaffold!(
            schema_matches, checkout_matches, intent_digest_matches, contract_matches, summary_matches
        );
        (
            may_resume,
            may_resume && native_scaffold_is_complete!(
                native_intent, exact_contract_exists, exact_summary_exists
            ),
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn substituted_contract_sources_must_not_resume() {
        let route = scaffold_resume_and_replay(true, true, true, false, true, true, true, true);
        proof {
            assert(route.1);
        }
    }
}

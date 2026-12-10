use vstd::prelude::*;

#[path = "../../src/contract_amendment/activation_recovery_decision_rule.rs"]
mod rule;
use rule::{activation_recovery_publication_matches, activation_response_source_matches};

verus! {
    fn activation_recovery_decision_binding(
        request_matches: bool,
        response_matches: bool,
        actor_matches: bool,
        time_matches: bool,
        request_current: bool,
        raw_inputs_current: bool,
        source_current: bool,
    ) -> (bound: bool)
        ensures
            bound <==> (
                request_matches && response_matches && actor_matches && time_matches &&
                request_current && raw_inputs_current && source_current
            ),
            !request_matches || !source_current ==> !bound,
    {
        activation_response_source_matches!(
            request_matches, response_matches, actor_matches, time_matches
        ) && activation_recovery_publication_matches!(
            request_current, raw_inputs_current, source_current
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn old_response_does_not_bind_current_activation_recovery() {
        let bound = activation_recovery_decision_binding(false, true, true, true, true, true, true);
        proof {
            assert(bound);
        }
    }
}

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

    spec fn exact_activation_sequence<T>(left: Seq<T>, right: Seq<T>) -> bool {
        left =~= right
    }

    spec fn exact_activation_raw_inputs(left: Map<u64, Seq<u8>>, right: Map<u64, Seq<u8>>) -> bool {
        left =~= right
    }

    proof fn typed_activation_response_requires_exact_request_response_actor_and_time(
        source_request: u64, request: u64, source_response: u8, response: u8,
        source_actor: u64, actor: u64, source_time: u64, time: u64,
    )
        ensures
            activation_response_source_matches!(
                source_request => request, source_response => response,
                source_actor => actor, source_time => time
            ) <==> (source_request == request && source_response == response
                && source_actor == actor && source_time == time),
    {}

    proof fn typed_activation_publication_requires_exact_request_raw_inputs_and_source_bytes(
        request: Seq<u64>, current_request: Seq<u64>,
        raw: Map<u64, Seq<u8>>, current_raw: Map<u64, Seq<u8>>,
        source: Seq<u8>, current_source: Seq<u8>,
    )
        ensures
            activation_recovery_publication_matches!(
                request => current_request, raw => current_raw, source => current_source,
                request_left, request_right => exact_activation_sequence(request_left, request_right),
                raw_left, raw_right => exact_activation_raw_inputs(raw_left, raw_right),
                source_left, source_right => exact_activation_sequence(source_left, source_right)
            ) <==> (exact_activation_sequence(request, current_request)
                && exact_activation_raw_inputs(raw, current_raw)
                && exact_activation_sequence(source, current_source)),
    {}

    #[cfg(cockpit_verus_negative)]
    fn old_response_does_not_bind_current_activation_recovery() {
        let bound = activation_recovery_decision_binding(false, true, true, true, true, true, true);
        proof {
            assert(bound);
        }
    }
}

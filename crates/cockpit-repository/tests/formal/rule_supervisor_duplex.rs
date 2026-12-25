#[path = "../../src/rule_supervisor_peer/duplex/request_rule.rs"]
mod request_rule;
use request_rule::may_exchange_rule_command;
use vstd::prelude::*;

verus! {
proof fn send_permission_requires_exact_coupled_peer_and_command(
    peer: bool, endpoint: bool, operation: bool, payload: bool,
)
    ensures
        may_exchange_rule_command!(peer, endpoint, operation, payload)
            <==> peer && endpoint && operation && payload,
        !may_exchange_rule_command!(false, endpoint, operation, payload),
        !may_exchange_rule_command!(peer, endpoint, operation, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn a_live_peer_cannot_rescue_a_wrong_payload() {
    let may_send = may_exchange_rule_command!(true, true, true, false);
    assert(may_send);
}
}

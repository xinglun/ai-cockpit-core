#[path = "../../src/rule_supervisor_peer/admission_rule.rs"]
mod admission_rule;
use admission_rule::peer_proof_admitted;
use vstd::prelude::*;

verus! {
proof fn admission_requires_exact_bindings_and_verified_proof(
    endpoint: bool,
    authority: bool,
    verified: bool,
)
    ensures
        peer_proof_admitted!(endpoint, authority, verified) <==> endpoint && authority && verified,
        !peer_proof_admitted!(endpoint, authority, false),
        !peer_proof_admitted!(false, authority, verified),
        !peer_proof_admitted!(endpoint, false, verified),
{
}

#[cfg(cockpit_verus_negative)]
proof fn missing_or_mismatched_proof_cannot_be_admitted() {
    let admitted = peer_proof_admitted!(true, true, false)
        || peer_proof_admitted!(false, true, true)
        || peer_proof_admitted!(true, false, true);
    assert(admitted);
}
}

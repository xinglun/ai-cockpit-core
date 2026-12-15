#[path = "../../src/rule.rs"]
mod rule;
use rule::{exact_worldline_binding, worldline_effect_admitted};
use vstd::prelude::*;

verus! {
fn admit_same_operation(
    wi: bool, approval: bool, contract: bool, rule_version: bool, agent: bool,
    operation: bool, branch: bool, base: bool, target: bool, document: bool,
    amount: bool, budget: bool, live: bool, unexpired: bool,
) -> (admitted: bool)
    ensures
        admitted <==> wi && approval && contract && rule_version && agent &&
            operation && branch && base && target && document && amount &&
            budget && live && unexpired,
        !approval ==> !admitted,
        !budget ==> !admitted,
        !live ==> !admitted,
        !document ==> !admitted,
{
    let exact = exact_worldline_binding!(
        wi, approval, contract, rule_version, agent, operation, branch,
        base, target, document, amount
    );
    worldline_effect_admitted!(exact, budget, live, unexpired)
}

#[cfg(cockpit_verus_negative)]
fn crossed_approval_can_apply() {
    let allowed = admit_same_operation(
        true, false, true, true, true, true, true, true,
        true, true, true, true, true, true
    );
    assert(allowed);
}
}

fn main() {}

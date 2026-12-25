#[path = "../../src/governance/runtime/effective_project_rule/configured/target_rule.rs"]
mod target_rule;
use target_rule::same_configured_target;
use vstd::prelude::*;

verus! {
proof fn configured_rule_review_requires_the_same_bound_target(
    selection: bool, checkout: bool, remote: bool,
)
    ensures
        same_configured_target!(selection, checkout, remote) ==> selection && checkout && remote,
        !same_configured_target!(false, checkout, remote),
        !same_configured_target!(selection, checkout, false),
{
}

proof fn typed_configured_target_requires_exact_observed_selection_checkout_and_remote(
    observed_selection: Result<(u64, u64, u64), u8>,
    expected_selection: (u64, u64, u64),
    checkout: Option<u64>, expected_checkout: u64,
    remote: Option<u64>, expected_remote: u64,
)
    ensures
        same_configured_target!(
            observed_selection => Ok(expected_selection),
            checkout => Some(expected_checkout),
            remote => Some(expected_remote)
        ) <==> (observed_selection == Ok(expected_selection)
            && checkout == Some(expected_checkout)
            && remote == Some(expected_remote)),
{}

#[cfg(cockpit_verus_negative)]
proof fn a_current_rule_does_not_rescue_a_changed_remote_identity() {
    let accepted = same_configured_target!(true, true, false);
    assert(accepted);
}
}

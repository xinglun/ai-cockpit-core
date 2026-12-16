#[path = "../../src/managed_git_effect_audit/identity_rule.rs"]
mod identity_rule;
use identity_rule::audit_receipt_identity_matches;
use vstd::prelude::*;

verus! {
proof fn read_acceptance_requires_exact_identity_and_known_version(
    version_known: bool,
    recorded: u128,
    requested: u128,
)
    ensures
        audit_receipt_identity_matches!(version_known, recorded, requested)
            ==> version_known && recorded == requested,
{
}

#[cfg(cockpit_verus_negative)]
proof fn a_receipt_cannot_be_moved_to_another_operation() {
    assert(audit_receipt_identity_matches!(true, 1u128, 2u128));
}
}

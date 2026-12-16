#[path = "../../src/configured_ssh_target/binding_rule.rs"]
mod binding_rule;
use binding_rule::exact_configured_ssh_binding;
use vstd::prelude::*;

verus! {
proof fn ssh_binding_requires_same_literal_and_resolved_fetch_and_push(
    raw_fetch: bool, raw_push: bool, resolved_fetch: bool, resolved_push: bool,
)
    ensures
        exact_configured_ssh_binding!(raw_fetch, raw_push, resolved_fetch, resolved_push)
            == (raw_fetch && raw_push && resolved_fetch && resolved_push),
        !exact_configured_ssh_binding!(false, raw_push, resolved_fetch, resolved_push),
        !exact_configured_ssh_binding!(raw_fetch, raw_push, resolved_fetch, false),
{
}

#[cfg(cockpit_verus_negative)]
proof fn rewritten_push_can_use_the_raw_configured_target() {
    let eligible = exact_configured_ssh_binding!(true, true, true, false);
    assert(eligible);
}
}

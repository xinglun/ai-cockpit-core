#[path = "../../src/configured_ssh_target/binding_rule.rs"]
mod binding_rule;
use binding_rule::exact_configured_ssh_binding;
use vstd::prelude::*;

verus! {
spec fn url_equal(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }

proof fn ssh_binding_requires_same_literal_and_resolved_fetch_and_push(
    wanted: Seq<u8>,
    raw_fetch: Result<Option<Seq<u8>>, ()>,
    raw_push: Result<Option<Seq<u8>>, ()>,
    resolved_fetch: Option<Seq<u8>>,
    resolved_push: Option<Seq<u8>>,
) -> (bound: bool)
    ensures
        bound == (raw_fetch == Ok(Some(wanted))
                && (raw_push == Ok(None) || raw_push == Ok(Some(wanted)))
                && resolved_fetch == Some(wanted)
                && resolved_push == Some(wanted)),
{
    exact_configured_ssh_binding!(wanted, raw_fetch, raw_push, resolved_fetch, resolved_push, url_equal)
}

#[cfg(cockpit_verus_negative)]
proof fn rewritten_push_can_use_the_raw_configured_target() {
    let wanted = seq![115u8, 115u8, 104u8, 58u8, 47u8, 47u8, 103u8, 64u8, 97u8, 46u8, 99u8, 111u8, 47u8, 114u8];
    let rewritten = seq![115u8, 115u8, 104u8, 58u8, 47u8, 47u8, 103u8, 64u8, 98u8, 46u8, 99u8, 111u8, 47u8, 114u8];
    let eligible = ssh_binding_requires_same_literal_and_resolved_fetch_and_push(
        wanted, Ok::<Option<Seq<u8>>, ()>(Some(wanted)),
        Ok::<Option<Seq<u8>>, ()>(None), Some(wanted), Some(rewritten)
    );
    assert(eligible);
}
}

fn main() {}

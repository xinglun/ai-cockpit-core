use vstd::prelude::*;

#[path = "../../src/verification_cache_rule.rs"]
mod rule;

use rule::visible_cache_receipt_id;

verus! {
    fn keep_exact_or_persisted_id(
        reused: bool,
        binding_current: bool,
        persisted: bool,
    ) -> (visible: bool)
        ensures
            reused ==> visible,
            !reused && !binding_current ==> !visible,
            !reused && !persisted ==> !visible,
            visible <==> reused || (binding_current && persisted),
    {
        visible_cache_receipt_id!(reused, binding_current, persisted)
    }

    #[cfg(cockpit_verus_negative)]
    fn unpublished_fresh_cache_id_can_appear() {
        let visible = keep_exact_or_persisted_id(false, true, false);
        proof {
            assert(visible);
        }
    }
}

fn main() {}

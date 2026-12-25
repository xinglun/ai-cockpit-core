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

    spec fn persisted_receipt_membership(entries: Map<u128, Set<u128>>, node: u128, id: u128) -> bool {
        entries.dom().contains(node) && entries[node].contains(id)
    }

    proof fn fresh_cache_receipt_visibility_requires_actual_node_and_receipt_membership(
        reused: bool, binding_current: bool, receipt: Option<u128>, node: u128, entries: Map<u128, Set<u128>>,
    ) {
        let visible = visible_cache_receipt_id!(reused, binding_current, receipt, node, entries, persisted_receipt_membership);
        assert(visible <==> (reused || (binding_current && match receipt {
            Some(id) => entries.dom().contains(node) && entries[node].contains(id),
            None => false,
        })));
        assert(!reused && !entries.dom().contains(node) ==> !visible);
        assert(!reused && receipt.is_none() ==> !visible);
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

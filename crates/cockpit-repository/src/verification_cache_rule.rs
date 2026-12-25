macro_rules! visible_cache_receipt_id {
    ($reused:expr, $binding_current:expr, $receipt:expr, $node:expr, $entries:expr $(,)?) => {
        visible_cache_receipt_id!(
            $reused,
            $binding_current,
            $receipt,
            $node,
            $entries,
            |entries: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
             node: &str,
             id: &str| { entries.get(node).is_some_and(|ids| ids.contains(id)) }
        )
    };
    ($reused:expr, $binding_current:expr, $receipt:expr, $node:expr, $entries:expr, $membership:expr) => {{
        let persisted = match $receipt {
            Some(id) => ($membership)($entries, $node, id),
            None => false,
        };
        visible_cache_receipt_id!($reused, $binding_current, persisted)
    }};
    ($reused:expr, $binding_current:expr, $persisted:expr) => {
        ($reused) || (($binding_current) && ($persisted))
    };
}

pub(super) use visible_cache_receipt_id;

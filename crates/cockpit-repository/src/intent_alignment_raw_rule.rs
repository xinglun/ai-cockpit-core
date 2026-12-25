macro_rules! intent_raw_evidence_complete {
    ($wrapper:ident, $raw:ident, $items:ident, $i:ident, [$($inv:tt)*], [$($invalid:tt)*], [$($advance:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            let Some($items) = $raw else { return false; };
            if $items.is_empty() { return false; }
            let mut $i = 0usize;
            while $i < $items.len() $($inv)* {
                if !intent_nonblank(raw_item_chars(&$items[$i])) {
                    $($invalid)*
                    return false;
                }
                $($advance)*
                $i += 1;
            }
            $($finish)*
            true
        }}
    };
}
macro_rules! intent_raw_control {
    ($state:expr, $evidence:expr, $reason:expr) => {
        intent_alignment_control!(
            $state,
            intent_evidence_complete($evidence),
            intent_nonblank($reason)
        )
    };
}
pub(super) use {intent_raw_control, intent_raw_evidence_complete};

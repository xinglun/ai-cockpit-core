macro_rules! mixed_governance_publication_route {
    (
        $current_binding:expr, $intent_binding:expr, $receipt_preexisting:expr,
        $current_summary:expr, $prior_summary:expr, $final_summary:expr,
        $target:expr, $expected_receipt:expr $(,)?
    ) => {{
        let (receipt_absent, receipt_exact) = match $target {
            Some(receipt) => (false, receipt == $expected_receipt),
            None => (true, false),
        };
        mixed_governance_publication_route!(
            $current_binding == $intent_binding && (!$receipt_preexisting || receipt_exact),
            $current_summary == $prior_summary,
            $current_summary == $final_summary,
            receipt_absent,
            receipt_exact
        )
    }};
    ($identity:expr, $before:expr, $after:expr, $receipt_absent:expr, $receipt_exact:expr) => {
        match ($identity, $before, $after, $receipt_absent, $receipt_exact) {
            (true, _, true, false, true) => (false, false, true),
            (true, true, false, true, false) => (true, true, false),
            (true, true, false, false, true) => (false, true, false),
            _ => (false, false, false),
        }
    };
}
macro_rules! mixed_terminal_receipt_missing {
    ($terminal_summary:expr, $receipt_absent:expr, $same_intent:expr) => {
        $terminal_summary && $receipt_absent && $same_intent
    };
}

pub(super) use {mixed_governance_publication_route, mixed_terminal_receipt_missing};

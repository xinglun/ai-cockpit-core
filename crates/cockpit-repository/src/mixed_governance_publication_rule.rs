macro_rules! mixed_governance_publication_route {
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

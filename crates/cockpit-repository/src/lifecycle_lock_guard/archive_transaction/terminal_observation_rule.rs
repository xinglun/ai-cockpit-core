macro_rules! may_observe_terminal_archive {
    ($no_pending:expr, $stable_terminal:expr, $exact_receipt_kind:expr) => {
        $no_pending && $stable_terminal && $exact_receipt_kind
    };
}
pub(crate) use may_observe_terminal_archive;

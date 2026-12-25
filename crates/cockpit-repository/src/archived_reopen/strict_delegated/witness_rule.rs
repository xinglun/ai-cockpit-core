macro_rules! exact_delegated_reopen_witness {
    (
        $target_approval:expr,
        $checkout:expr,
        $owner:expr,
        $manifest:expr,
        $finish:expr,
        $tag:expr,
        $decision_approval:expr
    ) => {
        $target_approval
            && $checkout
            && $owner
            && $manifest
            && $finish
            && $tag
            && $decision_approval
    };
}

pub(super) use exact_delegated_reopen_witness;

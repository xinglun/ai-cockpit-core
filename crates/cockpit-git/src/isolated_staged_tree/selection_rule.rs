macro_rules! exact_private_tree_returned {
    ($index_match:expr, $one_exact_delta:expr, $stage_still_current:expr) => {
        $index_match && $one_exact_delta && $stage_still_current
    };
}

pub(crate) use exact_private_tree_returned;

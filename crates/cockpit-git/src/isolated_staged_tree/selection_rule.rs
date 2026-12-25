macro_rules! exact_staged_review_matches {
    ($current:expr, $expected:expr, $equal:expr) => {{
        let expected = $expected;
        match $current {
            Some(current) => {
                let StagedRegularFileReview {
                    head_oid,
                    index_digest,
                    blob_oid,
                    bytes,
                } = current;
                ($equal)(head_oid, &expected.head_oid)
                    && ($equal)(index_digest, &expected.index_digest)
                    && ($equal)(blob_oid, &expected.blob_oid)
                    && ($equal)(bytes, &expected.bytes)
            }
            None => false,
        }
    }};
}
pub(crate) use exact_staged_review_matches;

macro_rules! exact_private_tree_returned {
    (typed, $actual_index:expr, $expected:expr, $delta:expr, $path:expr, $current:expr, $equal:expr, $strip_final_nul:expr) => {{
        let expected = $expected;
        exact_private_tree_returned!(
            ($equal)($actual_index, &expected.index_digest),
            match ($strip_final_nul)($delta) {
                Some(path) => ($equal)(&path, &$path),
                None => false,
            },
            exact_staged_review_matches!($current, expected, $equal)
        )
    }};
    ($index_match:expr, $one_exact_delta:expr, $stage_still_current:expr) => {
        $index_match && $one_exact_delta && $stage_still_current
    };
}

pub(crate) use exact_private_tree_returned;

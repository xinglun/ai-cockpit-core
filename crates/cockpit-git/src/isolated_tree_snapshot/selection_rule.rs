macro_rules! exact_snapshot_observed {
    (typed, $observed_paths:expr, $expected_paths:expr, $observed_hashes:expr, $entries:expr, $path_equal:expr, $ordered_hash_equal:expr) => {
        exact_snapshot_observed!(
            $expected_paths.len() == $entries.len()
                && ($path_equal)($observed_paths, $expected_paths),
            match $observed_hashes {
                Some(hashes) => ($ordered_hash_equal)(hashes, $entries),
                None => false,
            }
        )
    };
    ($paths_match:expr, $hashes_match:expr) => {
        $paths_match && $hashes_match
    };
}

pub(crate) use exact_snapshot_observed;

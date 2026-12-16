macro_rules! exact_snapshot_observed {
    ($paths_match:expr, $hashes_match:expr) => {
        $paths_match && $hashes_match
    };
}

pub(crate) use exact_snapshot_observed;

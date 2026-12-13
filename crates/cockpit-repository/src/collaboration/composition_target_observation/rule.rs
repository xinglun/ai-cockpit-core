macro_rules! target_allows_start {
    ($known:expr, $matches_expected:expr) => {
        $known && $matches_expected
    };
}

pub(crate) use target_allows_start;

macro_rules! exact_amendment_source {
    ($observed:expr, $expected:expr) => {
        $observed == $expected
    };
}

macro_rules! amendment_request_matches {
    ($exact_request:expr, $legacy_supplied:expr, $exact_legacy:expr) => {
        $exact_request || ($legacy_supplied && $exact_legacy)
    };
}

pub(super) use {amendment_request_matches, exact_amendment_source};

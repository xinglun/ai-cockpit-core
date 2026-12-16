macro_rules! historical_projection_within_budget {
    ($entries:expr, $bytes:expr, $max_entries:expr, $max_bytes:expr, $live:expr) => {
        $live && $entries <= $max_entries && $bytes <= $max_bytes
    };
}

pub(super) use historical_projection_within_budget;

macro_rules! historical_legacy_linked_source {
    ($path_len:expr, $plain_git_file:expr) => {
        $plain_git_file && $path_len <= 200
    };
}

pub(super) use historical_legacy_linked_source;

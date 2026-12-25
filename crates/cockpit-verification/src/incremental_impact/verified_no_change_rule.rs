macro_rules! skip_verified_no_change {
    ($exact:expr, $development:expr, $final_candidate:expr, $contract:expr, $escalated:expr) => {
        $exact && $development && !$final_candidate && !$contract && !$escalated
    };
}

pub(crate) use skip_verified_no_change;

macro_rules! exact_clean_snapshot {
    ($clean:expr, $base:expr, $head:expr, $changed_paths:expr) => {
        exact_clean_snapshot!($clean, $base == $head, $changed_paths == 0; observed)
    };
    ($clean:expr, $base:expr, $head:expr, $changed_paths:expr;
     $equal:ident, $empty:ident) => {
        exact_clean_snapshot!($clean, $equal($base, $head), $empty($changed_paths); observed)
    };
    ($clean:expr, $same_revision:expr, $empty_paths:expr; observed) => {
        $clean && $same_revision && $empty_paths
    };
}

pub(crate) use exact_clean_snapshot;

macro_rules! ordinary_cleanup_archive_matches {
    ($contract_matches:expr, $manifest_matches:expr) => {
        $contract_matches && $manifest_matches
    };
}

macro_rules! ordinary_cleanup_apply_binding_matches {
    ($requested:expr, $current:expr) => {
        $requested == $current
    };
}

macro_rules! ordinary_cleanup_custody_matches {
    ($durable_copy:expr, $same_source:expr, $same_revision:expr) => {
        $durable_copy && $same_source && $same_revision
    };
}

pub(super) use {
    ordinary_cleanup_apply_binding_matches, ordinary_cleanup_archive_matches,
    ordinary_cleanup_custody_matches,
};

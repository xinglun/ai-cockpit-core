macro_rules! current_closeout_source_binding {
    (
        $work_item_matches:expr,
        $source_repository_matches:expr,
        $destination_repository_matches:expr,
        $source_snapshot_matches:expr,
        $contract_matches:expr,
        $file_bytes_match:expr,
        $provider_facts_match:expr
    ) => {
        $work_item_matches
            && $source_repository_matches
            && $destination_repository_matches
            && $source_snapshot_matches
            && $contract_matches
            && $file_bytes_match
            && $provider_facts_match
    };
}

macro_rules! historical_diagnostic_is_compared {
    ($exact_local_archive_observation:expr) => {
        !$exact_local_archive_observation
    };
}

pub(super) use current_closeout_source_binding;
pub(super) use historical_diagnostic_is_compared;

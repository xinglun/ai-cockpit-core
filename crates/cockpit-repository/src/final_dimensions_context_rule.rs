macro_rules! final_dimensions_context_drift {
    ($repository:expr, $work_item:expr, $runtime_version:expr, $runtime_digest:expr) => {
        (
            !$repository,
            !$work_item,
            !$runtime_version,
            !$runtime_digest,
        )
    };
}

pub(super) use final_dimensions_context_drift;

macro_rules! final_dimensions_context_drift {
    (
        $expected_repository:expr, $repository:expr,
        $expected_work_item:expr, $work_item:expr,
        $expected_runtime:expr, $runtime_version:expr, $runtime_digest:expr $(,)?
    ) => {{
        let repository_matches = match $expected_repository {
            Some(expected) => expected == $repository,
            None => true,
        };
        let work_item_matches = match $expected_work_item {
            Some(expected) => expected == $work_item,
            None => true,
        };
        let (runtime_version_matches, runtime_digest_matches) = match $expected_runtime {
            Some((version, digest)) => (version == $runtime_version, digest == $runtime_digest),
            None => (true, true),
        };
        final_dimensions_context_drift!(
            repository_matches,
            work_item_matches,
            runtime_version_matches,
            runtime_digest_matches
        )
    }};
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

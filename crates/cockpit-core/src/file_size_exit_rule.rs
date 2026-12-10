macro_rules! file_size_exit {
    ($hard:expr, $observed:expr, $oversized:expr) => {
        if !$hard {
            FileSizeExit::Continue
        } else if !$observed {
            FileSizeExit::RetryObservation
        } else if $oversized {
            FileSizeExit::RepairAndRetry
        } else {
            FileSizeExit::Continue
        }
    };
}

pub(crate) use file_size_exit;

macro_rules! retains_core_size_policy {
    ($baseline_is_core:expr, $candidate_is_core:expr) => {
        $baseline_is_core || $candidate_is_core
    };
}

pub(crate) use retains_core_size_policy;

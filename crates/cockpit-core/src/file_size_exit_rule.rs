macro_rules! classify_file_size {
    ($yellow:expr, $red:expr, $current:expr, $same_path:expr, $action:expr) => {
        if $current < $yellow {
            FileSizeDisposition::Green
        } else if $current <= $red {
            FileSizeDisposition::Yellow
        } else if match $same_path {
            Some(previous) => previous >= $current,
            None => false,
        } {
            FileSizeDisposition::RedGrandfathered
        } else {
            match $action {
                FileSizeRedAction::ReportOnly => FileSizeDisposition::RedReported,
                FileSizeRedAction::Block => FileSizeDisposition::RedBlocking,
            }
        }
    };
}

pub(crate) use classify_file_size;

macro_rules! file_size_exit {
    ($action:expr, $unavailable:expr, $blocked:expr) => {
        match $action {
            FileSizeRedAction::ReportOnly => FileSizeExit::Continue,
            FileSizeRedAction::Block => {
                if $unavailable.is_some() {
                    FileSizeExit::RetryObservation
                } else if $blocked != 0 {
                    FileSizeExit::RepairAndRetry
                } else {
                    FileSizeExit::Continue
                }
            }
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

macro_rules! core_identity_paths {
    () => {
        [
            "crates/cockpit-cli/Cargo.toml",
            "crates/cockpit-verification/Cargo.toml",
        ]
    };
}

pub(crate) use core_identity_paths;

macro_rules! core_identity_observed {
    ($paths:expr, $observer:expr) => {
        ($observer)(($paths)[0]) && ($observer)(($paths)[1])
    };
}

pub(crate) use core_identity_observed;

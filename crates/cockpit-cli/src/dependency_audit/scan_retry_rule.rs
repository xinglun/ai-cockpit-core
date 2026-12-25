macro_rules! may_retry_complete_empty_scan {
    ($mode:expr, $status:expr, $stdout:expr, $stderr:expr, $observed_revision:expr,
     $bound_revision:expr, $observed_at:expr, $deadline:expr, $empty:expr, $equal:expr) => {
        matches!($mode, ScanMode::Initial { .. })
            && $status == Some(0)
            && ($empty)($stdout)
            && ($empty)($stderr)
            && (match $observed_revision {
                Some(revision) => ($equal)(revision, $bound_revision),
                None => false,
            })
            && $observed_at < $deadline
    };
}

pub(super) use may_retry_complete_empty_scan;

#[derive(Clone, Copy)]
pub(super) enum PageVisit {
    Continue,
    Defer,
    Attempted,
    Stop,
}

macro_rules! cleanup_observation_page_visit {
    ($now:expr, $deadline:expr, $attempted:expr) => {
        cleanup_observation_page_visit!($now >= $deadline, $attempted)
    };
    ($budget_exhausted:expr, $attempted:expr) => {
        if $budget_exhausted {
            PageVisit::Stop
        } else if $attempted {
            PageVisit::Attempted
        } else {
            PageVisit::Continue
        }
    };
}

pub(super) use cleanup_observation_page_visit;

macro_rules! cleanup_scan_may_read_locked_namespace {
    ($observed:expr, $locked:expr, $now:expr, $deadline:expr, $equal:expr) => {
        cleanup_scan_may_read_locked_namespace!(
            matches!($observed, Ok(current) if ($equal)(current, $locked)),
            $now < $deadline
        )
    };
    ($same_common_dir:expr, $unexpired:expr) => {
        $same_common_dir && $unexpired
    };
}

pub(super) use cleanup_scan_may_read_locked_namespace;

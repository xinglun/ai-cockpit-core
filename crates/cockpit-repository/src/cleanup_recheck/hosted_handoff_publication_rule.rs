macro_rules! may_publish_hosted_handoff {
    ($exact_open_review:expr, $binding_unchanged:expr, $common_dir_unchanged:expr) => {
        $exact_open_review && $binding_unchanged && $common_dir_unchanged
    };
}

pub(super) use may_publish_hosted_handoff;

macro_rules! may_record_bound_background_observation {
    ($in_time:expr, $same_binding:expr) => {
        $in_time && $same_binding
    };
}

pub(super) use may_record_bound_background_observation;

macro_rules! may_attempt_hosted_scan_lock {
    ($time_left:expr, $retryable:expr) => {
        $time_left && $retryable
    };
}

pub(super) use may_attempt_hosted_scan_lock;

macro_rules! hosted_handoff_review_matches {
    ($observed:expr, $expected:expr) => {
        $observed == Some($expected)
    };
}
pub(super) use hosted_handoff_review_matches;

macro_rules! may_publish_hosted_handoff {
    ($exact_open:expr, $fresh:expr, $expected:expr, $fresh_common:expr, $expected_common:expr $(,)?) => {
        may_publish_hosted_handoff!(
            $exact_open,
            $fresh == $expected,
            $fresh_common == $expected_common
        )
    };
    ($exact_open_review:expr, $binding_unchanged:expr, $common_dir_unchanged:expr) => {
        $exact_open_review && $binding_unchanged && $common_dir_unchanged
    };
}

pub(super) use may_publish_hosted_handoff;

macro_rules! may_record_bound_background_observation {
    ($now:expr, $deadline:expr, $binding:expr $(,)?) => {
        may_record_bound_background_observation!($now < $deadline, $binding.is_some())
    };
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

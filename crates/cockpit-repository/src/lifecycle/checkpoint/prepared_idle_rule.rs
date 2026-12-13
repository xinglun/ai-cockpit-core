macro_rules! unchanged_checkpoint_failure_limit {
    () => {
        2u8
    };
}

pub(super) use unchanged_checkpoint_failure_limit;

macro_rules! prepared_checkpoint_idle_transition {
    ($unchanged_failures:expr) => {{
        let limit = unchanged_checkpoint_failure_limit!();
        let next = if $unchanged_failures >= limit {
            limit
        } else {
            $unchanged_failures + 1
        };
        (next == limit, next)
    }};
}

pub(super) use prepared_checkpoint_idle_transition;

macro_rules! prepared_retry_status_holds {
    ($unchanged_failures:expr) => {
        $unchanged_failures == unchanged_checkpoint_failure_limit!()
    };
}

pub(super) use prepared_retry_status_holds;

macro_rules! historical_projection_advance_counter {
    ($current:expr, $added:expr) => {{
        let current = $current;
        let added = $added;
        if u64::MAX - current < added {
            u64::MAX
        } else {
            current + added
        }
    }};
}

pub(super) use historical_projection_advance_counter;

macro_rules! historical_projection_within_budget {
    ($entries:expr, $bytes:expr, $max_entries:expr, $max_bytes:expr, $live:expr) => {
        $live && $entries <= $max_entries && $bytes <= $max_bytes
    };
}

pub(super) use historical_projection_within_budget;

macro_rules! historical_long_source {
    ($path_len:expr) => {
        $path_len > 200
    };
}

pub(super) use historical_long_source;

macro_rules! historical_projection_copy_step {
    ($copied:expr, $added:expr, $expected:expr) => {{
        let copied = $copied;
        let added = $added;
        let expected = $expected;
        if added <= u64::MAX - copied && copied + added <= expected {
            Some(copied + added)
        } else {
            None
        }
    }};
}

pub(super) use historical_projection_copy_step;

macro_rules! historical_projection_copy_completed {
    ($copied:expr, $expected:expr, $observed:expr, $before_time:expr, $after_time:expr) => {
        $copied == $expected && $observed == $copied && $before_time == $after_time
    };
}

pub(super) use historical_projection_copy_completed;

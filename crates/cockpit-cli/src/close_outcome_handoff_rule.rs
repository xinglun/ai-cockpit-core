macro_rules! return_committed_close_without_outcome {
    ($close_committed:expr, $outcome_observed:expr) => {
        $close_committed && !$outcome_observed
    };
}

pub(super) use return_committed_close_without_outcome;

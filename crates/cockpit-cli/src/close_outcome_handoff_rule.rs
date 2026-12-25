macro_rules! return_committed_close_without_outcome {
    ($eq:ident, $receipt_state:expr, $closed_state:expr, $observed:expr) => {
        match $observed {
            Err(error) if $eq!($receipt_state, $closed_state) => Err(error),
            other => Ok(other),
        }
    };
}

macro_rules! committed_close_read_outcome_argv {
    ($repo:expr, $id:expr, $language:expr) => {
        [
            "work-item",
            "outcome",
            "--repo",
            $repo,
            "--id",
            $id,
            "--view",
            "summary",
            "--language",
            $language,
            "--json",
        ]
    };
}

pub(super) use committed_close_read_outcome_argv;
pub(super) use return_committed_close_without_outcome;

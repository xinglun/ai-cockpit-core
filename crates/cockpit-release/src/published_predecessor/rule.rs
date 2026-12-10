macro_rules! predecessor_exit {
    ($observed:expr, $expected:expr, $selected:expr, $matches:expr, $first_verified:expr) => {
        if !$observed {
            PublishedPredecessorExit::RetryInventory
        } else if $expected {
            if $selected && $matches {
                PublishedPredecessorExit::UseExactPredecessor
            } else {
                PublishedPredecessorExit::RetryWithExpectedTag
            }
        } else if !$first_verified {
            PublishedPredecessorExit::ReviewInventory
        } else if $selected {
            PublishedPredecessorExit::RetryWithoutPredecessor
        } else {
            PublishedPredecessorExit::FirstRelease
        }
    };
}

pub(crate) use predecessor_exit;

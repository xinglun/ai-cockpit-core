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

macro_rules! version_precedes {
    ($left:expr, $right:expr) => {{
        let left = $left;
        let right = $right;
        left[0] < right[0]
            || (left[0] == right[0] && left[1] < right[1])
            || (left[0] == right[0] && left[1] == right[1] && left[2] < right[2])
    }};
}

pub(crate) use version_precedes;

macro_rules! retain_latest_eligible_version {
    ($prior:expr, $incoming:expr, $target:expr) => {{
        let prior = $prior;
        let incoming = $incoming;
        if version_precedes!(incoming.0, $target) {
            match prior {
                Some((version, tag)) if version_precedes!(incoming.0, version) => {
                    Some((version, tag))
                }
                _ => Some(incoming),
            }
        } else {
            prior
        }
    }};
}

pub(crate) use retain_latest_eligible_version;

macro_rules! predecessor_exact_exit {
    ($observed:expr, $expected:expr, $selected:expr, $first_verified:expr) => {{
        let expected = $expected;
        let selected = $selected;
        let exact = match (expected, selected) {
            (Some(expected), Some(selected)) => expected == selected,
            _ => false,
        };
        predecessor_exit!(
            $observed,
            expected.is_some(),
            selected.is_some(),
            exact,
            $first_verified
        )
    }};
}

pub(crate) use predecessor_exact_exit;

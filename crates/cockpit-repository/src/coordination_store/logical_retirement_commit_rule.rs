macro_rules! logical_retirement_commit_route {
    (
        $current_subject:expr, $expected_subject:expr, $current_proof:expr,
        $existing:expr, $expected_receipt:expr $(,)?
    ) => {{
        let exact_existing = match $existing {
            Some(receipt) => Some(receipt == $expected_receipt),
            None => None,
        };
        logical_retirement_commit_route!(
            $current_subject == $expected_subject,
            $current_proof,
            exact_existing
        )
    }};
    ($exact_subject:expr, $current_proof:expr, $exact_existing:expr) => {{
        if $exact_subject && $current_proof {
            match $exact_existing {
                None => (true, false),
                Some(true) => (false, true),
                Some(false) => (false, false),
            }
        } else {
            (false, false)
        }
    }};
}

macro_rules! may_assign_unmarked_logical_identity {
    ($marker_exists:expr) => {
        matches!($marker_exists, Some(false))
    };
}

pub(super) use {logical_retirement_commit_route, may_assign_unmarked_logical_identity};

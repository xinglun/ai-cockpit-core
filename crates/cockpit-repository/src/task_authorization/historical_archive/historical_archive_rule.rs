macro_rules! historical_archive_authorized {
    (
        $expected:expr, $declared:expr, $action:expr,
        $owner_at:expr, $occurred_at:expr, $deadline:expr, $not_terminated:expr $(,)?
    ) => {{
        let not_expired = match $deadline {
            Some(deadline) => $occurred_at < deadline,
            None => true,
        };
        historical_archive_authorized!(
            $expected == $declared,
            $action,
            $owner_at <= $occurred_at,
            not_expired,
            $not_terminated
        )
    }};
    ($exact:expr, $action:expr, $reviewed:expr, $not_expired:expr, $not_terminated:expr) => {
        $exact && $action && $reviewed && $not_expired && $not_terminated
    };
}
pub(crate) use historical_archive_authorized;

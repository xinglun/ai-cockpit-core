macro_rules! historical_archive_authorized {
    ($exact:expr, $action:expr, $reviewed:expr, $not_expired:expr, $not_terminated:expr) => {
        $exact && $action && $reviewed && $not_expired && $not_terminated
    };
}
pub(crate) use historical_archive_authorized;

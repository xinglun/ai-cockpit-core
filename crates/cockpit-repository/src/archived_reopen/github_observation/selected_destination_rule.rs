macro_rules! may_observe_legacy_reopen {
    ($nonprovisional:expr, $supported_bound_provider:expr, $unique_matching_fetch_url:expr) => {
        $nonprovisional && $supported_bound_provider && $unique_matching_fetch_url
    };
}
pub(crate) use may_observe_legacy_reopen;

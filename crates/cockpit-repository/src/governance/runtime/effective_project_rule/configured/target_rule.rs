macro_rules! same_configured_target {
    ($selection:expr, $checkout:expr, $remote:expr) => {
        $selection && $checkout && $remote
    };
}
pub(super) use same_configured_target;

macro_rules! observe_exact_cleanup_hold {
    ($exact_manifest:expr, $complete_archive:expr) => {
        $exact_manifest && $complete_archive
    };
}
pub(crate) use observe_exact_cleanup_hold;

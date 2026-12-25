macro_rules! observe_exact_cleanup_hold {
    ($exact_manifest:expr, $complete_archive:expr) => {
        $exact_manifest && $complete_archive
    };
}
pub(crate) use observe_exact_cleanup_hold;

macro_rules! preserve_withdrawn_archive_close {
    ($ordinary_archive:expr, $confirmed_close:expr, $invalid_frozen_usage:expr) => {
        $ordinary_archive && $confirmed_close && !$invalid_frozen_usage
    };
}
pub(crate) use preserve_withdrawn_archive_close;

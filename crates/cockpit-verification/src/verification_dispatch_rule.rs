macro_rules! verification_dispatch_admissible {
    ($trusted_main:expr, $owner:expr, $source_sha:expr, $native_case:expr) => {
        $trusted_main && $owner && $source_sha && $native_case
    };
}
pub(crate) use verification_dispatch_admissible;

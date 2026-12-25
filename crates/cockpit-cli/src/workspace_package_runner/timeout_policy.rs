macro_rules! checked_workspace_timeout {
    () => {
        MAX_VERIFICATION_TIMEOUT_SECONDS
    };
    ($requested:expr) => {
        checked_verification_timeout!($requested)
    };
}

pub(super) use checked_workspace_timeout;

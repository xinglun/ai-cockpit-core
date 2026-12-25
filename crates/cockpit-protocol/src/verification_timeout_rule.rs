#[macro_export]
macro_rules! verification_timeout_maximum_seconds {
    () => {
        900_u64
    };
}

pub const MAX_VERIFICATION_TIMEOUT_SECONDS: u64 = verification_timeout_maximum_seconds!();

#[macro_export]
macro_rules! checked_verification_timeout {
    ($requested:expr) => {{
        let requested = $requested;
        if requested != 0 && requested <= $crate::verification_timeout_maximum_seconds!() {
            Some(requested)
        } else {
            None
        }
    }};
}

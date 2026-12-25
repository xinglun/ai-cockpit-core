pub const fn formal_proof_budget() -> (u64, u64) {
    const FORMAL_EXECUTION_SECONDS: u64 = 900;
    const BUILD_HEADROOM_MINUTES: u64 = 3;
    (
        FORMAL_EXECUTION_SECONDS,
        FORMAL_EXECUTION_SECONDS.div_ceil(60) + BUILD_HEADROOM_MINUTES,
    )
}

pub const fn proof_review_admission_budget() -> (u64, u64) {
    const ADMISSION_EXECUTION_SECONDS: u64 = 900;
    const BUILD_HEADROOM_MINUTES: u64 = 3;
    (
        ADMISSION_EXECUTION_SECONDS,
        ADMISSION_EXECUTION_SECONDS.div_ceil(60) + BUILD_HEADROOM_MINUTES,
    )
}

pub const fn proof_review_trust_preflight_budget() -> (u64, u64) {
    const TRUST_PREFLIGHT_EXECUTION_SECONDS: u64 = 120;
    const BUILD_HEADROOM_MINUTES: u64 = 3;
    (
        TRUST_PREFLIGHT_EXECUTION_SECONDS,
        TRUST_PREFLIGHT_EXECUTION_SECONDS.div_ceil(60) + BUILD_HEADROOM_MINUTES,
    )
}

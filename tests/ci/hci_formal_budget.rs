pub const fn formal_proof_budget() -> (u64, u64) {
    const FORMAL_EXECUTION_SECONDS: u64 = 900;
    const BUILD_HEADROOM_MINUTES: u64 = 3;
    (
        FORMAL_EXECUTION_SECONDS,
        FORMAL_EXECUTION_SECONDS.div_ceil(60) + BUILD_HEADROOM_MINUTES,
    )
}

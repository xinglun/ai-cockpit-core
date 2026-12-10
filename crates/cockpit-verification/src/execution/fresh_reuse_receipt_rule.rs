macro_rules! fresh_reuse_receipt_observation_admissible {
    ($reused:expr, $reusable:expr, $macos:expr, $passed_untruncated:expr) => {
        !$reused && $reusable && !$macos && $passed_untruncated
    };
}

pub(super) use fresh_reuse_receipt_observation_admissible;

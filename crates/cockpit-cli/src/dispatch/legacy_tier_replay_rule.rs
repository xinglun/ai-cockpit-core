macro_rules! allows_legacy_tier_replay {
    ($legacy_manifest:expr, $legacy_receipt:expr) => {
        $legacy_manifest && $legacy_receipt
    };
}

pub(crate) use allows_legacy_tier_replay;

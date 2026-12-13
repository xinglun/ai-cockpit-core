macro_rules! audit_receipt_identity_matches {
    ($version_known:expr, $recorded:expr, $requested:expr) => {
        $version_known && $recorded == $requested
    };
}

pub(super) use audit_receipt_identity_matches;

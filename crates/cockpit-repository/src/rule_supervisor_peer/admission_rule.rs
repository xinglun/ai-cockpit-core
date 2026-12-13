macro_rules! peer_proof_admitted {
    ($endpoint:expr, $authority:expr, $verified:expr) => {
        $endpoint && $authority && $verified
    };
}

pub(super) use peer_proof_admitted;

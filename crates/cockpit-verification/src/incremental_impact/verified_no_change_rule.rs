macro_rules! skip_verified_no_change {
    ($exact:expr, $development:expr, $final_candidate:expr, $contract:expr, $escalated:expr) => {
        $exact && $development && !$final_candidate && !$contract && !$escalated
    };
}

pub(crate) use skip_verified_no_change;

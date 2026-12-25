macro_rules! logical_retirement_subject_matches {
    ($valid_subject:expr, $actual:expr, $expected:expr) => {
        $valid_subject && $actual == $expected
    };
}
pub(super) use logical_retirement_subject_matches;

macro_rules! logical_retirement_pin_matches {
    (
        $pin_repository:expr, $repository:expr, $pin_store:expr, $store:expr,
        $pin_issuer:expr, $issuer:expr, $pin_key:expr, $key:expr $(,)?
    ) => {
        $pin_repository == $repository
            && $pin_store == $store
            && $pin_issuer == $issuer
            && $pin_key == $key
    };
}
pub(super) use logical_retirement_pin_matches;

macro_rules! logical_retirement_time_current {
    ($valid_from:expr, $issued:expr, $now:expr, $expires:expr, $pin_expires:expr, $max_age:expr $(,)?) => {{
        let duration = ($expires as i128) - ($issued as i128);
        $valid_from > 0
            && $issued >= $valid_from
            && $issued <= $now
            && $now < $expires
            && $now < $pin_expires
            && duration >= 1
            && duration <= ($max_age as i128)
    }};
}
pub(super) use logical_retirement_time_current;

macro_rules! may_mint_logical_retirement {
    ($logical_only:expr, $exact_subject:expr, $exact_pin:expr, $current:expr, $signature_valid:expr) => {
        $logical_only && $exact_subject && $exact_pin && $current && $signature_valid
    };
}

pub(super) use may_mint_logical_retirement;

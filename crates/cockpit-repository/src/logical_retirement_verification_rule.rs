macro_rules! may_mint_logical_retirement {
    ($logical_only:expr, $exact_subject:expr, $exact_pin:expr, $current:expr, $signature_valid:expr) => {
        $logical_only && $exact_subject && $exact_pin && $current && $signature_valid
    };
}

pub(super) use may_mint_logical_retirement;

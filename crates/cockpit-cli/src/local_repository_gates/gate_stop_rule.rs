macro_rules! gate_stop_unconfirmed {
    ($direct_reaped:expr, $bound_clean_record:expr) => {
        !$direct_reaped || !$bound_clean_record
    };
}

pub(crate) use gate_stop_unconfirmed;

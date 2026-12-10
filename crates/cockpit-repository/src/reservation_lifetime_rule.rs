macro_rules! reservation_claim_route {
    ($record_present:expr, $exact_live_replay:expr) => {
        (!$record_present, $record_present && $exact_live_replay)
    };
}

macro_rules! reservation_release_writes {
    ($current_exact_binding:expr, $admitted:expr, $is_live:expr) => {
        $current_exact_binding && $admitted && $is_live
    };
}

pub(crate) use {reservation_claim_route, reservation_release_writes};

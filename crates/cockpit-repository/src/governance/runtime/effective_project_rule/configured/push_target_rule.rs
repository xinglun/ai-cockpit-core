macro_rules! same_push_target {
    ($initially_aligned:expr, $finally_aligned:expr) => {
        $initially_aligned && $finally_aligned
    };
}

pub(crate) use same_push_target;

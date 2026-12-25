macro_rules! remote_rule_tip_is_current {
    ($observed:expr, $fetched:expr, $latest:expr, $equal:expr) => {
        ($equal)($observed, $fetched) && ($equal)($fetched, $latest)
    };
}

pub(super) use remote_rule_tip_is_current;

macro_rules! remote_rule_tip_is_current {
    ($observed:expr, $fetched:expr, $latest:expr) => {
        $observed == $fetched && $fetched == $latest
    };
}

pub(super) use remote_rule_tip_is_current;

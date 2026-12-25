macro_rules! local_rule_push_target_matches {
    ($observed:expr, $expected:expr) => {
        $observed == Some($expected)
    };
}
pub(crate) use local_rule_push_target_matches;

macro_rules! same_push_target {
    ($initially_aligned:expr, $finally_aligned:expr) => {
        $initially_aligned && $finally_aligned
    };
}

pub(crate) use same_push_target;

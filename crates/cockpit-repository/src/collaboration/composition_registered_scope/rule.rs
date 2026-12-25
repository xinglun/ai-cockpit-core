macro_rules! registered_composition_scope_is_current {
    ($recorded:expr => $observed:expr, $left:ident, $right:ident => $exact:expr) => {
        match ($recorded, $observed) {
            (Some($left), Some($right)) => $exact,
            _ => false,
        }
    };
    ($recorded:expr => $observed:expr) => {
        registered_composition_scope_is_current!(
            $recorded => $observed, recorded, observed => recorded == observed
        )
    };
    ($recorded:expr, $observed:expr, $exact:expr) => {
        registered_composition_scope_is_current!(
            (if $recorded { Some(true) } else { None }) =>
            (if $observed { Some($exact) } else { None })
        )
    };
}

pub(super) use registered_composition_scope_is_current;

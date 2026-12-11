macro_rules! registered_composition_scope_is_current {
    ($recorded:expr, $observed:expr, $exact:expr) => {
        $recorded && $observed && $exact
    };
}

pub(super) use registered_composition_scope_is_current;

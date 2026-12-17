macro_rules! registered_composition_scope_is_current {
    ($recorded:expr, $observed:expr, $exact:expr) => {
        $recorded && $observed && $exact
    };
}

pub(super) use registered_composition_scope_is_current;

macro_rules! composition_admission_snapshot_is_current {
    ($unique:expr, $present:expr, $generation_matches:expr, $fresh:expr, $same_snapshot:expr) => {
        $unique && $present && $generation_matches && $fresh && $same_snapshot
    };
}

pub(crate) use composition_admission_snapshot_is_current;

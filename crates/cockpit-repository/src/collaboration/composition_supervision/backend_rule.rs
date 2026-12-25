macro_rules! supports_full_composition_supervision {
    ($unix:expr, $linux:expr) => {
        !$unix || $linux
    };
}

pub(super) use supports_full_composition_supervision;

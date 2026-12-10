macro_rules! exact_healthy_slot_release {
    ($has_exact:expr, $duplicate:expr) => {
        $has_exact && !$duplicate
    };
}
pub(super) use exact_healthy_slot_release;

macro_rules! allow_archive_slot_inventory {
    ($owner_unknown:expr, $has_own:expr) => {
        !$owner_unknown && !$has_own
    };
}
pub(super) use allow_archive_slot_inventory;

macro_rules! admit_parallel_with_holder {
    ($reviewed:expr, $disjoint:expr, $no_declared_conflict:expr) => {
        $reviewed && $disjoint && $no_declared_conflict
    };
}
pub(super) use admit_parallel_with_holder;

macro_rules! permit_parallel_scope_change {
    ($inventory_known:expr, $exact_held:expr) => {
        $inventory_known && !$exact_held
    };
}
pub(super) use permit_parallel_scope_change;

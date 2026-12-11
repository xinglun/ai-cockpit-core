macro_rules! parallel_compatibility_proven {
    ($declared:expr, $observations_complete:expr, $dependencies_satisfied:expr, $no_conflicts:expr, $boundaries_proven:expr) => {
        $declared
            && $observations_complete
            && $dependencies_satisfied
            && $no_conflicts
            && $boundaries_proven
    };
}
pub(super) use parallel_compatibility_proven;

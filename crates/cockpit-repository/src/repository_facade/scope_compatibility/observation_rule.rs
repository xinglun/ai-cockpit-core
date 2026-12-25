macro_rules! parallel_dependency_completed {
    ($state:expr) => {
        matches!($state, ParallelDependencyState::Completed)
    };
}
pub(super) use parallel_dependency_completed;

macro_rules! parallel_boundary_reasons_proven {
    ($reasons:expr) => {
        $reasons.iter().all(|reason| {
            parallel_boundary_reasons_proven!(
                reason.as_str(),
                |reason: &str, prefix: &str| reason.starts_with(prefix),
                one
            )
        })
    };
    ($reason:expr, $starts_with:expr, one) => {
        parallel_boundary_reasons_proven!(
            $reason,
            "scope_overlap_unknown",
            "concurrency_boundary_unknown",
            "parallel_compatibility_not_declared",
            $starts_with,
            one
        )
    };
    ($reason:expr, $scope:expr, $boundary:expr, $declaration:expr, $starts_with:expr, one) => {
        !($starts_with)($reason, $scope)
            && !($starts_with)($reason, $boundary)
            && !($starts_with)($reason, $declaration)
    };
    ($reasons:expr, $scope:expr, $boundary:expr, $declaration:expr, $all_clear:expr) => {
        ($all_clear)($reasons, $scope, $boundary, $declaration)
    };
}
pub(super) use parallel_boundary_reasons_proven;

macro_rules! parallel_compatibility_proven {
    ($declared:expr, $unknown_count:expr, $dependencies_satisfied:expr, $conflict_count:expr, $boundaries_proven:expr, counts) => {
        parallel_compatibility_proven!(
            $declared,
            $unknown_count == 0,
            $dependencies_satisfied,
            $conflict_count == 0,
            $boundaries_proven
        )
    };
    ($declared:expr, $observations_complete:expr, $dependencies_satisfied:expr, $no_conflicts:expr, $boundaries_proven:expr) => {
        $declared
            && $observations_complete
            && $dependencies_satisfied
            && $no_conflicts
            && $boundaries_proven
    };
}
pub(super) use parallel_compatibility_proven;

#[cfg(test)]
#[test]
fn boundary_reason_vocabulary_is_exact_and_each_observation_can_refuse() {
    for reason in [
        "scope_overlap_unknown:WI-A",
        "concurrency_boundary_unknown:WI-A",
        "parallel_compatibility_not_declared:WI-A",
    ] {
        let reasons = ["unrelated_other_reason".to_owned(), reason.to_owned()];
        assert!(!parallel_boundary_reasons_proven!(&reasons));
    }
    let reasons = ["scope_overlap_unknowm:WI-A".to_owned()];
    assert!(parallel_boundary_reasons_proven!(&reasons));
}

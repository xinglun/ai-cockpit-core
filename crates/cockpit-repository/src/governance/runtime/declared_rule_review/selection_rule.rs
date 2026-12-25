macro_rules! prepare_project_rule_review {
    ($purpose:expr => $execution:pat, $scope:expr) => {
        prepare_project_rule_review!(matches!($purpose, $execution), ($scope).included)
    };
    ($execution:expr, $scope:expr) => {
        $execution && $scope
    };
}
pub(crate) use prepare_project_rule_review;

#[cfg(test)]
mod tests {
    use crate::DeclaredVerificationPurpose;
    use cockpit_core::authorized_scope::{PathMembership, PathScopeDecision};
    use std::cell::Cell;

    #[test]
    fn declared_review_trigger_requires_execute_and_included_scope_without_plan_reads() {
        use DeclaredVerificationPurpose::{Execute, PlanOnly};
        for exclusion in [
            PathMembership::NoMatch,
            PathMembership::Match,
            PathMembership::Unknown,
        ] {
            let included = PathScopeDecision {
                included: true,
                exclusion,
            };
            let outside = PathScopeDecision {
                included: false,
                exclusion,
            };
            assert!(super::prepare_project_rule_review!(Execute => Execute, included));
            assert!(!super::prepare_project_rule_review!(Execute => Execute, outside));
            assert!(!super::prepare_project_rule_review!(PlanOnly => Execute, included));
        }
        let scope_reads = Cell::new(0);
        assert!(!super::prepare_project_rule_review!(
            PlanOnly => Execute, {
                scope_reads.set(scope_reads.get() + 1);
                PathScopeDecision { included: true, exclusion: PathMembership::NoMatch }
            }
        ));
        assert_eq!(scope_reads.get(), 0);
    }
}

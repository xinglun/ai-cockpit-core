pub(crate) const PROTECTED_PATH_FAMILIES: [&str; 5] = [
    ".ai/decisions/**",
    ".ai/work-items/**",
    ".ai/evidence/**",
    ".github/workflows/**",
    ".gitlab-ci.yml",
];

macro_rules! may_delegate_scope_path {
    ($concrete:expr, $scope:expr => $no_exclusion:pat, $proven_disjoint:expr) => {{
        let scope = $scope;
        may_delegate_scope_path!(
            $concrete,
            scope.included,
            !matches!(scope.exclusion, $no_exclusion),
            $proven_disjoint
        )
    }};
    ($concrete:expr, $granted:expr, $excluded:expr, $proven_disjoint:expr) => {
        $concrete && $granted && !$excluded && $proven_disjoint
    };
}
macro_rules! protected_scope_relation_stays_disjoint {
    ($all_disjoint:expr, $relation:expr => $disjoint:pat) => {
        $all_disjoint && matches!($relation, $disjoint)
    };
}

pub(crate) use {may_delegate_scope_path, protected_scope_relation_stays_disjoint};

#[cfg(test)]
mod tests {
    use super::super::{ScopeRelation, delegated_scope_is_disjoint_from_protected_paths};
    use cockpit_core::authorized_scope::{PathMembership, decide_path_scope, path_membership};

    #[test]
    fn delegated_scope_reuses_exact_core_membership_and_protected_disjointness() {
        let scope = vec!["src/**".into(), "src/**/?.rs".into()];
        let path = "src/report.rs";
        assert!(delegated_scope_is_disjoint_from_protected_paths(path));
        for (patterns, expected, admitted) in [
            (vec!["docs/**".into()], PathMembership::NoMatch, true),
            (vec!["src/**/?.rs".into()], PathMembership::Unknown, false),
            (vec!["src/**".into()], PathMembership::Match, false),
            (
                vec!["docs/**".into(), "src/**/?.rs".into()],
                PathMembership::Unknown,
                false,
            ),
            (
                vec!["src/**/?.rs".into(), "src/**".into()],
                PathMembership::Match,
                false,
            ),
        ] {
            let decision = decide_path_scope(&scope, &patterns, path);
            assert_eq!(decision.exclusion, expected);
            let old_included = scope
                .iter()
                .any(|pattern| path_membership(pattern, path).proven() == Some(true));
            let old_excluded = patterns
                .iter()
                .any(|pattern| path_membership(pattern, path).proven() != Some(false));
            assert_eq!(decision.included, old_included);
            assert_eq!(decision.exclusion != PathMembership::NoMatch, old_excluded);
            assert_eq!(
                super::may_delegate_scope_path!(
                    true, decision => PathMembership::NoMatch,
                    delegated_scope_is_disjoint_from_protected_paths(path)
                ),
                admitted
            );
        }
        let outside = decide_path_scope(&["docs/**".into()], &[], path);
        assert!(!super::may_delegate_scope_path!(true, outside => PathMembership::NoMatch, true));
        let protected = ".github/workflows/release.yml";
        let decision = decide_path_scope(&["**".into()], &[], protected);
        assert!(!super::may_delegate_scope_path!(
            true, decision => PathMembership::NoMatch,
            delegated_scope_is_disjoint_from_protected_paths(protected)
        ));
    }

    #[test]
    fn protected_relation_fold_rejects_overlap_and_unknown_and_never_recovers_false() {
        for (prior, relation, expected) in [
            (true, ScopeRelation::Disjoint, true),
            (true, ScopeRelation::Overlap, false),
            (true, ScopeRelation::Unknown, false),
            (false, ScopeRelation::Disjoint, false),
        ] {
            assert_eq!(
                super::protected_scope_relation_stays_disjoint!(prior, relation => ScopeRelation::Disjoint),
                expected
            );
        }
    }
}

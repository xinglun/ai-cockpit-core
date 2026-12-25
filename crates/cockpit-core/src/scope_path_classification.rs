macro_rules! scope_path_blockers {
    ($included:expr, $excluded:expr) => {{ (!$included, !matches!($excluded, Some(false))) }};
}

pub(crate) use scope_path_blockers;

macro_rules! scope_inclusion_step {
    ($included:expr, $membership:expr) => {
        $included || matches!($membership, PathMembership::Match)
    };
}
pub(crate) use scope_inclusion_step;

macro_rules! scope_exclusion_step {
    ($previous:expr, $membership:expr) => {
        match ($previous, $membership) {
            (PathMembership::Match, _) | (_, PathMembership::Match) => PathMembership::Match,
            (PathMembership::Unknown, _) | (_, PathMembership::Unknown) => PathMembership::Unknown,
            _ => PathMembership::NoMatch,
        }
    };
}
pub(crate) use scope_exclusion_step;

macro_rules! scope_path_blockers_typed {
    ($included:expr, $exclusion:expr) => {
        scope_path_blockers!(
            $included,
            match $exclusion {
                PathMembership::Match => Some(true),
                PathMembership::NoMatch => Some(false),
                PathMembership::Unknown => None,
            }
        )
    };
}
pub(crate) use scope_path_blockers_typed;

macro_rules! scope_glob_marker {
    ($character:expr) => {
        matches!($character, '*' | '?' | '[' | ']' | '{' | '}')
    };
}
pub(crate) use scope_glob_marker;

macro_rules! scope_prefix_boundary {
    ($prefix_matches:expr, $path_length:expr, $prefix_length:expr, $slash_at_boundary:expr) => {
        $prefix_matches && ($path_length == $prefix_length || $slash_at_boundary)
    };
}
pub(crate) use scope_prefix_boundary;

macro_rules! normalized_scope_membership {
    (
        $invalid:expr, $exact_or_all:expr, $prefix_match:expr, $has_glob:expr,
        $component_match:expr, $static_disjoint:expr
    ) => {
        if $invalid {
            PathMembership::Unknown
        } else if $exact_or_all {
            PathMembership::Match
        } else if let Some(matched) = $prefix_match {
            if matched {
                PathMembership::Match
            } else {
                PathMembership::NoMatch
            }
        } else if !$has_glob {
            PathMembership::NoMatch
        } else if let Some(matched) = $component_match {
            if matched {
                PathMembership::Match
            } else {
                PathMembership::NoMatch
            }
        } else if $static_disjoint {
            PathMembership::NoMatch
        } else {
            PathMembership::Unknown
        }
    };
}
pub(crate) use normalized_scope_membership;

macro_rules! filename_glob_step {
    ($pattern:expr, $value:expr, $pattern_index:expr, $value_index:expr, $last_star:expr, $saved_value_index:expr) => {{
        let pattern = $pattern;
        let value = $value;
        let p = $pattern_index;
        let v = $value_index;
        let last_star = $last_star;
        let saved = $saved_value_index;
        if p < pattern.len() && pattern[p] != '*' && pattern[p] == value[v] {
            Some((p + 1, v + 1, last_star, saved))
        } else if p < pattern.len() && pattern[p] == '*' {
            Some((p + 1, v, Some(p), v))
        } else if let Some(star) = last_star {
            Some((star + 1, saved + 1, last_star, saved + 1))
        } else {
            None
        }
    }};
}
pub(crate) use filename_glob_step;

macro_rules! filename_glob_trailing_star {
    ($pattern:expr, $index:expr) => {
        $index < $pattern.len() && $pattern[$index] == '*'
    };
}
pub(crate) use filename_glob_trailing_star;

macro_rules! filename_glob_native {
    ($block:block) => {
        $block
    };
}
pub(crate) use filename_glob_native;

macro_rules! filename_glob_execute {
    ($pattern:ident, $value:ident) => {
        filename_glob_execute!(
            filename_glob_native, $pattern, $value, p, v, star, saved,
            [], [], [], [], []
        )
    };
    ($expand:ident, $pattern:ident, $value:ident, $p:ident, $v:ident, $star:ident, $saved:ident,
        [$($initial:tt)*], [$($main_invariant:tt)*], [$($step:tt)*],
        [$($after_search:tt)*], [$($trailing_invariant:tt)*]) => {
        $expand! {{
            $($initial)*
            let mut $p = 0usize;
            let mut $v = 0usize;
            let mut $star: Option<usize> = None;
            let mut $saved = 0usize;
            while $v < $value.len() $($main_invariant)* {
                let next = filename_glob_step!($pattern, $value, $p, $v, $star, $saved);
                $($step)*
                let Some((np, nv, ns, nd)) = next else { return false; };
                $p = np;
                $v = nv;
                $star = ns;
                $saved = nd;
            }
            $($after_search)*
            while filename_glob_trailing_star!($pattern, $p) $($trailing_invariant)* {
                $p += 1;
            }
            $p == $pattern.len()
        }}
    };
}
pub(crate) use filename_glob_execute;

#[cfg(test)]
mod tests {
    use crate::authorized_scope::{PathMembership, decide_path_scope, path_membership};

    #[test]
    fn greedy_filename_language_matches_independent_dynamic_programming_oracle() {
        fn words(alphabet: &[char], maximum: usize) -> Vec<String> {
            let mut layer = vec![String::new()];
            let mut all = Vec::new();
            for _ in 0..maximum {
                let mut next = Vec::new();
                for prefix in &layer {
                    for character in alphabet {
                        let mut word = prefix.clone();
                        word.push(*character);
                        next.push(word);
                    }
                }
                all.extend(next.iter().cloned());
                layer = next;
            }
            all
        }
        fn reference(pattern: &str, value: &str) -> bool {
            let characters = value.chars().collect::<Vec<_>>();
            let mut previous = vec![false; characters.len() + 1];
            previous[0] = true;
            for character in pattern.chars() {
                let mut next = vec![false; characters.len() + 1];
                if character == '*' {
                    next[0] = previous[0];
                    for index in 1..next.len() {
                        next[index] = previous[index] || next[index - 1];
                    }
                } else {
                    for index in 1..next.len() {
                        next[index] = previous[index - 1] && character == characters[index - 1];
                    }
                }
                previous = next;
            }
            previous[characters.len()]
        }
        for pattern in words(&['a', 'b', '*'], 6) {
            for value in words(&['a', 'b'], 6) {
                assert_eq!(
                    path_membership(&pattern, &value),
                    if reference(&pattern, &value) {
                        PathMembership::Match
                    } else {
                        PathMembership::NoMatch
                    },
                    "{pattern:?} {value:?}"
                );
            }
        }
    }

    #[test]
    fn actual_normalized_path_matcher_preserves_exact_prefix_and_supported_glob() {
        use PathMembership::*;
        for (pattern, path, expected) in [
            ("src/**", "src", Match),
            ("src/**", "src/a.rs", Match),
            ("src/**", "src-old/a.rs", NoMatch),
            ("**", "src/a.rs", Match),
            ("src/a.rs", "src\\a.rs", Match),
            ("src/./a.rs", "src/a.rs", Match),
            ("src/*.rs", "src/app.rs", Match),
            ("src/*.rs", "src/deep/app.rs", NoMatch),
            ("src/a*b*c", "src/azbyc", Match),
            ("src/a*b*c", "src/azbyd", NoMatch),
            ("src/*a*ab", "src/aaab", Match),
            ("src/a**b", "src/ab", Match),
            ("src/*.rs", "src/app.py", NoMatch),
            ("src/?pp.rs", "src/app.rs", Unknown),
            ("src/**/app.rs", "src/app.rs", Unknown),
            ("src/../secret", "secret", Unknown),
            ("C:/src/a.rs", "src/a.rs", Unknown),
            ("/src/a.rs", "src/a.rs", Unknown),
        ] {
            assert_eq!(
                path_membership(pattern, path),
                expected,
                "{pattern:?} {path:?}"
            );
        }
    }

    #[test]
    fn actual_path_membership_aggregation_never_loses_unknown_or_match_exclusions() {
        use PathMembership::*;
        let path = "src/app.rs";
        let scope = vec!["src/**".into()];
        let unknown = "src/**/app.rs";
        assert_eq!(path_membership(unknown, path), Unknown);
        let no_match = "docs/**";
        let exact = "src/app.rs";
        for (patterns, result) in [
            (vec![no_match], NoMatch),
            (vec![unknown, no_match], Unknown),
            (vec![no_match, unknown], Unknown),
            (vec![unknown, exact], Match),
            (vec![exact, unknown], Match),
        ] {
            let exclusions = patterns.into_iter().map(str::to_owned).collect::<Vec<_>>();
            let decision = decide_path_scope(&scope, &exclusions, path);
            assert!(decision.included);
            assert_eq!(decision.exclusion, result);
            assert_eq!(decision.allows(), result == NoMatch);
        }
        let excluded = decide_path_scope(&["docs/**".into(), unknown.into()], &[], path);
        assert!(!excluded.included);
        assert!(!excluded.allows());
        assert!(decide_path_scope(&[exact.into(), unknown.into()], &[], path).allows());
    }
}

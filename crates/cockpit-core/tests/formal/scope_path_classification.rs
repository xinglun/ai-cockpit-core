use vstd::prelude::*;

#[path = "../../src/scope_path_classification.rs"]
mod rule;

use rule::{scope_path_blockers, scope_path_blockers_typed, scope_inclusion_step, scope_exclusion_step, scope_glob_marker, scope_prefix_boundary, normalized_scope_membership, filename_glob_step, filename_glob_trailing_star, filename_glob_execute};

verus! {
    #[derive(Clone, Copy)]
    enum PathMembership { Match, NoMatch, Unknown }

    fn classify(inclusions: &[PathMembership], exclusions: &[PathMembership]) -> (blockers: (bool, bool))
        ensures
            blockers.0 <==> !(exists |i: int| 0 <= i < inclusions@.len() && inclusions@[i] == PathMembership::Match),
            blockers.1 <==> (exists |i: int| 0 <= i < exclusions@.len() && exclusions@[i] != PathMembership::NoMatch),
            (!blockers.0 && !blockers.1) <==>
                (exists |i: int| 0 <= i < inclusions@.len() && inclusions@[i] == PathMembership::Match)
                && (forall |i: int| 0 <= i < exclusions@.len() ==> exclusions@[i] == PathMembership::NoMatch),
    {
        let mut included = false;
        let mut index = 0;
        while index < inclusions.len()
            invariant
                0 <= index <= inclusions.len(),
                included <==> (exists |i: int| 0 <= i < index && inclusions@[i] == PathMembership::Match),
            decreases inclusions.len() - index,
        {
            included = scope_inclusion_step!(included, inclusions[index]);
            index += 1;
        }
        let mut exclusion = PathMembership::NoMatch;
        let mut index = 0;
        while index < exclusions.len()
            invariant
                0 <= index <= exclusions.len(),
                (exclusion == PathMembership::Match) <==> (exists |i: int| 0 <= i < index && exclusions@[i] == PathMembership::Match),
                (exclusion == PathMembership::NoMatch) <==> (forall |i: int| 0 <= i < index ==> exclusions@[i] == PathMembership::NoMatch),
            decreases exclusions.len() - index,
        {
            exclusion = scope_exclusion_step!(exclusion, exclusions[index]);
            index += 1;
        }
        scope_path_blockers_typed!(included, exclusion)
    }

    fn scope_glob_marker_matches_exact_supported_and_unsupported_markers(character: char) -> (marked: bool)
        ensures marked <==> character == '*' || character == '?' || character == '['
            || character == ']' || character == '{' || character == '}',
    {
        scope_glob_marker!(character)
    }

    fn exact_scope_prefix_contains(path: &[u8], prefix: &[u8]) -> (contained: bool)
        ensures contained <==> path@.len() >= prefix@.len()
            && (forall |i: int| 0 <= i < prefix@.len() ==> path@[i] == prefix@[i])
            && (path@.len() == prefix@.len() || path@[prefix@.len() as int] == b'/'),
    {
        if path.len() < prefix.len() { return false; }
        let mut index = 0;
        while index < prefix.len()
            invariant
                0 <= index <= prefix.len() <= path.len(),
                forall |i: int| 0 <= i < index ==> path@[i] == prefix@[i],
            decreases prefix.len() - index,
        {
            if path[index] != prefix[index] { return false; }
            index += 1;
        }
        let slash = path.len() > prefix.len() && path[prefix.len()] == b'/';
        scope_prefix_boundary!(true, path.len(), prefix.len(), slash)
    }

    fn normalized_scope_route_preserves_exact_prefix_and_unknown_fallback(
        invalid: bool, exact_or_all: bool, prefix: Option<bool>, has_glob: bool,
        component: Option<bool>, disjoint: bool,
    ) -> (membership: PathMembership)
        ensures membership == if invalid {
            PathMembership::Unknown
        } else if exact_or_all {
            PathMembership::Match
        } else if prefix == Some(true) {
            PathMembership::Match
        } else if prefix == Some(false) || !has_glob {
            PathMembership::NoMatch
        } else if component == Some(true) {
            PathMembership::Match
        } else if component == Some(false) || disjoint {
            PathMembership::NoMatch
        } else {
            PathMembership::Unknown
        },
    {
        normalized_scope_membership!(invalid, exact_or_all, prefix, has_glob, component, disjoint)
    }

    fn filename_glob_step_preserves_bounds_and_progress(
        pattern: &[char], value: &[char], p: usize, v: usize, last_star: Option<usize>, saved: usize,
    ) -> (next: Option<(usize, usize, Option<usize>, usize)>)
        requires
            p <= pattern.len(),
            v < value.len(),
            saved <= v,
            last_star.is_some() ==> last_star->0 < pattern.len() && pattern@[last_star->0 as int] == '*',
        ensures
            next == if p < pattern.len() && pattern@[p as int] != '*' && pattern@[p as int] == value@[v as int] {
                Some(((p + 1) as usize, (v + 1) as usize, last_star, saved))
            } else if p < pattern.len() && pattern@[p as int] == '*' {
                Some(((p + 1) as usize, v, Some(p), v))
            } else if last_star.is_some() {
                Some(((last_star->0 + 1) as usize, (saved + 1) as usize, last_star, (saved + 1) as usize))
            } else {
                None
            },
            next.is_some() ==> (next->0).0 <= pattern.len() && (next->0).1 <= value.len()
                && (next->0).3 <= (next->0).1 && saved <= (next->0).3,
            next.is_some() && (next->0).2.is_some() ==> ((next->0).2)->0 < pattern.len()
                && pattern@[((next->0).2)->0 as int] == '*',
            next.is_some() ==> (next->0).3 > saved || ((next->0).3 == saved && (next->0).0 > p),
    {
        filename_glob_step!(pattern, value, p, v, last_star, saved)
    }

    fn filename_glob_trailing_acceptance_matches_only_stars(pattern: &[char], start: usize) -> (accepted: bool)
        requires start <= pattern.len(),
        ensures accepted <==> (forall |i: int| start <= i < pattern@.len() ==> pattern@[i] == '*'),
    {
        let mut index = start;
        while filename_glob_trailing_star!(pattern, index)
            invariant
                start <= index <= pattern.len(),
                forall |i: int| start <= i < index ==> pattern@[i] == '*',
            decreases pattern.len() - index,
        {
            index += 1;
        }
        index == pattern.len()
    }


    spec fn filename_glob_language(pattern: Seq<char>, value: Seq<char>) -> bool
        decreases pattern.len() + value.len(),
    {
        if pattern.len() == 0 {
            value.len() == 0
        } else if pattern.last() == '*' {
            filename_glob_language(pattern.drop_last(), value)
                || (value.len() > 0 && filename_glob_language(pattern, value.drop_last()))
        } else {
            value.len() > 0 && pattern.last() == value.last()
                && filename_glob_language(pattern.drop_last(), value.drop_last())
        }
    }

    fn filename_glob_step_preserves_consumed_prefix(
        pattern: &[char], value: &[char], p: usize, v: usize, last_star: Option<usize>, saved: usize,
    ) -> (next: Option<(usize, usize, Option<usize>, usize)>)
        requires
            p <= pattern.len(), v < value.len(), saved <= v,
            filename_glob_language(pattern@.take(p as int), value@.take(v as int)),
            last_star.is_some() ==> last_star->0 < pattern.len() && pattern@[last_star->0 as int] == '*'
                && filename_glob_language(pattern@.take((last_star->0 + 1) as int), value@.take(saved as int)),
        ensures
            next.is_some() ==> filename_glob_language(pattern@.take((next->0).0 as int), value@.take((next->0).1 as int)),
            next.is_some() && (next->0).2.is_some() ==>
                filename_glob_language(pattern@.take((((next->0).2)->0 + 1) as int), value@.take((next->0).3 as int)),
    {
        let next = filename_glob_step!(pattern, value, p, v, last_star, saved);
        proof {
            if p < pattern.len() && pattern@[p as int] != '*' && pattern@[p as int] == value@[v as int] {
                let pattern_next = pattern@.take((p + 1) as int);
                let value_next = value@.take((v + 1) as int);
                assert(pattern_next.drop_last() =~= pattern@.take(p as int));
                assert(value_next.drop_last() =~= value@.take(v as int));
                assert(pattern_next.last() == value_next.last());
                assert(filename_glob_language(pattern_next, value_next));
            } else if p < pattern.len() && pattern@[p as int] == '*' {
                let pattern_next = pattern@.take((p + 1) as int);
                assert(pattern_next.drop_last() =~= pattern@.take(p as int));
                assert(pattern_next.last() == '*');
                assert(filename_glob_language(pattern_next, value@.take(v as int)));
            } else if last_star.is_some() {
                let pattern_star = pattern@.take((last_star->0 + 1) as int);
                let value_next = value@.take((saved + 1) as int);
                assert(pattern_star.last() == '*');
                assert(value_next.drop_last() =~= value@.take(saved as int));
                assert(filename_glob_language(pattern_star, value_next));
            }
        }
        next
    }

    proof fn filename_glob_trailing_stars_preserve_language(
        pattern: Seq<char>, value: Seq<char>, start: nat,
    )
        requires
            start <= pattern.len(),
            filename_glob_language(pattern.take(start as int), value),
            forall |i: int| start <= i < pattern.len() ==> pattern[i] == '*',
        ensures filename_glob_language(pattern, value),
        decreases pattern.len() - start,
    {
        if start < pattern.len() {
            let next = pattern.take((start + 1) as int);
            assert(next.last() == '*');
            assert(next.drop_last() =~= pattern.take(start as int));
            assert(filename_glob_language(next, value));
            filename_glob_trailing_stars_preserve_language(pattern, value, start + 1);
        } else {
            assert(pattern.take(start as int) =~= pattern);
        }
    }

    spec fn front_language(pattern: Seq<char>, value: Seq<char>, p: int, v: int) -> bool
        decreases pattern.len() - p + value.len() - v,
        when 0 <= p <= pattern.len() && 0 <= v <= value.len()
    {
        if p == pattern.len() { v == value.len() }
        else if pattern[p] == '*' {
            front_language(pattern, value, p + 1, v)
                || (v < value.len() && front_language(pattern, value, p, v + 1))
        } else {
            v < value.len() && pattern[p] == value[v] && front_language(pattern, value, p + 1, v + 1)
        }
    }

    proof fn sole_star_matches_any_value(pattern: Seq<char>, value: Seq<char>)
        requires pattern.len() == 1, pattern[0] == '*',
        ensures filename_glob_language(pattern, value),
        decreases value.len(),
    {
        reveal(filename_glob_language);
        assert(pattern.last() == pattern[0]);
        if value.len() > 0 { sole_star_matches_any_value(pattern, value.drop_last()); }
        else { assert(pattern.drop_last() =~= Seq::<char>::empty()); assert(filename_glob_language(pattern.drop_last(), value)); }
        assert(filename_glob_language(pattern, value));
    }

    proof fn dp_front_recurrence(pattern: Seq<char>, value: Seq<char>)
        ensures filename_glob_language(pattern, value) == if pattern.len() == 0 {
            value.len() == 0
        } else if pattern.first() == '*' {
            filename_glob_language(pattern.drop_first(), value)
                || (value.len() > 0 && filename_glob_language(pattern, value.drop_first()))
        } else {
            value.len() > 0 && pattern.first() == value.first()
                && filename_glob_language(pattern.drop_first(), value.drop_first())
        },
        decreases pattern.len() + value.len(),
    {
        reveal_with_fuel(filename_glob_language, 3);
        if pattern.len() > 0 {
            if pattern.len() == 1 {
                assert(pattern.drop_first() =~= Seq::<char>::empty());
                assert(pattern.drop_last() =~= Seq::<char>::empty());
                assert(pattern.first() == pattern.last());
                if value.len() > 0 {
                    dp_front_recurrence(pattern, value.drop_last());
                    dp_front_recurrence(pattern, value.drop_first());
                    if value.len() == 1 { assert(value.first() == value.last()); }
                }
                if pattern.first() == '*' {
                    sole_star_matches_any_value(pattern, value);
                    if value.len() > 0 { sole_star_matches_any_value(pattern, value.drop_first()); }
                    assert(filename_glob_language(pattern, value) <==> filename_glob_language(pattern.drop_first(), value) || (value.len() > 0 && filename_glob_language(pattern, value.drop_first())));
                } else {
                    assert(filename_glob_language(pattern, value) <==> value.len() > 0 && pattern.first() == value.first() && filename_glob_language(pattern.drop_first(), value.drop_first()));
                }
            } else {
                let left = pattern.drop_last();
                let right = pattern.drop_first();
                assert(left.drop_first() =~= right.drop_last());
                assert(left.first() == pattern.first());
                assert(right.last() == pattern.last());
                dp_front_recurrence(left, value);
                if value.len() > 0 {
                    let before = value.drop_last();
                    let after = value.drop_first();
                    dp_front_recurrence(pattern, before);
                    dp_front_recurrence(left, before);
                    if value.len() > 1 {
                        assert(before.drop_first() =~= after.drop_last());
                        assert(before.first() == value.first());
                        assert(after.last() == value.last());
                    } else {
                        assert(before =~= Seq::<char>::empty());
                        assert(after =~= Seq::<char>::empty());
                        assert(value.first() == value.last());
                        dp_front_recurrence(pattern, before);
                        dp_front_recurrence(left, before);
                    }
                }
                if value.len() == 0 {
                    if pattern.first() == '*' { assert(filename_glob_language(pattern, value) <==> filename_glob_language(right, value)); }
                    else { assert(!filename_glob_language(pattern, value)); }
                } else if value.len() == 1 {
                    if pattern.first() == '*' { assert(filename_glob_language(pattern, value) <==> filename_glob_language(right, value) || filename_glob_language(pattern, value.drop_first())); }
                    else { assert(filename_glob_language(pattern, value) <==> pattern.first() == value.first() && filename_glob_language(right, value.drop_first())); }
                } else {
                    if pattern.first() == '*' { assert(filename_glob_language(pattern, value) <==> filename_glob_language(right, value) || filename_glob_language(pattern, value.drop_first())); }
                    else { assert(filename_glob_language(pattern, value) <==> pattern.first() == value.first() && filename_glob_language(right, value.drop_first())); }
                }
            }
        }
    }

    proof fn independent_dp_languages_equivalent(pattern: Seq<char>, value: Seq<char>, p: int, v: int)
        requires 0 <= p <= pattern.len(), 0 <= v <= value.len(),
        ensures front_language(pattern, value, p, v) <==> filename_glob_language(pattern.skip(p), value.skip(v)),
        decreases pattern.len() - p + value.len() - v,
    {
        reveal(front_language);
        let suffix = pattern.skip(p);
        let rest = value.skip(v);
        dp_front_recurrence(suffix, rest);
        if p < pattern.len() {
            assert(suffix.first() == pattern[p]);
            assert(suffix.drop_first() =~= pattern.skip(p + 1));
            independent_dp_languages_equivalent(pattern, value, p + 1, v);
            if v < value.len() {
                assert(rest.first() == value[v]);
                assert(rest.drop_first() =~= value.skip(v + 1));
                independent_dp_languages_equivalent(pattern, value, p, v + 1);
                independent_dp_languages_equivalent(pattern, value, p + 1, v + 1);
            }
        }
    }

    spec fn literal_segment(pattern: Seq<char>, start: int, end: int) -> bool {
        forall |i: int| start <= i < end ==> pattern[i] != '*'
    }

    spec fn equal_segment(pattern: Seq<char>, value: Seq<char>, start: int, end: int, offset: int) -> bool {
        forall |i: int| start <= i < end ==> pattern[i] == value[offset + i - start]
    }

    proof fn literal_segment_language(pattern: Seq<char>, value: Seq<char>, start: int, end: int, offset: int)
        requires 0 <= start <= end <= pattern.len(), 0 <= offset <= value.len(),
            literal_segment(pattern, start, end),
        ensures front_language(pattern, value, start, offset) <==>
            offset + end - start <= value.len() && equal_segment(pattern, value, start, end, offset)
                && front_language(pattern, value, end, offset + end - start),
        decreases end - start,
    {
        reveal(front_language);
        if start < end {
            assert(pattern[start] != '*');
            if offset < value.len() {
                assert(literal_segment(pattern, start + 1, end));
                literal_segment_language(pattern, value, start + 1, end, offset + 1);
                assert(equal_segment(pattern, value, start, end, offset) <==>
                    pattern[start] == value[offset] && equal_segment(pattern, value, start + 1, end, offset + 1)) by {
                    if equal_segment(pattern, value, start, end, offset) {
                        assert(pattern[start] == value[offset]);
                        assert forall |i: int| start + 1 <= i < end implies pattern[i] == value[offset + 1 + i - (start + 1)] by {
                            assert(pattern[i] == value[offset + i - start]);
                        }
                    } else if pattern[start] == value[offset] && equal_segment(pattern, value, start + 1, end, offset + 1) {
                        assert forall |i: int| start <= i < end implies pattern[i] == value[offset + i - start] by {
                            if i > start { assert(pattern[i] == value[offset + 1 + i - (start + 1)]); }
                        }
                    }
                }
            }
        }
    }

    spec fn candidates(pattern: Seq<char>, value: Seq<char>, start: int, lower: int) -> bool {
        exists |j: int| lower <= j <= value.len() && #[trigger] front_language(pattern, value, start, j)
    }

    proof fn star_language(pattern: Seq<char>, value: Seq<char>, p: int, v: int)
        requires 0 <= p < pattern.len(), pattern[p] == '*', 0 <= v <= value.len(),
        ensures front_language(pattern, value, p, v) <==> candidates(pattern, value, p + 1, v),
        decreases value.len() - v,
    {
        reveal(front_language);
        if v < value.len() { star_language(pattern, value, p, v + 1); }
        if front_language(pattern, value, p, v) {
            if front_language(pattern, value, p + 1, v) {
                assert(candidates(pattern, value, p + 1, v));
            } else {
                assert(v < value.len());
                assert(candidates(pattern, value, p + 1, v + 1));
                let j = choose |j: int| v + 1 <= j <= value.len() && #[trigger] front_language(pattern, value, p + 1, j);
                assert(candidates(pattern, value, p + 1, v));
            }
        }
        if candidates(pattern, value, p + 1, v) {
            let j = choose |j: int| v <= j <= value.len() && #[trigger] front_language(pattern, value, p + 1, j);
            if j == v { assert(front_language(pattern, value, p + 1, v)); }
            else {
                assert(v < value.len());
                assert(candidates(pattern, value, p + 1, v + 1));
            }
            assert(front_language(pattern, value, p, v));
        }
    }

    proof fn candidate_advance_star(pattern: Seq<char>, value: Seq<char>, start: int, p: int, saved: int)
        requires 0 <= start <= p < pattern.len(), 0 <= saved <= saved + p - start <= value.len(),
            literal_segment(pattern, start, p), equal_segment(pattern, value, start, p, saved), pattern[p] == '*',
        ensures candidates(pattern, value, start, saved) <==> candidates(pattern, value, p + 1, saved + p - start),
    {
        let v = saved + p - start;
        reveal(front_language);
        if candidates(pattern, value, start, saved) {
            let j = choose |j: int| saved <= j <= value.len() && #[trigger] front_language(pattern, value, start, j);
            literal_segment_language(pattern, value, start, p, j);
            assert(front_language(pattern, value, p, j + p - start));
            star_language(pattern, value, p, j + p - start);
            assert(candidates(pattern, value, p + 1, v)) by {
                let k = choose |k: int| j + p - start <= k <= value.len() && #[trigger] front_language(pattern, value, p + 1, k);
                assert(v <= k <= value.len());
                assert(front_language(pattern, value, p + 1, k));
            }
        }
        if candidates(pattern, value, p + 1, v) {
            star_language(pattern, value, p, v);
            assert(front_language(pattern, value, p, v));
            literal_segment_language(pattern, value, start, p, saved);
            assert(front_language(pattern, value, start, saved));
            assert(candidates(pattern, value, start, saved));
        }
    }

    proof fn candidate_retry(pattern: Seq<char>, value: Seq<char>, start: int, p: int, saved: int)
        requires 0 <= start <= p <= pattern.len(), 0 <= saved <= saved + p - start < value.len(),
            literal_segment(pattern, start, p), equal_segment(pattern, value, start, p, saved),
            p == pattern.len() || (pattern[p] != '*' && pattern[p] != value[saved + p - start]),
        ensures candidates(pattern, value, start, saved) <==> candidates(pattern, value, start, saved + 1),
    {
        reveal(front_language);
        literal_segment_language(pattern, value, start, p, saved);
        assert(!front_language(pattern, value, p, saved + p - start));
        assert(!front_language(pattern, value, start, saved));
        if candidates(pattern, value, start, saved) {
            let j = choose |j: int| saved <= j <= value.len() && #[trigger] front_language(pattern, value, start, j);
            assert(j >= saved + 1);
            assert(candidates(pattern, value, start, saved + 1));
        }
        if candidates(pattern, value, start, saved + 1) {
            let j = choose |j: int| saved + 1 <= j <= value.len() && #[trigger] front_language(pattern, value, start, j);
            assert(j >= saved);
            assert(candidates(pattern, value, start, saved));
        }
    }

    proof fn candidate_at_end(pattern: Seq<char>, value: Seq<char>, start: int, p: int, saved: int)
        requires 0 <= start <= p <= pattern.len(), 0 <= saved <= value.len(),
            saved + p - start == value.len(),
            literal_segment(pattern, start, p), equal_segment(pattern, value, start, p, saved),
        ensures candidates(pattern, value, start, saved) <==> front_language(pattern, value, p, value.len() as int),
    {
        if candidates(pattern, value, start, saved) {
            let j = choose |j: int| saved <= j <= value.len() && #[trigger] front_language(pattern, value, start, j);
            literal_segment_language(pattern, value, start, p, j);
            assert(j == saved);
            assert(front_language(pattern, value, p, value.len() as int));
        }
        if front_language(pattern, value, p, value.len() as int) {
            literal_segment_language(pattern, value, start, p, saved);
            assert(front_language(pattern, value, start, saved));
            assert(candidates(pattern, value, start, saved));
        }
    }

    proof fn empty_suffix_language(pattern: Seq<char>, value: Seq<char>, p: int)
        requires 0 <= p <= pattern.len(),
        ensures front_language(pattern, value, p, value.len() as int) <==>
            (forall |i: int| p <= i < pattern.len() ==> pattern[i] == '*'),
        decreases pattern.len() - p,
    {
        reveal(front_language);
        if p < pattern.len() && pattern[p] == '*' {
            empty_suffix_language(pattern, value, p + 1);
            star_language(pattern, value, p, value.len() as int);
            if candidates(pattern, value, p + 1, value.len() as int) {
                let j = choose |j: int| value.len() <= j <= value.len() && #[trigger] front_language(pattern, value, p + 1, j);
                assert(j == value.len());
            }
            if front_language(pattern, value, p + 1, value.len() as int) {
                assert(candidates(pattern, value, p + 1, value.len() as int));
            }
            assert(front_language(pattern, value, p, value.len() as int) <==> front_language(pattern, value, p + 1, value.len() as int));
        }
    }

    fn filename_greedy_complete(pattern: &[char], value: &[char]) -> (accepted: bool)
        ensures accepted <==> front_language(pattern@, value@, 0, 0),
            accepted <==> filename_glob_language(pattern@, value@),
    {
        filename_glob_execute!(verus_exec_expr, pattern, value, p, v, star, saved,
            [proof {
            independent_dp_languages_equivalent(pattern@, value@, 0, 0);
            assert(pattern@.skip(0) =~= pattern@);
            assert(value@.skip(0) =~= value@);
        }],
            [invariant
                p <= pattern.len(), v <= value.len(), saved <= v,
                front_language(pattern@, value@, 0, 0) <==> filename_glob_language(pattern@, value@),
                star.is_some() ==> star->0 < p && pattern@[star->0 as int] == '*'
                    && v == saved + p - star->0 - 1
                    && literal_segment(pattern@, star->0 as int + 1, p as int)
                    && equal_segment(pattern@, value@, star->0 as int + 1, p as int, saved as int),
                front_language(pattern@, value@, 0, 0) <==> (if star.is_some() {
                    candidates(pattern@, value@, star->0 as int + 1, saved as int)
                } else { front_language(pattern@, value@, p as int, v as int) }),
            decreases value.len() - saved, pattern.len() - p,],
            [proof {
                reveal(front_language);
                if p < pattern.len() && pattern@[p as int] != '*' && pattern@[p as int] == value@[v as int] {
                    if star.is_some() {
                        let start = star->0 as int + 1;
                        assert forall |i: int| start <= i < p + 1 implies pattern@[i] != '*' by { if i < p { assert(pattern@[i] != '*'); } }
                        assert forall |i: int| start <= i < p + 1 implies pattern@[i] == value@[saved + i - start] by {
                            if i < p { assert(pattern@[i] == value@[saved + i - start]); }
                        }
                    } else {
                        assert(front_language(pattern@, value@, p as int, v as int) <==> front_language(pattern@, value@, p as int + 1, v as int + 1));
                    }
                } else if p < pattern.len() && pattern@[p as int] == '*' {
                    if star.is_some() {
                        candidate_advance_star(pattern@, value@, star->0 as int + 1, p as int, saved as int);
                    } else {
                        star_language(pattern@, value@, p as int, v as int);
                    }
                } else if star.is_some() {
                    candidate_retry(pattern@, value@, star->0 as int + 1, p as int, saved as int);
                } else {
                    assert(!front_language(pattern@, value@, p as int, v as int));
                }
            }],
            [proof {
            if star.is_some() { candidate_at_end(pattern@, value@, star->0 as int + 1, p as int, saved as int); }
            empty_suffix_language(pattern@, value@, p as int);
        }
        let start = p;],
            [invariant
                start <= p <= pattern.len(),
                front_language(pattern@, value@, 0, 0) <==> filename_glob_language(pattern@, value@),
                forall |i: int| start <= i < p ==> pattern@[i] == '*',
                front_language(pattern@, value@, 0, 0) <==> (forall |i: int| start <= i < pattern.len() ==> pattern@[i] == '*'),
            decreases pattern.len() - p,]
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn unknown_exclusion_can_pass() {
        let blockers = classify(&[PathMembership::Match], &[PathMembership::Unknown]);
        proof {
            assert(!blockers.0 && !blockers.1);
        }
    }
}

fn main() {}

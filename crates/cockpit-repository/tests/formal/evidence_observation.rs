use vstd::prelude::*;

#[path = "../../src/governance/runtime/evidence_observation_rule.rs"]
mod rule;
use rule::{
    evidence_component_fold, evidence_component_is_safe, evidence_reference_kind,
    evidence_reference_namespace_matches, evidence_scalar_control, evidence_scalar_whitespace, observe_evidence_record,
};

verus! {
    spec fn evidence_namespace() -> Seq<char> {
        seq!['.', 'a', 'i', '/', 'e', 'v', 'i', 'd', 'e', 'n', 'c', 'e', '/']
    }

    spec fn component_bounds(relative: Seq<char>, start: int, end: int) -> bool {
        0 <= start <= end <= relative.len()
            && (start == 0 || relative[start - 1] == '/')
            && (end == relative.len() || relative[end] == '/')
            && forall|i: int| start <= i < end ==> #[trigger] relative[i] != '/'
    }

    spec fn canonical_reference(relative: Seq<char>) -> bool {
        forall|start: int, end: int| #[trigger] component_bounds(relative, start, end)
            ==> component_safe(Component { value: relative.subrange(start, end) })
    }

    proof fn evidence_observation_requires_its_exact_namespace_and_canonical_reference(
        relative: Seq<char>,
    )
        ensures
            observe_evidence_record!(relative, evidence_namespace(), starts_with_exact_namespace, canonical_reference)
                <==> (relative.len() >= evidence_namespace().len()
                    && relative.take(evidence_namespace().len() as int) =~= evidence_namespace()
                    && canonical_reference(relative)),
    {}

    enum EvidenceReferenceKind { Relative, BasenameWithSuffix, BasenameWithoutSuffix }

    spec fn has_slash(value: Seq<char>) -> bool {
        exists|i: int| 0 <= i < value.len() && #[trigger] value[i] == '/'
    }

    spec fn has_json_suffix(value: Seq<char>) -> bool {
        value.len() >= 5 && value.subrange(value.len() - 5, value.len() as int)
            =~= seq!['.', 'j', 's', 'o', 'n']
    }

    proof fn requested_reference_shape_is_exact(value: Seq<char>) {
        let kind = evidence_reference_kind!(value, has_slash, has_json_suffix);
        assert((kind is Relative) <==> has_slash(value));
        assert((kind is BasenameWithSuffix) <==> !has_slash(value) && has_json_suffix(value));
        assert((kind is BasenameWithoutSuffix) <==> !has_slash(value) && !has_json_suffix(value));
    }

    struct Component {
        value: Seq<char>,
    }

    spec fn scalar_whitespace(character: char) -> bool {
        evidence_scalar_whitespace!(character as u32)
    }

    spec fn scalar_control(character: char) -> bool {
        evidence_scalar_control!(character as u32)
    }

    spec fn empty(part: Component) -> bool { part.value.len() == 0 }
    spec fn terminal_dot(part: Component) -> bool {
        part.value.len() > 0 && part.value[part.value.len() - 1] == '.'
    }
    spec fn trim_equal(part: Component) -> bool {
        part.value.len() == 0 || (!scalar_whitespace(part.value[0])
            && !scalar_whitespace(part.value[part.value.len() - 1]))
    }
    spec fn separator(part: Component) -> bool {
        exists|i: int| 0 <= i < part.value.len()
            && ((#[trigger] part.value[i] == ':') || part.value[i] == '\\')
    }
    spec fn control(part: Component) -> bool {
        exists|i: int| 0 <= i < part.value.len() && scalar_control(#[trigger] part.value[i])
    }

    proof fn lexical_component_rule_preserves_all_character_constraints(part: Component) {
        let admitted = evidence_component_is_safe!(
            part, empty, terminal_dot, trim_equal, separator, control
        );
        assert(admitted <==> (!empty(part) && !terminal_dot(part)
            && trim_equal(part) && !separator(part) && !control(part)));
        assert(admitted ==> part.value.len() > 0);
        assert(admitted ==> part.value[part.value.len() - 1] != '.');
    }

    spec fn unicode_blank_code(code: u32) -> bool {
        9 <= code <= 13 || code == 32 || code == 133 || code == 160 || code == 5760
            || 8192 <= code <= 8202 || code == 8232 || code == 8233 || code == 8239
            || code == 8287 || code == 12288
    }

    spec fn unicode_control_code(code: u32) -> bool { code <= 31 || 127 <= code <= 159 }

    proof fn admitted_component_has_only_permitted_characters(value: Seq<char>)
        ensures
            component_safe(Component { value }) <==> value.len() > 0
                && !unicode_blank_code(value[0] as u32)
                && !unicode_blank_code(value[value.len() - 1] as u32)
                && value[value.len() - 1] != '.'
                && (forall|i: int| 0 <= i < value.len() ==> #[trigger] value[i] != ':'
                    && value[i] != '\\' && !unicode_control_code(value[i] as u32)),
    {
        let part = Component { value };
        assert forall|character: char| #[trigger] scalar_whitespace(character)
            == unicode_blank_code(character as u32) by {}
        assert forall|character: char| #[trigger] scalar_control(character)
            == unicode_control_code(character as u32) by {}
        if component_safe(part) {
            assert forall|i: int| 0 <= i < value.len() implies #[trigger] value[i] != ':'
                && value[i] != '\\' && !unicode_control_code(value[i] as u32) by {
                assert(!separator(part) && !control(part));
                assert(part.value[i] == value[i]);
                assert(!scalar_control(part.value[i]));
            }
        }
    }

    #[cfg(cockpit_verus_negative_evidence_component_control)]
    proof fn an_interior_control_character_can_be_admitted() {
        let clean = seq!['a', 'b', 'c'];
        let changed = seq!['a', '\u{7f}', 'c'];
        admitted_component_has_only_permitted_characters(clean);
        admitted_component_has_only_permitted_characters(changed);
        assert(component_safe(Component { value: clean }));
        assert(changed[1] == '\u{7f}');
        assert(!component_safe(Component { value: changed }));
        assert(component_safe(Component { value: changed }));
    }

    spec fn starts_with_exact_namespace(path: Seq<char>, prefix: Seq<char>) -> bool {
        path.len() >= prefix.len() && path.take(prefix.len() as int) =~= prefix
    }

    proof fn exact_namespace_prefix_requires_matching_initial_characters(path: Seq<char>) {
        let namespace = seq!['.', 'a', 'i', '/', 'e', 'v', 'i', 'd', 'e', 'n', 'c', 'e', '/'];
        assert(evidence_reference_namespace_matches!(
            path, namespace, starts_with_exact_namespace
        ) <==> (path.len() >= namespace.len() && path.take(namespace.len() as int) =~= namespace));
        let admitted = evidence_reference_namespace_matches!(path, namespace, starts_with_exact_namespace);
        if admitted {
            assert forall|i: int| 0 <= i < 13 implies #[trigger] path[i] == namespace[i] by {
                assert(path.take(13)[i] == path[i]);
            }
        }
        assert(admitted <==> path.len() >= 13
            && path[0] == '.' && path[1] == 'a' && path[2] == 'i' && path[3] == '/'
            && path[4] == 'e' && path[5] == 'v' && path[6] == 'i' && path[7] == 'd'
            && path[8] == 'e' && path[9] == 'n' && path[10] == 'c' && path[11] == 'e'
            && path[12] == '/') by {
            if path.len() >= 13
                && path[0] == '.' && path[1] == 'a' && path[2] == 'i' && path[3] == '/'
                && path[4] == 'e' && path[5] == 'v' && path[6] == 'i' && path[7] == 'd'
                && path[8] == 'e' && path[9] == 'n' && path[10] == 'c' && path[11] == 'e'
                && path[12] == '/' {
                assert(path.take(13) =~= namespace);
            }
        }
    }

    spec fn component_safe(part: Component) -> bool {
        evidence_component_is_safe!(part, empty, terminal_dot, trim_equal, separator, control)
    }

    spec fn every_component_safe(parts: Seq<Component>) -> bool {
        forall|i: int| 0 <= i < parts.len() ==> component_safe(#[trigger] parts[i])
    }

    proof fn component_fold_requires_every_lexically_safe_part(parts: Seq<Component>, next: Component)
        ensures
            every_component_safe(Seq::empty()),
            evidence_component_fold!(every_component_safe(parts), next, component_safe)
                == every_component_safe(parts.push(next)),
    {
        if every_component_safe(parts) && component_safe(next) {
            assert forall|i: int| 0 <= i < parts.push(next).len() implies component_safe(#[trigger] parts.push(next)[i]) by {
                if i < parts.len() {
                    assert(parts.push(next)[i] == parts[i]);
                } else {
                    assert(i == parts.len());
                    assert(parts.push(next)[i] == next);
                }
            }
        } else if every_component_safe(parts.push(next)) {
            assert forall|i: int| 0 <= i < parts.len() implies component_safe(#[trigger] parts[i]) by {
                assert(parts.push(next)[i] == parts[i]);
            }
            assert(parts.push(next)[parts.len() as int] == next);
            assert(component_safe(next));
        }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn a_non_evidence_reference_can_reach_the_observation_reader() {
        let relative = seq!['x', '/', 'a'];
        let allowed = observe_evidence_record!(relative, evidence_namespace(), starts_with_exact_namespace, canonical_reference);
        assert(allowed);
    }
}

fn main() {}

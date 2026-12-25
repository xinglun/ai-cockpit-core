use vstd::prelude::*;

#[path = "../../src/probe_outcome_publish_rule.rs"]
mod rule;
use rule::{may_publish_probe_outcome, probe_outcome_binding_matches, probe_control_character,
    probe_whitespace_character, probe_identifier_character_valid, probe_reference_character_valid,
    probe_subject_valid, probe_evidence_item_admitted, probe_evidence_conflicts};

verus! {
    struct ProbeOutcomeBinding<'a> {
        repository_id: &'a str, work_item_id: &'a str, contract_digest: &'a str,
        source_snapshot_digest: &'a str, declaration_policy_digest: &'a str,
    }
    struct ProbeOutcomeEvidence<'a> {
        probe_id: &'a str, evidence_ref: &'a str, evidence_digest: &'a str,
    }

    fn digest_equal(left: &str, right: &str) -> (equal: bool)
        ensures equal <==> left@ == right@,
    {
        left == right
    }

    spec fn scalar_control(code: char) -> bool {
        code as u32 <= 31 || (127 <= code as u32 <= 159)
    }

    spec fn scalar_whitespace(code: char) -> bool {
        (9 <= code as u32 <= 13) || code as u32 == 32 || code as u32 == 133
            || code as u32 == 160 || code as u32 == 5760 || (8192 <= code as u32 <= 8202)
            || code as u32 == 8232 || code as u32 == 8233 || code as u32 == 8239
            || code as u32 == 8287 || code as u32 == 12288
    }

    spec fn identifier_character_allowed(chars: Seq<char>, i: int) -> bool {
        !scalar_control(chars[i])
            && (!scalar_whitespace(chars[i]) || (i > 0 && i + 1 < chars.len()))
    }

    spec fn reference_character_allowed(chars: Seq<char>, i: int) -> bool {
        let start = i == 0 || chars[i - 1] == '/';
        let end = i + 1 == chars.len() || chars[i + 1] == '/';
        if chars[i] == '/' {
            !start && !end
        } else {
            !scalar_control(chars[i]) && chars[i] != ':' && chars[i] != '\\'
                && (!scalar_whitespace(chars[i]) || (!start && !end))
                && !(chars[i] == '.' && start
                    && (end || (i + 1 < chars.len() && chars[i + 1] == '.'
                        && (i + 2 == chars.len() || chars[i + 2] == '/'))))
        }
    }

    spec fn valid_identifier_spec(value: &str) -> bool {
        value@.len() > 0 && (forall |i: int| 0 <= i < value@.len() ==> identifier_character_allowed(value@, i))
    }

    spec fn valid_reference_spec(value: &str) -> bool {
        value@.len() > 0 && (forall |i: int| 0 <= i < value@.len() ==> reference_character_allowed(value@, i))
    }

    fn valid_identifier_text(value: &str) -> (valid: bool)
        ensures valid <==> valid_identifier_spec(value),
    {
        let chars: Vec<char> = value.chars().collect();
        if chars.len() == 0 { return false; }
        let mut i = 0;
        while i < chars.len()
            invariant
                chars@ == value@,
                chars.len() > 0,
                0 <= i <= chars.len(),
                forall |j: int| 0 <= j < i ==> identifier_character_allowed(value@, j),
            decreases chars.len() - i,
        {
            let previous = if i > 0 { Some(chars[i - 1]) } else { None };
            let next = if chars.len() - i > 1 { Some(chars[i + 1]) } else { None };
            let allowed = probe_identifier_character_valid!(chars[i], previous, next);
            assert(allowed == identifier_character_allowed(value@, i as int));
            if !allowed { return false; }
            i += 1;
        }
        true
    }

    fn valid_reference_text(value: &str) -> (valid: bool)
        ensures valid <==> valid_reference_spec(value),
    {
        let chars: Vec<char> = value.chars().collect();
        if chars.len() == 0 { return false; }
        let mut i = 0;
        while i < chars.len()
            invariant
                chars@ == value@,
                chars.len() > 0,
                0 <= i <= chars.len(),
                forall |j: int| 0 <= j < i ==> reference_character_allowed(value@, j),
            decreases chars.len() - i,
        {
            let previous = if i > 0 { Some(chars[i - 1]) } else { None };
            let next = if chars.len() - i > 1 { Some(chars[i + 1]) } else { None };
            let after_next = if chars.len() - i > 2 { Some(chars[i + 2]) } else { None };
            let allowed = probe_reference_character_valid!(chars[i], previous, next, after_next);
            assert(allowed == reference_character_allowed(value@, i as int));
            if !allowed { return false; }
            i += 1;
        }
        true
    }

    fn valid_evidence_list(items: &[ProbeOutcomeEvidence]) -> (valid: bool)
        ensures valid <==> (forall |i: int| 0 <= i < items@.len() ==> valid_identifier_spec(items@[i].probe_id) && valid_reference_spec(items@[i].evidence_ref))
            && (forall |i: int, j: int| 0 <= j < i < items@.len() ==> items@[i].probe_id@ != items@[j].probe_id@),
    {
        let mut index = 0;
        while index < items.len()
            invariant
                0 <= index <= items.len(),
                forall |i: int| 0 <= i < index ==> valid_identifier_spec(items@[i].probe_id) && valid_reference_spec(items@[i].evidence_ref),
                forall |i: int, j: int| 0 <= j < i < index ==> items@[i].probe_id@ != items@[j].probe_id@,
            decreases items.len() - index,
        {
            let mut previous = 0;
            let mut duplicate = false;
            while previous < index
                invariant
                    0 <= previous <= index < items.len(),
                    duplicate <==> (exists |j: int| 0 <= j < previous && items@[j].probe_id@ == items@[index as int].probe_id@),
                decreases index - previous,
            {
                duplicate = duplicate || items[previous].probe_id == items[index].probe_id;
                previous += 1;
            }
            let identifier = valid_identifier_text(items[index].probe_id);
            let reference = valid_reference_text(items[index].evidence_ref);
            if !probe_evidence_item_admitted!(identifier, reference, duplicate) {
                return false;
            }
            index += 1;
        }
        true
    }

    fn shared_probe_update_conflict(updated: &[ProbeOutcomeEvidence], remaining: &[ProbeOutcomeEvidence]) -> (conflict: bool)
        ensures conflict <==> (exists |i: int, j: int| 0 <= i < updated@.len() && 0 <= j < remaining@.len()
            && updated@[i].probe_id@ == remaining@[j].probe_id@
            && (updated@[i].evidence_ref@ == remaining@[j].evidence_ref@
                || updated@[i].evidence_digest@ == remaining@[j].evidence_digest@)),
    {
        let mut i = 0;
        while i < updated.len()
            invariant
                0 <= i <= updated.len(),
                forall |a: int, b: int| 0 <= a < i && 0 <= b < remaining@.len()
                    ==> updated@[a].probe_id@ != remaining@[b].probe_id@
                    || (updated@[a].evidence_ref@ != remaining@[b].evidence_ref@
                        && updated@[a].evidence_digest@ != remaining@[b].evidence_digest@),
            decreases updated.len() - i,
        {
            let mut j = 0;
            while j < remaining.len()
                invariant
                    0 <= j <= remaining.len(),
                    0 <= i < updated.len(),
                    forall |b: int| 0 <= b < j ==> updated@[i as int].probe_id@ != remaining@[b].probe_id@
                        || (updated@[i as int].evidence_ref@ != remaining@[b].evidence_ref@
                            && updated@[i as int].evidence_digest@ != remaining@[b].evidence_digest@),
                decreases remaining.len() - j,
            {
                if probe_evidence_conflicts!(&updated[i], &remaining[j], digest_equal) {
                    return true;
                }
                j += 1;
            }
            i += 1;
        }
        false
    }

    spec fn exact_binding(current: &ProbeOutcomeBinding, recorded: &ProbeOutcomeBinding) -> bool {
        current.repository_id@ == recorded.repository_id@
            && current.work_item_id@ == recorded.work_item_id@
            && current.contract_digest@ == recorded.contract_digest@
            && current.source_snapshot_digest@ == recorded.source_snapshot_digest@
            && current.declaration_policy_digest@ == recorded.declaration_policy_digest@
    }

    fn publication_requires_current_unambiguous_nonempty_evidence(
        current: &ProbeOutcomeBinding, recorded: &ProbeOutcomeBinding,
        observed: &[ProbeOutcomeEvidence], updated: &[ProbeOutcomeEvidence], remaining: &[ProbeOutcomeEvidence],
    ) -> (published: bool)
        ensures
            published <==> exact_binding(current, recorded)
                && valid_identifier_spec(current.repository_id) && valid_identifier_spec(current.work_item_id)
                && (observed@.len() > 0 || updated@.len() > 0 || remaining@.len() > 0)
                && (forall |i: int| 0 <= i < observed@.len() ==> valid_identifier_spec(observed@[i].probe_id) && valid_reference_spec(observed@[i].evidence_ref))
                && (forall |i: int, j: int| 0 <= j < i < observed@.len() ==> observed@[i].probe_id@ != observed@[j].probe_id@)
                && (forall |i: int| 0 <= i < updated@.len() ==> valid_identifier_spec(updated@[i].probe_id) && valid_reference_spec(updated@[i].evidence_ref))
                && (forall |i: int, j: int| 0 <= j < i < updated@.len() ==> updated@[i].probe_id@ != updated@[j].probe_id@)
                && (forall |i: int| 0 <= i < remaining@.len() ==> valid_identifier_spec(remaining@[i].probe_id) && valid_reference_spec(remaining@[i].evidence_ref))
                && (forall |i: int, j: int| 0 <= j < i < remaining@.len() ==> remaining@[i].probe_id@ != remaining@[j].probe_id@)
                && !(exists |i: int, j: int| 0 <= i < updated@.len() && 0 <= j < remaining@.len()
                    && updated@[i].probe_id@ == remaining@[j].probe_id@
                    && (updated@[i].evidence_ref@ == remaining@[j].evidence_ref@
                        || updated@[i].evidence_digest@ == remaining@[j].evidence_digest@)),
    {
        let bound = probe_outcome_binding_matches!(current, recorded, digest_equal);
        let valid_subject = probe_subject_valid!(current, valid_identifier_text);
        if !bound || !valid_subject {
            return false;
        }
        if !valid_evidence_list(observed) || !valid_evidence_list(updated) || !valid_evidence_list(remaining) {
            return false;
        }
        let conflicts = shared_probe_update_conflict(updated, remaining);
        let evidence = observed.len() != 0 || updated.len() != 0 || remaining.len() != 0;
        may_publish_probe_outcome!(bound, valid_subject, evidence, conflicts)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_or_conflicting_evidence_can_be_published() {
        let current = ProbeOutcomeBinding { repository_id: "repo", work_item_id: "WI", contract_digest: "contract",
            source_snapshot_digest: "source", declaration_policy_digest: "policy" };
        let stale_binding = ProbeOutcomeBinding { repository_id: "repo", work_item_id: "WI", contract_digest: "contract",
            source_snapshot_digest: "stale", declaration_policy_digest: "policy" };
        let updated = [ProbeOutcomeEvidence { probe_id: "probe", evidence_ref: "safe/ref", evidence_digest: "digest-a" }];
        let remaining = [ProbeOutcomeEvidence { probe_id: "probe", evidence_ref: "safe/ref", evidence_digest: "digest-b" }];
        let stale = publication_requires_current_unambiguous_nonempty_evidence(
            &current, &stale_binding, &[], &updated, &[]);
        let conflicting = publication_requires_current_unambiguous_nonempty_evidence(
            &current, &current, &[], &updated, &remaining);
        proof { assert(stale || conflicting); }
    }
}

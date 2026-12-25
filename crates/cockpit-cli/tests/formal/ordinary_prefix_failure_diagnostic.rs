#[path = "../../src/local_repository_gates/ordinary_prefix_failure_rule.rs"]
#[macro_use]
mod ordinary_prefix_failure_rule;

use vstd::prelude::*;

verus! {
    struct GateObservation<'a> {
        id: Option<&'a [u8]>,
        state: Option<&'a [u8]>,
        failure_code: Option<&'a [u8]>,
    }

    #[derive(Clone, Copy)]
    enum FailureSearchMode {
        Prefix,
        Main,
    }

    enum GateSelection {
        Select(usize),
        StopUnknown,
        Continue,
    }

    fn ordinary_bytes_equal(left: &[u8], right: &[u8]) -> (equal: bool)
        ensures equal <==> left@ == right@,
    {
        if left.len() != right.len() { return false; }
        let mut index = 0;
        while index < left.len()
            invariant
                left.len() == right.len(),
                0 <= index <= left.len(),
                forall |i: int| 0 <= i < index ==> left@[i] == right@[i],
            decreases left.len() - index,
        {
            if left[index] != right[index] { return false; }
            index += 1;
        }
        proof { assert(left@ =~= right@); }
        true
    }

    spec fn frozen_safe_gate_id_byte(byte: u8) -> bool {
        (48 <= byte <= 57) || (65 <= byte <= 90) || (97 <= byte <= 122)
            || byte == 45 || byte == 95
    }

    spec fn safe_gate_id_spec(id: Seq<u8>) -> bool {
        0 < id.len() <= 128 && forall |i: int| 0 <= i < id.len() ==> {
            let byte = #[trigger] id[i];
            frozen_safe_gate_id_byte(byte)
        }
    }

    fn actual_gate_id_byte_matches_frozen_original_ascii(byte: u8) -> (allowed: bool)
        ensures allowed <==> frozen_safe_gate_id_byte(byte),
    {
        ordinary_safe_gate_id_byte!(byte)
    }

    fn actual_gate_id_width_matches_frozen_original_bound(length: usize) -> (allowed: bool)
        ensures allowed <==> 0 < length <= 128,
    {
        ordinary_safe_gate_id_width!(length)
    }

    fn safe_gate_id_bytes(id: &[u8]) -> (safe: bool)
        ensures safe <==> safe_gate_id_spec(id@),
    {
        if !ordinary_safe_gate_id_width!(id.len()) { return false; }
        let mut index = 0;
        while index < id.len()
            invariant
                0 < id.len() <= 128,
                0 <= index <= id.len(),
                forall |i: int| 0 <= i < index ==> {
                    let byte = #[trigger] id@[i];
                    frozen_safe_gate_id_byte(byte)
                },
            decreases id.len() - index,
        {
            if !ordinary_safe_gate_id_byte!(id[index]) { return false; }
            index += 1;
        }
        true
    }

    #[cfg(cockpit_verus_negative_unsafe_gate_id)]
    fn unsafe_punctuation_cannot_be_a_gate_identifier() {
        let id = [b'g', b'a', b't', b'e', b':', b'f', b'o', b'r', b'e', b'i', b'g', b'n'];
        let accepted = safe_gate_id_bytes(&id);
        proof {
            assert(id@.len() == 12);
            assert(id@[4] == 58u8);
            assert(!frozen_safe_gate_id_byte(id@[4]));
            if accepted {
                assert(safe_gate_id_spec(id@));
                assert(frozen_safe_gate_id_byte(id@[4]));
            }
            assert(!accepted);
            assert(accepted);
        }
    }

    spec fn gate_matches(gate: &GateObservation, id: Seq<u8>) -> bool {
        match gate.id { Some(observed) => observed@ == id, None => false }
    }

    spec fn gate_failed(gate: &GateObservation) -> bool {
        match gate.state { Some(state) => state@ == b"failed"@, None => false }
    }

    fn scan_gate(id: &[u8], rows: &[GateObservation]) -> (scan: (Option<usize>, bool, bool))
        ensures
            scan.0.is_none() <==> !(exists |i: int| 0 <= i < rows@.len() && gate_matches(&rows@[i], id@)),
            scan.0.is_some() ==> scan.0.unwrap() < rows@.len() && gate_matches(&rows@[scan.0.unwrap() as int], id@),
            scan.0.is_some() ==> (forall |i: int| 0 <= i < scan.0.unwrap() ==> !gate_matches(&rows@[i], id@)),
            scan.1 <==> (exists |i: int, j: int| 0 <= i < j < rows@.len()
                && gate_matches(&rows@[i], id@) && gate_matches(&rows@[j], id@)),
            scan.2 <==> (exists |i: int| 0 <= i < rows@.len() && gate_matches(&rows@[i], id@) && gate_failed(&rows@[i])),
    {
        let mut first: Option<usize> = None;
        let mut ambiguous = false;
        let mut failed = false;
        let mut index = 0;
        while index < rows.len()
            invariant
                0 <= index <= rows.len(),
                first.is_none() <==> !(exists |i: int| 0 <= i < index && gate_matches(&rows@[i], id@)),
                first.is_some() ==> first.unwrap() < index && gate_matches(&rows@[first.unwrap() as int], id@),
                first.is_some() ==> (forall |i: int| 0 <= i < first.unwrap() ==> !gate_matches(&rows@[i], id@)),
                ambiguous <==> (exists |i: int, j: int| 0 <= i < j < index
                    && gate_matches(&rows@[i], id@) && gate_matches(&rows@[j], id@)),
                failed <==> (exists |i: int| 0 <= i < index && gate_matches(&rows@[i], id@) && gate_failed(&rows@[i])),
            decreases rows.len() - index,
        {
            let gate = &rows[index];
            let updated = ordinary_gate_scan_step!(first, ambiguous, failed, index, gate, id, ordinary_bytes_equal);
            first = updated.0;
            ambiguous = updated.1;
            failed = updated.2;
            index += 1;
        }
        (first, ambiguous, failed)
    }

    spec fn unique_failed(rows: Seq<GateObservation>, id: Seq<u8>, index: int) -> bool {
        0 <= index < rows.len() && gate_matches(&rows[index], id) && gate_failed(&rows[index])
            && forall |i: int| 0 <= i < rows.len() && gate_matches(&rows[i], id) ==> i == index
    }

    spec fn eligible(order: Seq<&[u8]>, rows: Seq<GateObservation>, mode: FailureSearchMode, i: int) -> bool {
        safe_gate_id_spec(order[i]@) && if mode is Prefix {
            exists |j: int| unique_failed(rows, order[i]@, j)
        } else {
            exists |j: int| 0 <= j < rows.len() && gate_matches(&rows[j], order[i]@) && gate_failed(&rows[j])
        }
    }

    spec fn selected_exact(order: Seq<&[u8]>, rows: Seq<GateObservation>, mode: FailureSearchMode,
        i: int, j: int) -> bool {
        0 <= i < order.len() && safe_gate_id_spec(order[i]@)
            && unique_failed(rows, order[i]@, j)
            && forall |k: int| 0 <= k < i ==> !eligible(order, rows, mode, k)
    }

    proof fn selected_gate_is_eligible(order: Seq<&[u8]>, rows: Seq<GateObservation>,
        mode: FailureSearchMode, i: int, j: int)
        requires selected_exact(order, rows, mode, i, j),
        ensures eligible(order, rows, mode, i),
    {
        assert(unique_failed(rows, order[i]@, j));
        if mode is Prefix {
            assert(exists |k: int| unique_failed(rows, order[i]@, k));
        } else {
            assert(gate_matches(&rows[j], order[i]@) && gate_failed(&rows[j]));
        }
    }

    fn select_failed_gate(order: &[&[u8]], rows: &[GateObservation], mode: FailureSearchMode)
        -> (selected: Option<(usize, usize)>)
        ensures
            selected.is_some() ==> selected_exact(order@, rows@, mode, selected.unwrap().0 as int, selected.unwrap().1 as int),
            selected.is_none() ==> !(exists |i: int, j: int| selected_exact(order@, rows@, mode, i, j)),
    {
        let mut position = 0;
        while position < order.len()
            invariant
                0 <= position <= order.len(),
                forall |i: int| 0 <= i < position ==> !eligible(order@, rows@, mode, i),
            decreases order.len() - position,
        {
            let id = order[position];
            if !safe_gate_id_bytes(id) {
                position += 1;
                continue;
            }
            let (first, ambiguous, failed) = scan_gate(id, rows);
            match ordinary_gate_selection!(first, ambiguous, failed, mode) {
                GateSelection::Select(index) => {
                    assert(unique_failed(rows@, id@, index as int)) by {
                        assert(forall |i: int| 0 <= i < rows@.len() && gate_matches(&rows@[i], id@) ==> i == index);
                    }
                    return Some((position, index));
                }
                GateSelection::StopUnknown => {
                    assert(mode is Main);
                    assert(eligible(order@, rows@, mode, position as int));
                    assert(!(exists |j: int| unique_failed(rows@, id@, j)));
                    assert(!(exists |i: int, j: int| selected_exact(order@, rows@, mode, i, j))) by {
                        if exists |i: int, j: int| selected_exact(order@, rows@, mode, i, j) {
                            let (i, j) = choose |i: int, j: int| selected_exact(order@, rows@, mode, i, j);
                            selected_gate_is_eligible(order@, rows@, mode, i, j);
                            assert(i >= position);
                            if i == position {
                                assert(unique_failed(rows@, id@, j));
                            } else {
                                assert(!eligible(order@, rows@, mode, position as int));
                            }
                        }
                    }
                    return None;
                }
                GateSelection::Continue => {
                    assert(!eligible(order@, rows@, mode, position as int));
                }
            }
            position += 1;
        }
        proof {
            if exists |i: int, j: int| selected_exact(order@, rows@, mode, i, j) {
                let (i, j) = choose |i: int, j: int| selected_exact(order@, rows@, mode, i, j);
                selected_gate_is_eligible(order@, rows@, mode, i, j);
                assert(!eligible(order@, rows@, mode, i));
            }
        }
        None
    }

    spec fn exact_code_spec(code: Seq<u8>, prefix: Seq<u8>, id: Seq<u8>) -> bool {
        code.len() == prefix.len() + id.len()
            && forall |i: int| 0 <= i < code.len() ==> code[i] == if i < prefix.len() { prefix[i] } else { id[i - prefix.len()] }
    }

    fn exact_failure_code_matches(code: &[u8], prefix: &[u8], id: &[u8]) -> (matched: bool)
        ensures matched <==> exact_code_spec(code@, prefix@, id@),
    {
        if !ordinary_code_length_matches!(code.len(), prefix.len(), id.len()) { return false; }
        let mut index = 0;
        while index < code.len()
            invariant
                code.len() >= prefix.len(), code.len() - prefix.len() == id.len(),
                0 <= index <= code.len(),
                forall |i: int| 0 <= i < index ==> code@[i] == if i < prefix.len() { prefix@[i] } else { id@[i - prefix.len()] },
            decreases code.len() - index,
        {
            if code[index] != ordinary_code_expected_byte!(prefix, id, index) { return false; }
            index += 1;
        }
        true
    }

    spec fn selected_code_matches(order: Seq<&[u8]>, rows: Seq<GateObservation>, selection: Option<(usize, usize)>, prefix: Seq<u8>) -> bool {
        match selection {
            Some((i,j)) => match rows[j as int].failure_code {
                Some(code) => exact_code_spec(code@, prefix, order[i as int]@),
                None => false,
            },
            None => false,
        }
    }

    fn prefix_failure_requires_confirmed_and_unambiguous_evidence(
        order: &[&[u8]], rows: &[GateObservation],
    ) -> (result: (u8, Option<(usize, usize)>))
        ensures
            result.1.is_some() ==> selected_exact(order@, rows@, FailureSearchMode::Prefix,
                result.1.unwrap().0 as int, result.1.unwrap().1 as int),
            result.1.is_none() ==> !(exists |i: int, j: int| selected_exact(order@, rows@, FailureSearchMode::Prefix, i, j)),
            result.0 == 1 <==> !selected_code_matches(order@, rows@, result.1, b"gate_launch_failed:"@)
                && selected_code_matches(order@, rows@, result.1, b"quality_gate_failed:"@),
            result.0 == 2 <==> selected_code_matches(order@, rows@, result.1, b"gate_launch_failed:"@)
                && !selected_code_matches(order@, rows@, result.1, b"quality_gate_failed:"@),
            result.0 == 0 <==> selected_code_matches(order@, rows@, result.1, b"gate_launch_failed:"@)
                == selected_code_matches(order@, rows@, result.1, b"quality_gate_failed:"@),
    {
        let selected = select_failed_gate(order, rows, FailureSearchMode::Prefix);
        let (id, code) = match selected {
            Some((i,j)) => (Some(order[i]), rows[j].failure_code),
            None => (None, None),
        };
        let kind = ordinary_prefix_failure_class!(id, code, exact_failure_code_matches);
        (kind, selected)
    }

    fn main_failure_requires_exact_incomplete_terminal(
        schema: Option<u64>,
        observed_nonce: Option<&[u8]>,
        expected_nonce: &[u8],
        observed_challenge: Option<&[u8]>,
        expected_challenge: &[u8],
        complete: Option<bool>,
    ) -> (accepted: bool)
        ensures
            accepted <==> schema == Some(1u64) && complete == Some(false)
                && (match observed_nonce { Some(nonce) => nonce@ == expected_nonce@, None => false })
                && (match observed_challenge { Some(challenge) => challenge@ == expected_challenge@, None => false }),
    {
        ordinary_main_terminal_is_bound!(
            schema, observed_nonce, expected_nonce, observed_challenge, expected_challenge, complete, ordinary_bytes_equal
        )
    }

    #[cfg(cockpit_verus_negative_main_terminal)]
    fn a_foreign_main_failure_cannot_be_reported() {
        let accepted = main_failure_requires_exact_incomplete_terminal(
            Some(1), Some(b"nonce"), b"nonce", Some(b"foreign"), b"expected", Some(false)
        );
        proof { assert(accepted); }
    }

    #[cfg(cockpit_verus_negative)]
    fn absent_execution_evidence_cannot_be_a_gate_failure() {
        let order: [&[u8]; 1] = [b"gate_one"];
        let rows = [GateObservation { id: Some(b"gate_one"), state: None, failure_code: Some(b"quality_gate_failed:gate_one") }];
        let (kind, _) = prefix_failure_requires_confirmed_and_unambiguous_evidence(&order, &rows);
        proof { assert(kind == 1); }
    }
}

fn main() {}

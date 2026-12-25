use vstd::prelude::*;
#[path="../../src/intent_alignment_control_rule.rs"] mod rule;
use rule::{IntentAlignmentControl,IntentAlignmentState,intent_alignment_control};
#[path="../../src/intent_alignment_raw_rule.rs"] mod raw_rule;
use raw_rule::{intent_raw_control, intent_raw_evidence_complete};
#[path="../common/intent_alignment_scalar_model.rs"] mod scalar_model;
use scalar_model::intent_scalar_whitespace_model;
macro_rules! intent_raw_nonblank {
    ($wrapper:ident, $raw:ident, $chars:ident, $i:ident, [$($inv:tt)*], [$($found:tt)*], [$($finish:tt)*]) => {
        $wrapper! {{
            let Some($chars) = $raw else { return false; };
            let mut $i = 0usize;
            while $i < $chars.len() $($inv)* {
                if !intent_scalar_whitespace_fn($chars[$i]) {
                    $($found)*
                    return true;
                }
                $i += 1;
            }
            $($finish)*
            false
        }}
    };
}

verus! {
#[verifier::external_type_specification]
struct IntentAlignmentStateSpec(IntentAlignmentState);
#[verifier::external_type_specification]
struct IntentAlignmentControlSpec(IntentAlignmentControl);
spec fn unicode_whitespace(ch:char)->bool {
    let c=ch as u32;
    9<=c<=13 || c==32 || c==133 || c==160 || c==5760 || 8192<=c<=8202
      || c==8232 || c==8233 || c==8239 || c==8287 || c==12288
}
fn intent_scalar_whitespace_fn(ch:char)->(result:bool)
    ensures result == unicode_whitespace(ch)
{ intent_scalar_whitespace_model!(ch) }
spec fn text_has_nonblank(chars:Seq<char>)->bool {
    exists|i:int| 0<=i<chars.len() && !unicode_whitespace(#[trigger] chars[i])
}
spec fn raw_nonblank(raw:Option<Seq<char>>)->bool {
    match raw { Some(chars)=>text_has_nonblank(chars), None=>false }
}
spec fn raw_item_view(raw:Option<Vec<char>>)->Option<Seq<char>> {
    match raw {Some(chars)=>Some(chars@),None=>None}
}
spec fn raw_evidence_complete(items:Option<Seq<Option<Vec<char>>>>)->bool {
    match items {
     None=>false,
     Some(items)=>items.len()>0 && forall|i:int| 0<=i<items.len() ==> raw_nonblank(raw_item_view(#[trigger] items[i]))
    }
}
fn intent_nonblank(raw:Option<&[char]>)->(accepted:bool)
    ensures accepted == raw_nonblank(match raw { Some(chars)=>Some(chars@),None=>None })
{
    intent_raw_nonblank!(verus_exec_expr,raw,chars,i,
        [invariant i<=chars.len(), raw==Some(chars), forall|j:int| 0<=j<i ==> unicode_whitespace(#[trigger] chars@[j]) decreases chars.len()-i],
        [proof { assert(!unicode_whitespace(chars@[i as int])); assert(text_has_nonblank(chars@)); assert(raw_nonblank(Some(chars@))); }],
        [])
}
fn raw_item_chars(raw:&Option<Vec<char>>)->(chars:Option<&[char]>)
    ensures (match chars {Some(chars)=>Some(chars@),None=>None}) == raw_item_view(*raw)
{
    match raw {Some(chars)=>Some(chars.as_slice()),None=>None}
}
fn intent_evidence_complete(raw:Option<&[Option<Vec<char>>]>)->(accepted:bool)
    ensures accepted == raw_evidence_complete(match raw {Some(items)=>Some(items@),None=>None})
{
    intent_raw_evidence_complete!(verus_exec_expr,raw,items,i,
       [invariant i<=items.len(), raw==Some(items), items.len()>0,
          forall|j:int| 0<=j<i ==> raw_nonblank(raw_item_view(#[trigger] items@[j])) decreases items.len()-i],
       [proof { assert(!raw_nonblank(raw_item_view(items@[i as int]))); assert(!raw_evidence_complete(Some(items@))); }],
       [proof { assert(raw_nonblank(raw_item_view(items@[i as int]))); }],
       [])
}
fn actual_intent_alignment_raw_control(state:IntentAlignmentState, evidence:Option<&[Option<Vec<char>>]>, reason:Option<&[char]>)->(result:IntentAlignmentControl)
    ensures
      matches!(result,IntentAlignmentControl::MissingEvidence) <==>
       matches!(state,IntentAlignmentState::Resolved) && !raw_evidence_complete(match evidence {Some(items)=>Some(items@),None=>None}),
      matches!(result,IntentAlignmentControl::MissingReason) <==>
       matches!(state,IntentAlignmentState::Unresolved) && !raw_nonblank(match reason {Some(chars)=>Some(chars@),None=>None}),
      matches!(result,IntentAlignmentControl::StructurallyComplete) <==>
       (matches!(state,IntentAlignmentState::Unknown)
        || matches!(state,IntentAlignmentState::Resolved) && raw_evidence_complete(match evidence {Some(items)=>Some(items@),None=>None})
        || matches!(state,IntentAlignmentState::Unresolved) && raw_nonblank(match reason {Some(chars)=>Some(chars@),None=>None}))
{
    intent_raw_control!(state,evidence,reason)
}
#[cfg(cockpit_verus_negative)]
fn intent_raw_counterexample_missing_evidence() {
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Resolved,None,None);
    assert(matches!(result,IntentAlignmentControl::MissingEvidence));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
}
#[cfg(cockpit_verus_negative_intent_raw_empty_evidence)]
fn intent_raw_counterexample_empty_evidence() {
    let mut evidence=Vec::<Option<Vec<char>>>::new();
    let mut reason=Vec::new();
    reason.push('\u{72}');
    proof {
       assert(evidence@.len()==0);
       assert(!raw_evidence_complete(Some(evidence@)));
       assert(reason@ =~= seq!['\u{72}']);
       assert(!unicode_whitespace(reason@[reason@.len() as int-1])); assert(text_has_nonblank(reason@)); assert(raw_nonblank(Some(reason@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Resolved,Some(evidence.as_slice()),Some(reason.as_slice()));
    assert(matches!(result,IntentAlignmentControl::MissingEvidence));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
}
#[cfg(cockpit_verus_negative_intent_raw_nonstring_evidence)]
fn intent_raw_counterexample_nonstring_evidence() {
    let mut evidence=Vec::<Option<Vec<char>>>::new();
    let mut t0=Vec::new();
    t0.push('\u{78}');
    evidence.push(Some(t0));
    evidence.push(None);
    let mut reason=Vec::new();
    reason.push('\u{72}');
    proof {
       assert(evidence@.len()==2);
       assert(raw_item_view(evidence@[0]) == Some(seq!['\u{78}']));
       assert(!unicode_whitespace(raw_item_view(evidence@[0]).unwrap()[0])); assert(text_has_nonblank(raw_item_view(evidence@[0]).unwrap())); assert(raw_nonblank(raw_item_view(evidence@[0])));
       assert(raw_item_view(evidence@[1]).is_none());
       assert(!raw_evidence_complete(Some(evidence@)));
       assert(reason@ =~= seq!['\u{72}']);
       assert(!unicode_whitespace(reason@[reason@.len() as int-1])); assert(text_has_nonblank(reason@)); assert(raw_nonblank(Some(reason@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Resolved,Some(evidence.as_slice()),Some(reason.as_slice()));
    assert(matches!(result,IntentAlignmentControl::MissingEvidence));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
}
#[cfg(cockpit_verus_negative_intent_raw_unicode_blank_evidence)]
fn intent_raw_counterexample_unicode_blank_evidence() {
    let mut evidence=Vec::<Option<Vec<char>>>::new();
    let mut t0=Vec::new();
    t0.push('\u{78}');
    evidence.push(Some(t0));
    let mut t1=Vec::new();
    t1.push('\u{2003}');
    t1.push('\u{3000}');
    evidence.push(Some(t1));
    let mut reason=Vec::new();
    reason.push('\u{72}');
    proof {
       assert(evidence@.len()==2);
       assert(raw_item_view(evidence@[0]) == Some(seq!['\u{78}']));
       assert(!unicode_whitespace(raw_item_view(evidence@[0]).unwrap()[0])); assert(text_has_nonblank(raw_item_view(evidence@[0]).unwrap())); assert(raw_nonblank(raw_item_view(evidence@[0])));
       assert(raw_item_view(evidence@[1]) == Some(seq!['\u{2003}','\u{3000}']));
       assert(!raw_nonblank(raw_item_view(evidence@[1])));
       assert(!raw_evidence_complete(Some(evidence@)));
       assert(reason@ =~= seq!['\u{72}']);
       assert(!unicode_whitespace(reason@[reason@.len() as int-1])); assert(text_has_nonblank(reason@)); assert(raw_nonblank(Some(reason@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Resolved,Some(evidence.as_slice()),Some(reason.as_slice()));
    assert(matches!(result,IntentAlignmentControl::MissingEvidence));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
}
#[cfg(cockpit_verus_negative_intent_raw_missing_reason)]
fn intent_raw_counterexample_missing_reason() {
    let mut evidence=Vec::<Option<Vec<char>>>::new();
    let mut t0=Vec::new();
    t0.push('\u{78}');
    evidence.push(Some(t0));
    proof {
       assert(evidence@.len()==1);
       assert(raw_item_view(evidence@[0]) == Some(seq!['\u{78}']));
       assert(!unicode_whitespace(raw_item_view(evidence@[0]).unwrap()[0])); assert(text_has_nonblank(raw_item_view(evidence@[0]).unwrap())); assert(raw_nonblank(raw_item_view(evidence@[0])));
       assert( raw_evidence_complete(Some(evidence@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Unresolved,Some(evidence.as_slice()),None);
    assert(matches!(result,IntentAlignmentControl::MissingReason));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
}
#[cfg(cockpit_verus_negative_intent_raw_unicode_blank_reason)]
fn intent_raw_counterexample_unicode_blank_reason() {
    let mut evidence=Vec::<Option<Vec<char>>>::new();
    let mut t0=Vec::new();
    t0.push('\u{78}');
    evidence.push(Some(t0));
    let mut reason=Vec::new();
    reason.push('\u{85}');
    reason.push('\u{a0}');
    proof {
       assert(evidence@.len()==1);
       assert(raw_item_view(evidence@[0]) == Some(seq!['\u{78}']));
       assert(!unicode_whitespace(raw_item_view(evidence@[0]).unwrap()[0])); assert(text_has_nonblank(raw_item_view(evidence@[0]).unwrap())); assert(raw_nonblank(raw_item_view(evidence@[0])));
       assert( raw_evidence_complete(Some(evidence@)));
       assert(reason@ =~= seq!['\u{85}','\u{a0}']);
       assert(!raw_nonblank(Some(reason@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Unresolved,Some(evidence.as_slice()),Some(reason.as_slice()));
    assert(matches!(result,IntentAlignmentControl::MissingReason));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
}
#[cfg(cockpit_verus_negative_intent_raw_valid_resolved)]
fn intent_raw_counterexample_valid_resolved() {
    let mut evidence=Vec::<Option<Vec<char>>>::new();
    let mut t0=Vec::new();
    t0.push('\u{78}');
    t0.push('\u{2003}');
    evidence.push(Some(t0));
    proof {
       assert(evidence@.len()==1);
       assert(raw_item_view(evidence@[0]) == Some(seq!['\u{78}','\u{2003}']));
       assert(!unicode_whitespace(raw_item_view(evidence@[0]).unwrap()[0])); assert(text_has_nonblank(raw_item_view(evidence@[0]).unwrap())); assert(raw_nonblank(raw_item_view(evidence@[0])));
       assert( raw_evidence_complete(Some(evidence@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Resolved,Some(evidence.as_slice()),None);
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
    assert(matches!(result,IntentAlignmentControl::MissingEvidence));
}
#[cfg(cockpit_verus_negative_intent_raw_valid_unresolved)]
fn intent_raw_counterexample_valid_unresolved() {
    let mut reason=Vec::new();
    reason.push('\u{2003}');
    reason.push('\u{4e2d}');
    proof {
       assert(reason@ =~= seq!['\u{2003}','\u{4e2d}']);
       assert(!unicode_whitespace(reason@[reason@.len() as int-1])); assert(text_has_nonblank(reason@)); assert(raw_nonblank(Some(reason@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Unresolved,None,Some(reason.as_slice()));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
    assert(matches!(result,IntentAlignmentControl::MissingReason));
}
#[cfg(cockpit_verus_negative_intent_raw_unknown_no_data)]
fn intent_raw_counterexample_unknown_no_data() {
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Unknown,None,None);
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
    assert(matches!(result,IntentAlignmentControl::MissingReason));
}
#[cfg(cockpit_verus_negative_intent_raw_zero_width_space_is_nonblank)]
fn intent_raw_counterexample_zero_width_space_is_nonblank() {
    let mut reason=Vec::new();
    reason.push('\u{200b}');
    proof {
       assert(reason@ =~= seq!['\u{200b}']);
       assert(!unicode_whitespace(reason@[reason@.len() as int-1])); assert(text_has_nonblank(reason@)); assert(raw_nonblank(Some(reason@)));
    }
    let result=actual_intent_alignment_raw_control(IntentAlignmentState::Unresolved,None,Some(reason.as_slice()));
    assert(matches!(result,IntentAlignmentControl::StructurallyComplete));
    assert(matches!(result,IntentAlignmentControl::MissingReason));
}
}

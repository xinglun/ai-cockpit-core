use vstd::prelude::*;

#[allow(unused_macros)]
#[path = "../../src/composition/protective_predecessor_rule.rs"]
mod rule;

use rule::{deferred_cleanup_attempt, keep_protective_predecessor, no_worktree_refusal, refusal_reason_allowed, composite_key_after, composite_key_replaces};

#[allow(unused_macros, unused_imports)]
#[path = "../../src/composition_outcome_rule.rs"]
mod outcome_rule;
use outcome_rule::{composition_ascii_prefix, required_checks_empty_reason_bytes, invalid_composition_command_graph_reason_bytes, unbound_runtime_environment_override_reason_bytes, precondition_failed_reason_bytes, unsafe_deferred_cleanup_retry_reason_bytes};

verus! {
    fn refusal_cannot_displace_retained_cleanup(
        latest_is_no_worktree_refusal: bool,
        preceding_effect_retains_cleanup: bool,
    ) -> (keep: bool)
        ensures
            latest_is_no_worktree_refusal && preceding_effect_retains_cleanup ==> keep,
            !latest_is_no_worktree_refusal || !preceding_effect_retains_cleanup ==> !keep,
    {
        keep_protective_predecessor!(latest_is_no_worktree_refusal, preceding_effect_retains_cleanup)
    }

    enum CompositionCleanupDisposition {
        Cleaned,
        Deferred,
        Retained,
        Failed,
        Unknown,
    }

    fn later_refusal_preserves_deferred_or_legacy_cleanup(
        latest_is_refusal: bool, previous_exists: bool,
        disposition: CompositionCleanupDisposition, failure: Option<&str>,
    ) -> (keep: bool)
        ensures keep <==> latest_is_refusal && previous_exists
            && ((disposition is Deferred) || match failure { Some(reason) => reason@ == "composition_cleanup_deferred"@, None => false }),
    {
        keep_protective_predecessor!(
            latest_is_refusal,
            previous_exists && deferred_cleanup_attempt!(disposition, failure, "composition_cleanup_deferred")
        )
    }

    enum CompositionExecutionOutcome {
        Unknown,
        Passed,
        Failed,
    }

    struct Cleanup {
        attempted: bool,
        removed: bool,
        error: Option<&'static str>,
    }

    spec fn ascii_prefix_spec(value: Seq<u8>, prefix: Seq<u8>) -> bool {
        value.len() >= prefix.len()
            && (forall |i: int| 0 <= i < prefix.len() ==> #[trigger] value[i] == prefix[i])
    }

    spec fn refusal_reason_spec(reason: Option<&[u8]>) -> bool {
        match reason {
            Some(reason) => (reason@.len() == b"required_checks_empty"@.len() && ascii_prefix_spec(reason@, b"required_checks_empty"@))
                    || (reason@.len() == b"invalid_composition_command_graph"@.len() && ascii_prefix_spec(reason@, b"invalid_composition_command_graph"@))
                    || (reason@.len() == b"unbound_runtime_environment_override"@.len() && ascii_prefix_spec(reason@, b"unbound_runtime_environment_override"@))
                    || (ascii_prefix_spec(reason@, b"precondition_failed:"@))
                    || (ascii_prefix_spec(reason@, b"unsafe_deferred_cleanup_retry:"@)),
            None => false,
        }
    }

    fn required_checks_empty_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> reason@.len() == b"required_checks_empty"@.len() && ascii_prefix_spec(reason@, b"required_checks_empty"@),
    {
        required_checks_empty_reason_bytes!(reason)
    }

    fn invalid_composition_command_graph_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> reason@.len() == b"invalid_composition_command_graph"@.len() && ascii_prefix_spec(reason@, b"invalid_composition_command_graph"@),
    {
        invalid_composition_command_graph_reason_bytes!(reason)
    }

    fn unbound_runtime_environment_override_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> reason@.len() == b"unbound_runtime_environment_override"@.len() && ascii_prefix_spec(reason@, b"unbound_runtime_environment_override"@),
    {
        unbound_runtime_environment_override_reason_bytes!(reason)
    }

    fn precondition_failed_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> ascii_prefix_spec(reason@, b"precondition_failed:"@),
    {
        precondition_failed_reason_bytes!(reason)
    }

    fn unsafe_deferred_cleanup_retry_reason(reason: &[u8]) -> (allowed: bool)
        ensures allowed <==> ascii_prefix_spec(reason@, b"unsafe_deferred_cleanup_retry:"@),
    {
        unsafe_deferred_cleanup_retry_reason_bytes!(reason)
    }
    fn raw_refusal_reason_whitelist(reason: Option<&[u8]>) -> (allowed: bool)
        ensures allowed <==> refusal_reason_spec(reason),
    {
        refusal_reason_allowed!(reason)
    }

    fn raw_no_worktree_refusal_requires_exact_empty_effect_and_reason(
        schema: u32, expected_schema: u32, outcome: CompositionExecutionOutcome,
        evidence_complete: bool, passed: bool, worktree_len: usize,
        conflicts_len: usize, records_len: usize, spawned: usize,
        active_node: Option<&str>, active_group: Option<u32>, active_identity: Option<u64>,
        owner_signal: Option<i32>, termination_unknown: bool,
        disposition: CompositionCleanupDisposition, cleanup: Option<Cleanup>, reason: Option<&[u8]>,
    ) -> (allowed: bool)
        ensures allowed <==> schema == expected_schema && (outcome is Failed) && evidence_complete
            && !passed && worktree_len == 0 && conflicts_len == 0 && records_len == 0 && spawned == 0
            && active_node.is_none() && active_group.is_none() && active_identity.is_none() && owner_signal.is_none()
            && !termination_unknown && (disposition is Cleaned) && (match cleanup {
                Some(cleanup) => !cleanup.attempted && cleanup.removed && cleanup.error.is_none(),
                None => false,
            }) && refusal_reason_spec(reason),
    {
        no_worktree_refusal!(
            schema, expected_schema, outcome, evidence_complete, passed,
            worktree_len, conflicts_len, records_len, spawned, active_node, active_group,
            active_identity, owner_signal, termination_unknown, disposition, cleanup, reason
        )
    }

    fn exact_legacy_cleanup_reason_is_not_a_prefix() {
        let keep = later_refusal_preserves_deferred_or_legacy_cleanup(
            true, true, CompositionCleanupDisposition::Cleaned, Some("composition_cleanup_deferred"),
        );
        let changed = later_refusal_preserves_deferred_or_legacy_cleanup(
            true, true, CompositionCleanupDisposition::Cleaned, Some("composition_cleanup_deferref"),
        );
        proof { assert(keep); assert(!changed); }
    }

    #[cfg(cockpit_verus_negative_raw_refusal)]
    fn active_process_custody_cannot_be_disguised_as_no_worktree_refusal() {
        let allowed = raw_no_worktree_refusal_requires_exact_empty_effect_and_reason(
            1, 1, CompositionExecutionOutcome::Failed, true, false, 0, 0, 0, 0,
            None, Some(42), None, None, false, CompositionCleanupDisposition::Cleaned,
            Some(Cleanup { attempted: false, removed: true, error: None }),
            Some(b"required_checks_empty"),
        );
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative_deferred_disposition)]
    fn deferred_disposition_cannot_be_displaced_by_no_worktree_refusal() {
        let keep = later_refusal_preserves_deferred_or_legacy_cleanup(
            true, true, CompositionCleanupDisposition::Deferred, None,
        );
        proof { assert(!keep); }
    }

    #[cfg(cockpit_verus_negative)]
    fn refusal_can_displace_retained_cleanup() {
        let keep = refusal_cannot_displace_retained_cleanup(true, true);
        proof {
            assert(!keep);
        }
    }
    ghost struct Key { tick: u128, id: Seq<u8> }
    spec fn lex_after(a: Seq<u8>, b: Seq<u8>) -> bool {
        (a.len() > b.len() && forall|j:int| 0 <= j < b.len() ==> #[trigger] a[j] == b[j])
        || exists|i:int| 0 <= i < a.len() && i < b.len()
            && a[i] > b[i]
            && forall|j:int| 0 <= j < i ==> #[trigger] a[j] == b[j]
    }
    spec fn key_is_greater(a: Key, b: Key) -> bool {
        a.tick > b.tick || (a.tick == b.tick && lex_after(a.id, b.id))
    }
    spec fn key_tick(k: Key) -> u128 { k.tick }
    spec fn key_id(k: Key) -> Seq<u8> { k.id }
    spec fn id_equal(a: Seq<u8>, b: Seq<u8>) -> bool { a == b }

    proof fn lex_not_after_self(id: Seq<u8>)
        ensures !lex_after(id,id)
    {
        if lex_after(id,id) {
            assert(exists|i:int| 0 <= i < id.len() && i < id.len()
                && id[i] > id[i] && forall|j:int| 0 <= j < i ==> #[trigger] id[j]==id[j]);
            let i = choose|i:int| 0 <= i < id.len() && i < id.len()
                && id[i] > id[i] && forall|j:int| 0 <= j < i ==> #[trigger] id[j]==id[j];
            assert(id[i] > id[i]);
        }
    }

    proof fn exact_key_comparator(candidate:Key,current:Key)->(newer:bool)
        ensures newer <==> key_is_greater(candidate,current)
    {
        composite_key_after!(candidate.tick,candidate.id,current.tick,current.id,lex_after)
    }

    proof fn exact_optional_key_replaces(candidate:Key,current:Option<Key>,last_equal:bool)->(replace:bool)
        ensures replace <==> match current {
            None => true,
            Some(old) => key_is_greater(candidate,old) ||
                (last_equal && candidate.tick == old.tick && candidate.id == old.id),
        }
    {
        composite_key_replaces!(candidate,current,last_equal,key_tick,key_id,lex_after,id_equal)
    }

    proof fn equal_full_key_preserves_distinct_tie_modes(k:Key) {
        lex_not_after_self(k.id);
        let first=exact_optional_key_replaces(k,Some(k),false);
        let last=exact_optional_key_replaces(k,Some(k),true);
        assert(!first && last);
    }

    proof fn time_precedes_id_and_same_tick_compares_full_id() {
        let earlier=Key{tick:7,id:seq![9u8,9u8]};
        let later=Key{tick:8,id:seq![0u8]};
        let time=exact_key_comparator(later,earlier);
        let lower=Key{tick:8,id:seq![1u8,2u8,3u8]};
        let higher=Key{tick:8,id:seq![1u8,2u8,4u8]};
        assert(lower.id[0]==higher.id[0] && lower.id[1]==higher.id[1]);
        assert(higher.id[2]>lower.id[2]);
        assert forall|j:int| 0 <= j < 2 implies #[trigger] higher.id[j]==lower.id[j] by {
            assert(j==0 || j==1);
        }
        assert(exists|i:int| 0 <= i < higher.id.len() && i < lower.id.len()
            && higher.id[i] > lower.id[i]
            && forall|j:int| 0 <= j < i ==> #[trigger] higher.id[j]==lower.id[j]) by {
            assert(0 <= 2 < higher.id.len() && 2 < lower.id.len());
        }
        assert(lex_after(higher.id,lower.id));
        let same_tick=exact_key_comparator(higher,lower);
        assert(time && same_tick);
    }

    #[cfg(cockpit_verus_negative_first_equal)]
    proof fn first_equal_cannot_replace() {
        let k=Key{tick:7,id:seq![1u8]};
        lex_not_after_self(k.id);
        let replace=exact_optional_key_replaces(k,Some(k),false);
        assert(replace);
    }

    #[cfg(cockpit_verus_negative_last_equal)]
    proof fn last_equal_cannot_be_discarded() {
        let k=Key{tick:7,id:seq![1u8]};
        let replace=exact_optional_key_replaces(k,Some(k),true);
        assert(!replace);
    }

    spec fn digit(a:Seq<u8>, i:int) -> int { if 0<=i<a.len() { a[i] as int } else { -1 } }
    spec fn deciding(a:Seq<u8>,b:Seq<u8>,i:int)->bool {
        0<=i && i<a.len() && i<=b.len() && digit(a,i)>digit(b,i)
        && forall|j:int| 0<=j<i ==> #[trigger] digit(a,j)==digit(b,j)
    }
    proof fn lex_witness(a:Seq<u8>,b:Seq<u8>)->(i:int)
        requires lex_after(a,b),
        ensures deciding(a,b,i),
    {
        if a.len()>b.len() && (forall|j:int| 0<=j<b.len() ==> #[trigger] a[j]==b[j]) {
            let i=b.len() as int;
            assert forall|j:int| 0<=j<i implies #[trigger] digit(a,j)==digit(b,j) by {};
            i
        } else {
            let i=choose|i:int| 0<=i<a.len() && i<b.len() && a[i]>b[i]
                && forall|j:int| 0<=j<i ==> #[trigger] a[j]==b[j];
            assert forall|j:int| 0<=j<i implies #[trigger] digit(a,j)==digit(b,j) by {};
            i
        }
    }
    proof fn witness_lex(a:Seq<u8>,b:Seq<u8>,i:int)
        requires deciding(a,b,i),
        ensures lex_after(a,b),
    {
        assert forall|j:int| 0<=j<i implies #[trigger] a[j]==b[j] by {
            assert(digit(a,j)==digit(b,j));
        }
        if i<b.len() {
            assert(a[i]>b[i]);
            assert(exists|k:int| 0<=k<a.len() && k<b.len() && a[k]>b[k]
                && forall|j:int| 0<=j<k ==> #[trigger] a[j]==b[j]) by {}
        } else {
            assert(i==b.len());
        }
    }
    proof fn lexical_transitive(a:Seq<u8>,b:Seq<u8>,c:Seq<u8>)
        requires lex_after(a,b),lex_after(b,c),
        ensures lex_after(a,c),
    {
        let i=lex_witness(a,b);
        let j=lex_witness(b,c);
        let k=if i<j {i} else {j};
        assert forall|x:int| 0<=x<k implies #[trigger] digit(a,x)==digit(c,x) by {
            assert(digit(a,x)==digit(b,x));assert(digit(b,x)==digit(c,x));
        }
        if i<j {assert(digit(b,i)==digit(c,i));}
        else if j<i {assert(digit(a,j)==digit(b,j));}
        assert(digit(a,k)>digit(c,k));
        assert(k<a.len());
        if k>c.len() {
            assert(digit(a,c.len() as int)==digit(c,c.len() as int));
            assert(false);
        }
        witness_lex(a,c,k);
    }
    proof fn key_transitive(a:Key,b:Key,c:Key)
        requires key_is_greater(a,b),key_is_greater(b,c),
        ensures key_is_greater(a,c),
    {
        if a.tick==c.tick {
            assert(a.tick==b.tick);
            lexical_transitive(a.id,b.id,c.id);
        }
    }
    proof fn key_asymmetric(a:Key,b:Key)
        requires key_is_greater(a,b),
        ensures !key_is_greater(b,a),
    {
        if key_is_greater(b,a) {
            key_transitive(a,b,a);
            lex_not_after_self(a.id);
            assert(false);
        }
    }
    spec fn eq_key(a:Key,b:Key)->bool {a.tick==b.tick && a.id==b.id}
    spec fn maximum_index(keys:Seq<Key>,n:int,best:Option<int>,last_equal:bool)->bool {
        0<=n<=keys.len() &&
        match best {
            None=>n==0,
            Some(s)=>0<=s<n
                && (forall|j:int| 0<=j<n ==> !#[trigger] key_is_greater(keys[j],keys[s]))
                && (forall|j:int| 0<=j<n && #[trigger] eq_key(keys[j],keys[s]) ==> if last_equal {j<=s} else {s<=j}),
        }
    }
    proof fn ordered_fold_step(keys:Seq<Key>,n:int,best:Option<int>,last_equal:bool)->(next:Option<int>)
        requires maximum_index(keys,n,best,last_equal),n<keys.len(),
        ensures maximum_index(keys,n+1,next,last_equal),
    {
        let prev=match best {Some(s)=>Some(keys[s]),None=>None};
        let replace=exact_optional_key_replaces(keys[n],prev,last_equal);
        let next=if replace {Some(n)} else {best};
        if let Some(s)=best {
            if replace {
                assert(key_is_greater(keys[n],keys[s]) || (last_equal && eq_key(keys[n],keys[s])));
                if key_is_greater(keys[n],keys[s]) {
                    key_asymmetric(keys[n],keys[s]);
                    assert forall|j:int| 0<=j<n+1 implies !#[trigger] key_is_greater(keys[j],keys[n]) by {
                        if j==n {lex_not_after_self(keys[n].id);}
                        else if key_is_greater(keys[j],keys[n]) {
                            key_transitive(keys[j],keys[n],keys[s]);
                            assert(!key_is_greater(keys[j],keys[s]));
                        }
                    }
                    assert forall|j:int| 0<=j<n+1 && #[trigger] eq_key(keys[j],keys[n]) implies if last_equal {j<=n} else {n<=j} by {
                        if j<n {
                            assert(key_is_greater(keys[j],keys[s]));
                            assert(!key_is_greater(keys[j],keys[s]));
                        }
                    }
                } else {
                    assert(last_equal && eq_key(keys[n],keys[s]));
                    assert forall|j:int| 0<=j<n+1 implies !#[trigger] key_is_greater(keys[j],keys[n]) by {
                        if j==n {lex_not_after_self(keys[n].id);}
                        else {assert(!key_is_greater(keys[j],keys[s]));}
                    }
                }
            } else {
                assert(!key_is_greater(keys[n],keys[s]));
                assert(!last_equal || !eq_key(keys[n],keys[s]));
                assert forall|j:int| 0<=j<n+1 implies !#[trigger] key_is_greater(keys[j],keys[s]) by {
                    if j<n {assert(!key_is_greater(keys[j],keys[s]));}
                }
                assert forall|j:int| 0<=j<n+1 && #[trigger] eq_key(keys[j],keys[s]) implies if last_equal {j<=s} else {s<=j} by {
                    if j<n {
                        assert(if last_equal {j<=s} else {s<=j});
                    }
                }
            }
        } else {
            assert(n==0);
            assert(replace);
            lex_not_after_self(keys[n].id);
            assert forall|j:int| 0<=j<n+1 implies !#[trigger] key_is_greater(keys[j],keys[n]) by {assert(j==n);}
        }
        next
    }
    proof fn ordered_prefix_fold(keys:Seq<Key>,n:int,last_equal:bool)->(best:Option<int>)
        requires 0<=n<=keys.len(),
        ensures maximum_index(keys,n,best,last_equal),
        decreases n,
    {
        if n==0 { None }
        else {
            let previous=ordered_prefix_fold(keys,n-1,last_equal);
            ordered_fold_step(keys,n-1,previous,last_equal)
        }
    }

    proof fn lex_total_from(a:Seq<u8>,b:Seq<u8>,i:int)
        requires 0<=i<=a.len(),i<=b.len(),
            forall|j:int| 0<=j<i ==> #[trigger] a[j]==b[j],
        ensures a==b || lex_after(a,b) || lex_after(b,a),
        decreases a.len()+b.len()-2*i,
    {
        if i==a.len() && i==b.len() {
            assert(a =~= b);
        } else if digit(a,i)>digit(b,i) {
            assert forall|j:int| 0<=j<i implies #[trigger] digit(a,j)==digit(b,j) by {};
            witness_lex(a,b,i);
        } else if digit(b,i)>digit(a,i) {
            assert forall|j:int| 0<=j<i implies #[trigger] digit(b,j)==digit(a,j) by {};
            witness_lex(b,a,i);
        } else {
            assert(i<a.len() && i<b.len());
            assert(a[i]==b[i]);
            assert forall|j:int| 0<=j<i+1 implies #[trigger] a[j]==b[j] by { if j<i {assert(a[j]==b[j]);} }
            lex_total_from(a,b,i+1);
        }
    }
    proof fn key_total(a:Key,b:Key)
        ensures eq_key(a,b) || key_is_greater(a,b) || key_is_greater(b,a),
    {
        if a.tick==b.tick {lex_total_from(a.id,b.id,0);}
    }
    proof fn ordered_fold_is_greatest(keys:Seq<Key>,n:int,last_equal:bool)->(best:Option<int>)
        requires 0<=n<=keys.len(),
        ensures maximum_index(keys,n,best,last_equal),
            if let Some(s)=best {
                forall|j:int| 0<=j<n ==> #[trigger] eq_key(keys[s],keys[j]) || key_is_greater(keys[s],keys[j])
            } else {n==0},
    {
        let best=ordered_prefix_fold(keys,n,last_equal);
        if let Some(s)=best {
            assert forall|j:int| 0<=j<n implies #[trigger] eq_key(keys[s],keys[j]) || key_is_greater(keys[s],keys[j]) by {
                key_total(keys[s],keys[j]);
                assert(!key_is_greater(keys[j],keys[s]));
            }
        }
        best
    }
    #[cfg(cockpit_verus_negative_predecessor_fold_first_equal)]
    proof fn first_equal_wrong_index() {
        let k=Key{tick:4,id:seq![1u8,2u8]};
        let keys=seq![k,k,k];
        let best=ordered_fold_is_greatest(keys,3,false);
        assert(best==Some(2));
    }
    #[cfg(cockpit_verus_negative_predecessor_fold_last_equal)]
    proof fn last_equal_wrong_index() {
        let k=Key{tick:4,id:seq![1u8,2u8]};
        let keys=seq![k,k,k];
        let best=ordered_fold_is_greatest(keys,3,true);
        assert(best==Some(0));
    }
    #[cfg(cockpit_verus_negative_predecessor_fold_smaller)]
    proof fn later_lower_key_cannot_mask_maximum() {
        let keys=seq![Key{tick:1,id:seq![255u8]},Key{tick:2,id:seq![0u8]},Key{tick:1,id:seq![255u8]}];
        let best=ordered_fold_is_greatest(keys,3,true);
        assert(best==Some(2));
    }

}

fn main() {}

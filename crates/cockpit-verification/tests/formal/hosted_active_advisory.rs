use vstd::prelude::*;

#[path = "../../../../tests/ci/gate-plan-artifact/src/hosted_active_advisory_rule.rs"]
mod rule;

use rule::{advisory_event_method_matches, advisory_expected_path, advisory_id_character, advisory_id_valid, advisory_match_derived_path, advisory_optional_identity, current_active_selection, exact_active_selection_binding, hosted_active_advisory};

verus! {
    fn exact_active_notice_preserves_availability_boundary(
        current_selection: bool,
        active_binding: bool,
        unavailable_reason: Option<u8>,
    ) -> (notice: Option<u8>)
        ensures notice == if current_selection && active_binding { unavailable_reason } else { None },
    {
        hosted_active_advisory!(current_selection, active_binding, unavailable_reason)
    }

    fn notice_requires_exact_selection_and_contract_identity<T>(
        schema: Option<u32>, kind: Option<u64>, expected_kind: u64,
        state: Option<u64>, expected_state: u64, event: Option<u64>, expected_event: u64,
        head: Option<u64>, expected_head: u64, method_matches: bool,
        path: Option<u64>, expected_path: u64, digest_valid: bool, reason: Option<T>,
    ) -> (notice: Option<T>)
        ensures notice == if schema == Some(1) && kind == Some(expected_kind)
            && state == Some(expected_state) && event == Some(expected_event) && head == Some(expected_head)
            && method_matches && path == Some(expected_path) && digest_valid { reason } else { None },
    {
        hosted_active_advisory!(
            current_active_selection!(schema, kind, expected_kind, state, expected_state, event, expected_event, head, expected_head),
            exact_active_selection_binding!(method_matches, path, expected_path, digest_valid),
            reason
        )
    }

    fn exact_text_active_selection(
        schema: Option<u32>, kind: Option<&str>, state: Option<&str>, event: Option<&str>, expected_event: &str,
        head: Option<&str>, expected_head: &str,
    ) -> (current: bool)
        ensures current <==> schema == Some(1)
            && (match kind { Some(kind) => kind@ == "work_item_selection"@, None => false })
            && (match state { Some(state) => state@ == "ready"@, None => false })
            && (match event { Some(event) => event@ == expected_event@, None => false })
            && (match head { Some(head) => head@ == expected_head@, None => false }),
    {
        current_active_selection!(schema, kind, state, event, expected_event, head, expected_head, exact)
    }

    spec fn exact_advisory_text(left: &str, right: &str) -> bool { left@ == right@ }

    spec fn raw_advisory_digest_valid(value: &str) -> bool {
        let raw = value@;
        raw.len() == 71 && raw[0]=='s' && raw[1]=='h' && raw[2]=='a' && raw[3]=='2'
            && raw[4]=='5' && raw[5]=='6' && raw[6]==':'
            && forall|i: int| 7 <= i < 71 ==> ('0' <= #[trigger] raw[i] && raw[i] <= '9') || ('a' <= raw[i] && raw[i] <= 'f')
    }

    proof fn exact_active_event_method_path_and_raw_digest(
        event: &str, method: &str, path: Option<&str>, expected: &str, digest: Option<&str>,
    ) -> (bound: bool)
        ensures bound <==> ((event@ == "pull_request"@ && (method@ == "pull_request_binding"@ || method@ == "pull_request_branch_work_item"@))
            || (event@ == "push"@ && method@ == "merged_pull_request_binding"@))
            && (match path { Some(path) => path@ == expected@, None => false })
            && (match digest { Some(digest) => raw_advisory_digest_valid(digest), None => false }),
    {
        exact_active_selection_binding!(event, method, path, expected, digest, exact_advisory_text, raw_advisory_digest_valid)
    }

    fn same_prefix_changed_head_is_not_current_selection() {
        let current = exact_text_active_selection(Some(1), Some("work_item_selection"), Some("ready"),
            Some("pull_request"), "pull_request", Some("head-a"), "head-b");
        proof { assert(!current); }
    }

    proof fn exact_advisory_binding_rejects_wrong_method_path_or_digest() {
        let bad_digest = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaag";
        reveal_strlit("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaag");
        assert(bad_digest@[70] == 'g');
        assert(!raw_advisory_digest_valid(bad_digest));
        let mismatch = exact_active_event_method_path_and_raw_digest("pull_request", "pull_request_binding",
            Some(".ai/work-items/active/WI-1.contract.json"), ".ai/work-items/active/WI-1.contract.json", Some(bad_digest));
        let missing = exact_active_event_method_path_and_raw_digest("pull_request", "pull_request_binding",
            Some(".ai/work-items/active/WI-1.contract.json"), ".ai/work-items/active/WI-1.contract.json", None);
        assert(!mismatch && !missing);
    }

    #[cfg(cockpit_verus_negative_active_head)]
    fn current_contract_notice_cannot_use_a_stale_head() {
        let notice = notice_requires_exact_selection_and_contract_identity(
            Some(1), Some(2), 2, Some(3), 3, Some(4), 4, Some(5), 6,
            true, Some(7), 7, true, Some(8u8)
        );
        proof { assert(notice == Some(8u8)); }
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_selection_cannot_report_active_provider_unavailable() {
        let notice = exact_active_notice_preserves_availability_boundary(false, true, Some(1));
        proof {
            assert(notice == Some(1u8));
        }
    }
    spec fn independent_id_char(c:char)->bool { ('a' <= c && c <= 'z') || ('A' <= c && c <= 'Z') || ('0' <= c && c <= '9') || c == '-' || c == '_' }
    proof fn shared_char_rule(c:char) -> (ok:bool) ensures ok <==> independent_id_char(c), { advisory_id_character!(c) }
    spec fn nonempty(s:Seq<char>)->bool { s.len()>0 }
    spec fn shared_char(c:char)->bool { advisory_id_character!(c) }
    spec fn all_shared(s:Seq<char>)->bool { forall|i:int| 0<=i<s.len() ==> shared_char(#[trigger] s[i]) }
    spec fn independent_id(s:Seq<char>)->bool { s.len()>0 && forall|i:int| 0<=i<s.len() ==> independent_id_char(#[trigger] s[i]) }
    proof fn exact_id(s:Seq<char>)->(ok:bool) ensures ok <==> independent_id(s), {
        advisory_id_valid!(s, nonempty, all_shared)
    }
    spec fn join(p:&str,id:Seq<char>,suffix:&str)->Seq<char> { p@ + id + suffix@ }
    proof fn exact_derived_path(id:Seq<char>) -> (path:Seq<char>) ensures path == ".ai/work-items/active/"@ + id + ".contract.json"@,
    { advisory_expected_path!(id, join) }
    spec fn exact_seq(a:Seq<char>,b:Seq<char>)->bool { a==b }

    proof fn exact_id_and_path(id:Seq<char>, path:Option<Seq<char>>) -> (allowed:bool)
    ensures allowed <==> independent_id(id) && path == Some(".ai/work-items/active/"@ + id + ".contract.json"@),
    {
        let valid=exact_id(id);
        let expected=exact_derived_path(id);
        valid && advisory_match_derived_path!(path, expected, exact_seq)
    }
    proof fn exact_control() {
        let id=seq!['W','I','-','1'];
        assert forall|i:int| 0<=i<id.len() implies independent_id_char(#[trigger] id[i]) by { assert(i==0 || i==1 || i==2 || i==3); }
        let path=exact_derived_path(id);
        let allowed=exact_id_and_path(id,Some(path));
        assert(allowed);
    }
    #[cfg(cockpit_verus_negative_invalid_wi)]
    proof fn slash_id_cannot_bind_even_derived_path() {
        let id=seq!['/'];
        assert(id[0]=='/');
        let path=exact_derived_path(id);
        let allowed=exact_id_and_path(id,Some(path));
        assert(allowed);
    }
    #[cfg(cockpit_verus_negative_other_wi)]
    proof fn another_work_item_path_cannot_bind() {
        let id=seq!['W','I','-','1'];
        let other=seq!['W','I','-','2'];
        assert(id[3]=='1' && other[3]=='2');
        let path=exact_derived_path(other);
        let expected=exact_derived_path(id);
        let index=".ai/work-items/active/"@.len()+3;
        assert(path[index as int]=='2');
        assert(expected[index as int]=='1');
        let allowed=exact_id_and_path(id,Some(path));
        assert(allowed);
    }

    proof fn exact_advisory_identity_and_availability<T>(
        schema:Option<u32>, kind:Option<&str>, state:Option<&str>, selection_event:Option<&str>, event:&str,
        selection_head:Option<&str>, head:&str, id:Seq<char>, method:&str, path:Option<Seq<char>>, digest:Option<&str>, reason:Option<T>,
    ) -> (notice:Option<T>)
    ensures notice == if schema == Some(1)
        && (match kind { Some(kind) => kind@ == "work_item_selection"@, None => false })
        && (match state { Some(state) => state@ == "ready"@, None => false })
        && (match selection_event { Some(observed) => observed@ == event@, None => false })
        && (match selection_head { Some(observed) => observed@ == head@, None => false })
        && independent_id(id) && path == Some(".ai/work-items/active/"@ + id + ".contract.json"@)
        && ((event@ == "pull_request"@ && (method@ == "pull_request_binding"@ || method@ == "pull_request_branch_work_item"@))
            || (event@ == "push"@ && method@ == "merged_pull_request_binding"@))
        && (match digest { Some(digest) => raw_advisory_digest_valid(digest), None => false }) { reason } else { None },
    {
        let current = current_active_selection!(schema, kind, state, selection_event, event, selection_head, head, exact_advisory_text, typed);
        let exact = exact_id_and_path(id,path);
        let bound = exact && advisory_event_method_matches!(event,method,exact_advisory_text)
            && matches!(digest, Some(digest) if raw_advisory_digest_valid(digest));
        hosted_active_advisory!(current,bound,reason)
    }

    spec fn accepted_digest() -> &'static str {
        "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    }

    proof fn native_notice_for_heads(selection_head:&str, head:&str) -> (notice:Option<u8>)
        ensures notice == if selection_head@ == head@ { Some(8u8) } else { None },
    {
        reveal_strlit("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert(raw_advisory_digest_valid(accepted_digest()));
        let id=seq!['W','I','-','1'];
        assert forall|i:int| 0<=i<id.len() implies independent_id_char(#[trigger] id[i]) by { assert(i==0 || i==1 || i==2 || i==3); }
        let path=exact_derived_path(id);
        exact_advisory_identity_and_availability(Some(1), Some("work_item_selection"), Some("ready"),
            Some("pull_request"), "pull_request", Some(selection_head), head, id,
            "pull_request_binding", Some(path), Some(accepted_digest()), Some(8u8))
    }

    #[cfg(cockpit_verus_negative_native_advisory_head)]
    proof fn native_notice_can_use_a_stale_head() {
        reveal_strlit("head-a");
        reveal_strlit("head-b");
        assert("head-a"@[5] != "head-b"@[5]);
        let current = native_notice_for_heads("head-a", "head-a");
        assert(current == Some(8u8));
        let notice = native_notice_for_heads("head-a", "head-b");
        assert(notice.is_none());
        assert(notice == Some(8u8));
    }
}

fn main() {}

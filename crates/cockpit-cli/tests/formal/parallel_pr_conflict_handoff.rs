use vstd::prelude::*;

#[path = "../../src/work_item_selection/conflict_rule.rs"]
mod rule;
use rule::{exact_conflict_field, explain_parallel_pr_conflict};

verus! {
    spec fn txt_equal(left: &str, right: &str) -> bool { left@ == right@ }
    spec fn ascii_alnum(c: char) -> bool {
        ('0' <= c <= '9') || ('A' <= c <= 'Z') || ('a' <= c <= 'z')
    }
    spec fn valid_id(id: &str) -> bool {
        id@.len() >= 4 && id@[0] == 'W' && id@[1] == 'I' && id@[2] == '-'
            && ascii_alnum(id@[3]) &&
            (forall|i: int| 3 <= i < id@.len() ==> ascii_alnum(id@[i])
                || id@[i] == '.' || id@[i] == '_' || id@[i] == '-')
    }
    spec fn ascending(left: &str, right: &str) -> bool {
        (left@.len() < right@.len() && left@ == right@.take(left@.len() as int))
        || (exists|i: int| 0 <= i < left@.len() && i < right@.len()
            && left@.take(i) == right@.take(i) && left@[i] < right@[i])
    }
    spec fn ids_valid_sorted(ids: Seq<&str>) -> bool {
        (forall|i: int| 0 <= i < ids.len() ==> valid_id(ids[i]))
            && (forall|i: int| 0 <= i && i + 1 < ids.len() ==> #[trigger] ascending(ids[i], ids[i+1]))
    }
    spec fn enough_ids(ids: Seq<&str>) -> bool { ids.len() >= 2 }

    proof fn only_current_failed_pr_with_multiple_distinct_bindings_explains_takeover(
        fields: (Option<u64>, Option<&str>, Option<&str>, Option<&str>, Option<&str>,
            Option<&str>, Option<bool>, Option<&str>, Option<&str>, Option<bool>, Option<bool>),
        event: &str, head: &str, ids: Option<Seq<&str>>,
        code: &str, action: &str, remediation: &str,
    ) -> (takeover: bool)
        ensures takeover <==> fields.0 == Some(1)
            && fields.1.is_some() && fields.1.unwrap()@ == "work_item_selection"@
            && fields.2.is_some() && fields.2.unwrap()@ == "failed"@
            && event@ == "pull_request"@ && fields.3.is_some() && fields.3.unwrap()@ == event@
            && fields.4.is_some() && fields.4.unwrap()@ == head@
            && fields.5.is_some() && fields.5.unwrap()@ == code@
            && fields.6 == Some(true) && fields.7.is_some() && fields.7.unwrap()@ == action@
            && fields.8.is_some() && fields.8.unwrap()@ == remediation@
            && fields.9 == Some(false) && fields.10 == Some(false)
            && ids.is_some() && ids_valid_sorted(ids.unwrap()) && ids.unwrap().len() >= 2,
    {
        explain_parallel_pr_conflict!(
            fields, event, head, ids, code, action, remediation, txt_equal, ids_valid_sorted, enough_ids
        )
    }

    #[cfg(cockpit_verus_negative)]
    proof fn stale_conflict_or_lone_work_item_cannot_request_takeover() {
        let event = "pull_request";
        let actual = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let foreign = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let code = "work_item_contract_ambiguous";
        let action = "prepare_separately_authorized_candidates";
        let remediation = "Human decision required";
        let stale_fields = (Some(1u64), Some("work_item_selection"), Some("failed"), Some(event),
            Some(foreign), Some(code), Some(true), Some(action), Some(remediation), Some(false), Some(false));
        let current_fields = (Some(1u64), Some("work_item_selection"), Some("failed"), Some(event),
            Some(actual), Some(code), Some(true), Some(action), Some(remediation), Some(false), Some(false));
        let stale = only_current_failed_pr_with_multiple_distinct_bindings_explains_takeover(
            stale_fields, event, actual, Some(seq!["WI-A", "WI-B"]), code, action, remediation,
        );
        let lone = only_current_failed_pr_with_multiple_distinct_bindings_explains_takeover(
            current_fields, event, actual, Some(seq!["WI-A"]), code, action, remediation,
        );
        assert(stale || lone);
    }
}

fn main() {}

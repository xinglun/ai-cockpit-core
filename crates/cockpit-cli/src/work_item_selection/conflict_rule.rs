macro_rules! exact_conflict_field {
    ($observed:expr, $expected:expr, $equal:expr) => {
        match $observed {
            Some(value) => ($equal)(value, $expected),
            None => false,
        }
    };
}

macro_rules! explain_parallel_pr_conflict {
    ($fields:expr, $event:expr, $head:expr, $ids:expr,
     $code:expr, $action:expr, $remediation:expr,
     $equal:expr, $ids_valid:expr, $enough:expr) => {{
        let fields = $fields;
        fields.0 == Some(1)
            && exact_conflict_field!(fields.1, "work_item_selection", $equal)
            && exact_conflict_field!(fields.2, "failed", $equal)
            && ($equal)($event, "pull_request")
            && exact_conflict_field!(fields.3, $event, $equal)
            && exact_conflict_field!(fields.4, $head, $equal)
            && exact_conflict_field!(fields.5, $code, $equal)
            && fields.6 == Some(true)
            && exact_conflict_field!(fields.7, $action, $equal)
            && exact_conflict_field!(fields.8, $remediation, $equal)
            && fields.9 == Some(false)
            && fields.10 == Some(false)
            && match $ids {
                Some(ids) => ($ids_valid)(ids) && ($enough)(ids),
                None => false,
            }
    }};
}

pub(super) use {exact_conflict_field, explain_parallel_pr_conflict};

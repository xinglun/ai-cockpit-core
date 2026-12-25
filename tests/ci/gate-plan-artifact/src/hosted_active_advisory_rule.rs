macro_rules! hosted_active_advisory {
    ($current_selection:expr, $active_binding:expr, $unavailable_reason:expr) => {
        if $current_selection && $active_binding {
            $unavailable_reason
        } else {
            None
        }
    };
}

pub(super) use hosted_active_advisory;

macro_rules! current_active_selection {
    ($schema:expr, $kind:expr, $state:expr, $event:expr, $expected_event:expr, $head:expr, $expected_head:expr, exact) => {
        current_active_selection!(
            $schema,
            $kind,
            "work_item_selection",
            $state,
            "ready",
            $event,
            $expected_event,
            $head,
            $expected_head
        )
    };
    ($schema:expr, $kind:expr, $state:expr, $event:expr, $expected_event:expr, $head:expr, $expected_head:expr, $equal:expr, typed) => {
        current_active_selection!(
            $schema,
            $kind,
            "work_item_selection",
            $state,
            "ready",
            $event,
            $expected_event,
            $head,
            $expected_head,
            ($equal),
            via
        )
    };
    ($schema:expr, $kind:expr, $expected_kind:expr, $state:expr, $expected_state:expr, $event:expr, $expected_event:expr, $head:expr, $expected_head:expr) => {
        current_active_selection!(
            $schema,
            $kind,
            $expected_kind,
            $state,
            $expected_state,
            $event,
            $expected_event,
            $head,
            $expected_head,
            direct,
            via
        )
    };
    ($schema:expr, $kind:expr, $expected_kind:expr, $state:expr, $expected_state:expr, $event:expr, $expected_event:expr, $head:expr, $expected_head:expr, $equal:tt, via) => {
        matches!($schema, Some(1))
            && advisory_optional_identity!($kind, $expected_kind, $equal)
            && advisory_optional_identity!($state, $expected_state, $equal)
            && advisory_optional_identity!($event, $expected_event, $equal)
            && advisory_optional_identity!($head, $expected_head, $equal)
    };
}

pub(super) use current_active_selection;

macro_rules! exact_active_selection_binding {
    ($event:expr, $method:expr, $contract_path:expr, $expected_path:expr, $digest:expr, $equal:expr, $valid_digest:expr) => {
        advisory_event_method_matches!($event, $method, $equal)
            && advisory_match_derived_path!($contract_path, $expected_path, $equal)
            && matches!($digest, Some(digest) if ($valid_digest)(digest))
    };
    ($method_matches:expr, $contract_path:expr, $expected_path:expr, $digest_valid:expr) => {
        $method_matches
            && matches!($contract_path, Some(path) if path == $expected_path)
            && $digest_valid
    };
}

pub(super) use exact_active_selection_binding;

macro_rules! advisory_id_character {
    ($c:expr) => {
        matches!($c, 'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_')
    };
}
pub(super) use advisory_id_character;

macro_rules! advisory_id_valid {
    ($value:expr, $nonempty:expr, $all:expr) => {
        ($nonempty)($value) && ($all)($value)
    };
}
pub(super) use advisory_id_valid;

macro_rules! advisory_expected_path {
    ($id:expr, $join:expr) => {
        ($join)(".ai/work-items/active/", $id, ".contract.json")
    };
}
pub(super) use advisory_expected_path;
macro_rules! advisory_match_derived_path {
    ($path:expr, $expected:expr, $equal:expr) => { matches!($path, Some(path) if ($equal)(path, $expected)) };
}
pub(super) use advisory_match_derived_path;

macro_rules! advisory_event_method_matches {
    ($event:expr, $method:expr, $equal:expr) => {
        ((($equal)($event, "pull_request")
            && ((($equal)($method, "pull_request_binding"))
                || (($equal)($method, "pull_request_branch_work_item"))))
            || (($equal)($event, "push") && ($equal)($method, "merged_pull_request_binding")))
    };
}
pub(super) use advisory_event_method_matches;

macro_rules! advisory_optional_identity {
    ($value:expr, $expected:expr, direct) => { matches!($value, Some(value) if value == $expected) };
    ($value:expr, $expected:expr, $equal:expr) => { matches!($value, Some(value) if ($equal)(value, $expected)) };
}
pub(super) use advisory_optional_identity;

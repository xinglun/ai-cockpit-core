macro_rules! may_record_windows_suite {
    ($current_revision_bound:expr, $shards_required:expr, $first_passed:expr, $second_passed:expr) => {
        $current_revision_bound && (!$shards_required || ($first_passed && $second_passed))
    };
}

pub(super) use may_record_windows_suite;

macro_rules! may_record_windows_suite_mask {
    ($selected:expr, $observed:expr) => {{
        let selected = $selected;
        let observed = $observed;
        selected.1 == selected.2
            && may_record_windows_suite!(
                selected.0 == observed.0 && selected.1 == observed.1 && selected.2 == observed.2,
                selected.1,
                observed.1,
                observed.2
            )
    }};
}

pub(super) use may_record_windows_suite_mask;

macro_rules! exact_windows_revision_context {
    (
        $schema:expr => $expected_schema:expr, $kind:expr => $expected_kind:expr,
        $event:expr => $expected_event:expr, $tested:expr => $expected_tested:expr,
        $source:expr => $expected_source:expr, $route:expr, $base:expr => $expected_base:expr,
        $equal:expr
    ) => {
        ($equal)(&$schema, &$expected_schema)
            && ($equal)(&$kind, &$expected_kind)
            && ($equal)(&$event, &$expected_event)
            && ($equal)(&$tested, &$expected_tested)
            && ($equal)(&$source, &$expected_source)
            && ($equal)(&$route, &$expected_source)
            && ($equal)(&$base, &$expected_base)
    };
}

macro_rules! exact_windows_receipt_completion {
    (
        $schema:expr => $expected_schema:expr, $state:expr => $expected_state:expr,
        $suite:expr => $expected_suite:expr, $binding:expr => $expected_binding:expr, $equal:expr
    ) => {
        ($equal)(&$schema, &$expected_schema)
            && ($equal)(&$state, &$expected_state)
            && ($equal)(&$suite, &$expected_suite)
            && ($equal)(&$binding, &$expected_binding)
    };
}

macro_rules! exact_windows_receipt_origin {
    (
        $repository:expr => $expected_repository:expr,
        $run_id:expr => $expected_run_id:expr,
        $run_attempt:expr => $expected_run_attempt:expr,
        $equal:expr
    ) => {
        ($equal)(&$repository, &$expected_repository)
            && ($equal)(&$run_id, &$expected_run_id)
            && ($equal)(&$run_attempt, &$expected_run_attempt)
    };
}

macro_rules! exact_windows_previous_binding {
    ($previous:expr, $current:expr, $equal:expr) => {
        match $previous {
            Some(previous) => ($equal)(&previous, &$current),
            None => true,
        }
    };
}

macro_rules! exact_windows_suite_assignment {
    (
        $suite:expr, $boundaries:expr, $lifecycle:expr, $remaining:expr,
        $first:expr, $second:expr,
        $success:expr, $skipped:expr, $equal:expr
    ) => {{
        let suite = $suite;
        let first = $first;
        let second = $second;
        let success = $success;
        let skipped = $skipped;
        (($equal)(&suite, &$boundaries)
            && ($equal)(&first, &skipped)
            && ($equal)(&second, &skipped))
            || (($equal)(&suite, &$lifecycle)
                && ($equal)(&first, &success)
                && ($equal)(&second, &skipped))
            || (($equal)(&suite, &$remaining)
                && ($equal)(&first, &skipped)
                && ($equal)(&second, &success))
    }};
}

pub(super) use {
    exact_windows_previous_binding, exact_windows_receipt_completion, exact_windows_receipt_origin,
    exact_windows_revision_context, exact_windows_suite_assignment,
};

macro_rules! exact_windows_tested_base {
    ($tested_base:expr => $expected_base:expr, $equal:expr) => {
        ($equal)(&$tested_base, &$expected_base)
    };
}

macro_rules! exact_windows_pr_lineage {
    ($event:expr, $pr_event:expr, $parent_count:expr, $second:expr => $source:expr, $equal:expr) => {
        !($equal)(&$event, &$pr_event) || ($parent_count == 2 && ($equal)(&$second, &$source))
    };
}

pub(super) use {exact_windows_pr_lineage, exact_windows_tested_base};

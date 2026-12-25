macro_rules! historical_artifact_subject_matches {
    ($work_item:expr, $expected_work_item:expr, $repository:expr, $expected_repository:expr) => {
        $work_item == $expected_work_item && $repository == $expected_repository
    };
}
pub(crate) use historical_artifact_subject_matches;

macro_rules! historical_artifact_operation_matches {
    ($operation:expr, $expected:expr) => {
        $operation == $expected
    };
}
pub(crate) use historical_artifact_operation_matches;

macro_rules! historical_artifact_custody_digests_match {
    ($receipt:expr, $expected_receipt:expr, $manifest:expr, $expected_manifest:expr) => {
        $receipt == $expected_receipt && $manifest == $expected_manifest
    };
}
pub(crate) use historical_artifact_custody_digests_match;

macro_rules! historical_artifact_restored_content_matches {
    ($manifest_digest:expr, $archived_digest:expr, $original:expr, $restored:expr, $expected_restored:expr, $transformed:expr, $expected:expr $(,)?) => {
        $manifest_digest == $original
            && $archived_digest == $original
            && $restored == $expected_restored
            && $transformed == $expected
    };
}
pub(crate) use historical_artifact_restored_content_matches;

macro_rules! historical_artifact_unique_match {
    ($first:expr, $second:expr) => {
        match $first {
            Some(first) if $second.is_none() => Some(first),
            _ => None,
        }
    };
}
pub(crate) use historical_artifact_unique_match;

macro_rules! historical_artifact_slot_matches {
    ($duplicate:expr, $actual_path:expr, $expected_path:expr) => {
        $duplicate.is_none() && $actual_path == $expected_path
    };
}
pub(crate) use historical_artifact_slot_matches;

macro_rules! historical_reopen_operation_matches {
    (
        $decision:expr, $expected_decision:expr, $history:expr, $expected_history:expr,
        $runtime_digest:expr, $expected_runtime_digest:expr, $runtime_version:expr, $expected_runtime_version:expr,
        $actor:expr, $expected_actor:expr, $authority:expr, $expected_authority:expr,
        $decided_at:expr, $expected_decided_at:expr, $reason:expr, $expected_reason:expr,
        $state:expr, $expected_state:expr $(,)?
    ) => {
        $decision == $expected_decision
            && $history == $expected_history
            && $runtime_digest == $expected_runtime_digest
            && $runtime_version == $expected_runtime_version
            && $actor == $expected_actor
            && $authority == $expected_authority
            && $decided_at == $expected_decided_at
            && $reason == $expected_reason
            && $state == $expected_state
    };
}
pub(crate) use historical_reopen_operation_matches;

macro_rules! historical_finish_projection_matches {
    ($binding:expr, $expected_binding:expr, $json:expr, $expected_json:expr, $markdown:expr, $expected_markdown:expr, $outcome:expr, $expected_outcome:expr $(,)?) => {
        $binding == $expected_binding
            && $json == Some($expected_json)
            && $markdown == Some($expected_markdown)
            && $outcome == Some($expected_outcome)
    };
}
pub(crate) use historical_finish_projection_matches;

macro_rules! historical_artifact_unique_predecessor_count {
    ($count:expr) => {
        $count == 1
    };
}
pub(crate) use historical_artifact_unique_predecessor_count;

macro_rules! historical_artifact_reusable {
    ($same_work_item:expr, $same_operation:expr, $content:expr, $expected_content:expr $(,)?) => {
        historical_artifact_reusable!(
            $same_work_item,
            $same_operation,
            $content == $expected_content
        )
    };
    ($same_work_item:expr, $same_operation:expr, $same_content:expr) => {
        $same_work_item && $same_operation && $same_content
    };
}

pub(crate) use historical_artifact_reusable;

macro_rules! historical_finish_snapshot_slots {
    ($count:expr, $first:expr, $second:expr, $third:expr, $fourth:expr, $expected:expr, $equal:expr) => {{
        let (report_path, markdown_path, outcome_path, events_path) = $expected;
        if $count != 4
            || ($equal)(report_path, markdown_path)
            || ($equal)(report_path, outcome_path)
            || ($equal)(report_path, events_path)
            || ($equal)(markdown_path, outcome_path)
            || ($equal)(markdown_path, events_path)
            || ($equal)(outcome_path, events_path)
        {
            None
        } else {
            match ($first, $second, $third, $fourth) {
                (
                    Some((report, Some(report_bytes))),
                    Some((markdown, Some(markdown_bytes))),
                    Some((outcome, Some(outcome_bytes))),
                    Some((events, Some(events_bytes))),
                ) if ($equal)(report, report_path)
                    && ($equal)(markdown, markdown_path)
                    && ($equal)(outcome, outcome_path)
                    && ($equal)(events, events_path) =>
                {
                    Some((report_bytes, markdown_bytes, outcome_bytes, events_bytes))
                }
                _ => None,
            }
        }
    }};
}

pub(crate) use historical_finish_snapshot_slots;

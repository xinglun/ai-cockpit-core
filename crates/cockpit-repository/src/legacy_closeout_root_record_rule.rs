macro_rules! may_record_exact_legacy_root_plan {
    (
        $schema:expr, $expected_schema:expr, $kind:expr, $expected_kind:expr, $state:expr, $expected_state:expr,
        $repository:expr, $expected_repository:expr, $work_item:expr, $expected_work_item:expr,
        $destination:expr, $expected_destination:expr, $plan:expr, $expected_plan:expr,
        $registration:expr, $expected_registration:expr, $requirement:expr, $expected_requirement:expr $(,)?
    ) => {
        may_record_exact_legacy_root_plan!(
            $schema == $expected_schema && $kind == $expected_kind && $state == $expected_state,
            $repository == $expected_repository
                && $work_item == $expected_work_item
                && $destination == $expected_destination,
            $plan == $expected_plan,
            $registration == $expected_registration,
            $requirement == $expected_requirement
        )
    };
    ($prepared:expr, $exact_subject:expr, $exact_plan:expr, $exact_registration:expr, $exact_requirement:expr) => {
        $prepared && $exact_subject && $exact_plan && $exact_registration && $exact_requirement
    };
}

macro_rules! matches_registered_legacy_source {
    (
        $directory:expr, $expected_directory:expr, $head:expr, $expected_head:expr,
        $snapshot:expr, $expected_snapshot:expr, $common:expr, $expected_common:expr $(,)?
    ) => {
        matches_registered_legacy_source!(
            $directory == Some($expected_directory),
            $head == $expected_head,
            $snapshot == $expected_snapshot,
            $common == $expected_common
        )
    };
    ($exact_directory:expr, $exact_head:expr, $exact_snapshot:expr, $exact_common_dir:expr) => {
        $exact_directory && $exact_head && $exact_snapshot && $exact_common_dir
    };
}

pub(super) use {matches_registered_legacy_source, may_record_exact_legacy_root_plan};

macro_rules! may_record_exact_legacy_root_plan {
    ($prepared:expr, $exact_subject:expr, $exact_plan:expr, $exact_registration:expr, $exact_requirement:expr) => {
        $prepared && $exact_subject && $exact_plan && $exact_registration && $exact_requirement
    };
}

macro_rules! matches_registered_legacy_source {
    ($exact_directory:expr, $exact_head:expr, $exact_snapshot:expr, $exact_common_dir:expr) => {
        $exact_directory && $exact_head && $exact_snapshot && $exact_common_dir
    };
}

pub(super) use {matches_registered_legacy_source, may_record_exact_legacy_root_plan};

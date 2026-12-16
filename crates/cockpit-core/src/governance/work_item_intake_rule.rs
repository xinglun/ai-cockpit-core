#[macro_export]
macro_rules! work_item_intake_admission {
    ($typed:expr, $repository_work:expr, $facts_known:expr, $mapping_exists:expr, $excluded:expr, $unproven:expr) => {
        if !$typed {
            0u8
        } else if $repository_work {
            1u8
        } else if !$facts_known {
            3u8
        } else if !$mapping_exists || $excluded {
            2u8
        } else if $unproven {
            3u8
        } else {
            1u8
        }
    };
}

macro_rules! may_publish_backfill {
    ($directory_current:expr, $lock_current:expr, $generation_current:expr) => {
        $directory_current && $lock_current && $generation_current
    };
}

pub(super) use may_publish_backfill;

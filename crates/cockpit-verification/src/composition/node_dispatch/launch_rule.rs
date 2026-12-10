macro_rules! may_spawn_with_custody {
    ($exact_pending:expr, $occupied:expr) => {
        $exact_pending && !$occupied
    };
}

pub(super) use may_spawn_with_custody;

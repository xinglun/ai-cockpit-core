macro_rules! may_publish_hosted_handoff {
    ($exact_open_review:expr, $binding_unchanged:expr, $common_dir_unchanged:expr) => {
        $exact_open_review && $binding_unchanged && $common_dir_unchanged
    };
}

pub(super) use may_publish_hosted_handoff;

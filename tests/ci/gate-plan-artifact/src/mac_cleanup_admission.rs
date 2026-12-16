macro_rules! mac_cleanup_cli_may_reuse {
    ($regular:expr, $current_scope:expr, $same_bytes:expr) => {
        $regular && $current_scope && $same_bytes
    };
}

pub(crate) use mac_cleanup_cli_may_reuse;

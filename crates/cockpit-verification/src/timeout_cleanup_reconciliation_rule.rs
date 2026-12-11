macro_rules! reconcile_timed_out_descendant_fallback {
    ($descendant_only:expr, $same_terminal_node:expr, $verified_kernel_boundary:expr, $bound_managed_stop:expr) => {
        $descendant_only && $same_terminal_node && $verified_kernel_boundary && $bound_managed_stop
    };
}

pub(super) use reconcile_timed_out_descendant_fallback;

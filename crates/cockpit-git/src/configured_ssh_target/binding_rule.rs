macro_rules! exact_configured_ssh_binding {
    ($raw_fetch:expr, $raw_push:expr, $resolved_fetch:expr, $resolved_push:expr) => {
        $raw_fetch && $raw_push && $resolved_fetch && $resolved_push
    };
}

pub(crate) use exact_configured_ssh_binding;

macro_rules! workflow_rustup_selector_allowed {
    ($present:expr, $declared:expr, $matches:expr) => {
        !$present || ($declared && $matches)
    };
}

pub(super) use workflow_rustup_selector_allowed;

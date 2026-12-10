macro_rules! hosted_active_advisory {
    ($current_selection:expr, $active_binding:expr, $unavailable_reason:expr) => {
        if $current_selection && $active_binding {
            $unavailable_reason
        } else {
            None
        }
    };
}

pub(super) use hosted_active_advisory;

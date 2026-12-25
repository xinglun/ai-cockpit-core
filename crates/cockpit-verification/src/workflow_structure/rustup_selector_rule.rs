macro_rules! workflow_rustup_selector_allowed {
    ($present:expr, $declared:expr, $matches:expr) => {
        !$present || ($declared && $matches)
    };
}

pub(super) use workflow_rustup_selector_allowed;

macro_rules! workflow_exact_rustup_selector_allowed {
    ($present:expr, $expected:expr, $actual:expr) => {{
        let expected = $expected;
        workflow_rustup_selector_allowed!(
            $present,
            expected.is_some(),
            matches!(expected, Some(channel) if matches!($actual, Ok(actual) if actual == channel))
        )
    }};
}

pub(super) use workflow_exact_rustup_selector_allowed;

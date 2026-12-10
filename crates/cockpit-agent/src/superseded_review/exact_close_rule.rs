macro_rules! exact_review_close_admission {
    ($replacement:expr, $adapter_exact:expr, $head_bound:expr) => {{
        let enabled = $replacement && $adapter_exact;
        (enabled, enabled && $head_bound)
    }};
}

pub(super) use exact_review_close_admission;

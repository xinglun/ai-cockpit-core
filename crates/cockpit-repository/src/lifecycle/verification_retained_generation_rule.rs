macro_rules! durable_full_capture {
    ($current_runtime:expr, $ordinary_evidence:expr, $typed_full_capture:expr) => {
        $current_runtime && $ordinary_evidence && $typed_full_capture
    };
}

pub(crate) use durable_full_capture;

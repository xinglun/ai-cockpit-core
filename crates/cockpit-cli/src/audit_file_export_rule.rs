macro_rules! audit_report_may_use_stdout {
    ($file_requested:expr) => {
        !$file_requested
    };
}

pub(crate) use audit_report_may_use_stdout;

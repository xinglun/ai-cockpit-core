macro_rules! audit_report_may_use_stdout {
    ($output:expr) => {
        $output.is_none()
    };
}

pub(crate) use audit_report_may_use_stdout;

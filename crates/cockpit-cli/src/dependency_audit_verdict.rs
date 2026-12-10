macro_rules! dependency_audit_verdict {
    ($consistent:expr, $findings:expr, $status:expr) => {{
        if !$consistent {
            None
        } else if $findings {
            if matches!($status, Some(1)) {
                Some(false)
            } else {
                None
            }
        } else if matches!($status, Some(0)) {
            Some(true)
        } else {
            None
        }
    }};
}

pub(crate) use dependency_audit_verdict;

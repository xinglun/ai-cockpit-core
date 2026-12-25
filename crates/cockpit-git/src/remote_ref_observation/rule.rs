macro_rules! exact_branch_reply {
    ($expected_ref:expr, $observed_ref:expr, $oid:expr, $equal:expr, $valid_oid:expr) => {
        ($equal)($expected_ref, $observed_ref) && ($valid_oid)($oid)
    };
}

macro_rules! unavailable_branch_reply {
    ($exit_code:expr, $stdout:expr, $stderr:expr, $empty:expr) => {
        $exit_code == Some(2) && ($empty)($stdout) && ($empty)($stderr)
    };
}

pub(crate) use exact_branch_reply;
pub(crate) use unavailable_branch_reply;

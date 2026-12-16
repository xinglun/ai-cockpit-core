macro_rules! exact_branch_reply {
    ($same_full_ref:expr, $valid_oid:expr) => {
        $same_full_ref && $valid_oid
    };
}

macro_rules! unavailable_branch_reply {
    ($exit_two:expr, $stdout_empty:expr, $stderr_empty:expr) => {
        $exit_two && $stdout_empty && $stderr_empty
    };
}

pub(crate) use exact_branch_reply;
pub(crate) use unavailable_branch_reply;

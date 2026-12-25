#[macro_export]
macro_rules! cli_workflow_shape_admission {
    ($reviewed:expr, $hash:expr, $legacy:expr, $registered:expr, $equal:expr) => {
        $reviewed
            && match $registered {
                Some(Enrollment::Current(current)) => ($equal)(current, $hash),
                Some(Enrollment::Retired { .. }) => false,
                None => match $legacy {
                    Some(legacy) => ($equal)(legacy, $hash),
                    None => false,
                },
            }
    };
}

#[macro_export]
macro_rules! cli_workflow_exact_evidence {
    ($native_exact:expr, $proof_registered:expr) => {
        $native_exact && $proof_registered
    };
}

#[macro_export]
macro_rules! cli_workflow_shape_retirement {
    ($reviewed:expr, $current:expr, $legacy:expr, $retired_hash:expr, $exact_evidence:expr, $equal:expr) => {
        $reviewed
            && $current.is_none()
            && (match $legacy {
                Some(legacy) => ($equal)(legacy, $retired_hash),
                None => false,
            })
            && $exact_evidence
    };
}

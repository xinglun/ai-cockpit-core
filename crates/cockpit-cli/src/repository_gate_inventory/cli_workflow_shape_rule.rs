#[macro_export]
macro_rules! cli_workflow_shape_admission {
    ($reviewed:expr, $legacy_exact:expr, $registered:expr) => {
        $reviewed
            && match $registered {
                Some(exact) => exact,
                None => $legacy_exact,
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
    ($reviewed:expr, $current_absent:expr, $legacy_exact:expr, $exact_evidence:expr) => {
        $reviewed && $current_absent && $legacy_exact && $exact_evidence
    };
}

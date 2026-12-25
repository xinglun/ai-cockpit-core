macro_rules! require_enforced_boundary {
    ($verdict:expr, $enforced:expr) => {
        match $verdict {
            GitEffectVerdict::CheckAtProtectedBoundary if !$enforced => {
                GitEffectVerdict::AuthorityUnverified
            }
            verdict => verdict,
        }
    };
}

pub(crate) use require_enforced_boundary;

macro_rules! exact_external_receipt {
    ($operation:expr, $observed_operation:expr, $binding:expr, $observed_binding:expr $(,)?) => {
        exact_external_receipt!(
            $operation == $observed_operation,
            $binding == $observed_binding
        )
    };
    ($operation_matches:expr, $binding_matches:expr) => {
        $operation_matches && $binding_matches
    };
}

pub(crate) use exact_external_receipt;

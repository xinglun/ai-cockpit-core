macro_rules! diagnostic_case_authorized {
    ($grant_present:expr, $candidate_present:expr, $equal_scope:expr, $native:expr, $current_bindings:expr) => {
        $grant_present && $candidate_present && $equal_scope && $native && $current_bindings
    };
}
pub(crate) use diagnostic_case_authorized;

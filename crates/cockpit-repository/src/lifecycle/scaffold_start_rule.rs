macro_rules! may_resume_scaffold {
    (
        $schema_matches:expr,
        $checkout_matches:expr,
        $intent_digest_matches:expr,
        $contract_matches:expr,
        $summary_matches:expr
    ) => {
        $schema_matches
            && $checkout_matches
            && $intent_digest_matches
            && $contract_matches
            && $summary_matches
    };
}

macro_rules! native_scaffold_is_complete {
    ($native_intent:expr, $exact_contract_exists:expr, $exact_summary_exists:expr) => {
        $native_intent && $exact_contract_exists && $exact_summary_exists
    };
}

pub(super) use {may_resume_scaffold, native_scaffold_is_complete};

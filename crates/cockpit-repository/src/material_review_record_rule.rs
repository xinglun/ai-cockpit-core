macro_rules! material_review_record_route {
    ($current:expr, $stale:expr) => {{
        let publish = !$current;
        (publish, publish && $stale)
    }};
}

pub(crate) use material_review_record_route;

macro_rules! material_review_recovery_route {
    ($intent_present:expr, $intent_matches:expr, $sidecar_present:expr) => {{
        let intent_present = $intent_present;
        (
            !intent_present && !$sidecar_present,
            intent_present && $intent_matches,
        )
    }};
}

pub(crate) use material_review_recovery_route;

macro_rules! may_clear_terminal_intent {
    ($exact_terminal_binding:expr, $intent_unchanged:expr) => {
        $exact_terminal_binding && $intent_unchanged
    };
}

pub(crate) use may_clear_terminal_intent;

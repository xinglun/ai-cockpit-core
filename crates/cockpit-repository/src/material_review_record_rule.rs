macro_rules! material_review_record_route {
    ($state:expr) => {
        match $state {
            MaterialReviewReceiptState::Missing => material_review_record_route!(false, false),
            MaterialReviewReceiptState::Current(_) => material_review_record_route!(true, false),
            MaterialReviewReceiptState::Stale => material_review_record_route!(false, true),
        }
    };
    ($current:expr, $stale:expr) => {{
        let publish = !$current;
        (publish, publish && $stale)
    }};
}

pub(crate) use material_review_record_route;

macro_rules! material_review_recovery_route {
    ($intent:expr, $expected_schema:expr, $expected_binding:expr, $sidecar_present:expr $(,)?) => {{
        let (present, matches) = match $intent {
            Some((schema, binding)) => (
                true,
                schema == $expected_schema && binding == $expected_binding,
            ),
            None => (false, false),
        };
        material_review_recovery_route!(present, matches, $sidecar_present)
    }};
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
    ($observed:expr, $expected:expr, $current:expr, $before:expr, $equal:expr $(,)?) => {
        may_clear_terminal_intent!($observed == Some($expected), ($equal)($current, $before))
    };
    ($observed:expr, $expected:expr, $current:expr, $before:expr $(,)?) => {
        may_clear_terminal_intent!($observed == Some($expected), $current == $before)
    };
    ($exact_terminal_binding:expr, $intent_unchanged:expr) => {
        $exact_terminal_binding && $intent_unchanged
    };
}

pub(crate) use may_clear_terminal_intent;

macro_rules! prior_intent_matches {
    ($expected:expr, $observed:expr, $equal:expr) => {
        match $expected {
            Some(expected) => ($equal)(expected, $observed),
            None => true,
        }
    };
}

pub(crate) use prior_intent_matches;

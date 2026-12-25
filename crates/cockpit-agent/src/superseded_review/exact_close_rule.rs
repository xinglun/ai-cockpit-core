macro_rules! exact_review_close_admission {
    ($basis:expr, $capability:expr, $approved:expr) => {{
        let enabled = matches!($basis, ReviewCloseBasis::ReplacedBy(_))
            && matches!($capability, ExactCloseCapability::HeadConditional);
        (enabled, enabled && $approved.is_some())
    }};
}

macro_rules! review_head_matches {
    ($approved:expr, $observed:expr, $equal:expr) => {
        match $approved {
            Some(approved) => ($equal)(approved, $observed),
            None => false,
        }
    };
}

pub(super) use {exact_review_close_admission, review_head_matches};

macro_rules! review_replacement_scope_matches {
    ($old:expr, $successor:expr, $same_project:expr, $number:expr) => {
        ($same_project)($old, $successor) && ($number)($old) != ($number)($successor)
    };
}

macro_rules! review_target_matches {
    ($observed:expr, $expected:expr, $exact_equal:path) => {{
        let observed = $observed;
        let expected = $expected;
        matches!(
            (observed.provider, expected.provider),
            (ReviewProvider::Github, ReviewProvider::Github)
                | (ReviewProvider::Gitlab, ReviewProvider::Gitlab)
        ) && $exact_equal(observed.origin, expected.origin)
            && $exact_equal(observed.project, expected.project)
            && observed.number == expected.number
            && $exact_equal(observed.url, expected.url)
    }};
}

macro_rules! review_head_width {
    ($length:expr) => {
        matches!($length, 40 | 64)
    };
}

macro_rules! review_head_ascii_hex {
    ($byte:expr) => {
        matches!($byte, b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F')
    };
}

macro_rules! review_approved_head_changed {
    ($approved:expr, $observed:expr, $valid:expr, $equal:expr) => {
        match $approved {
            Some(head) => !($valid)(head) || !($equal)(head, $observed),
            None => false,
        }
    };
}

macro_rules! review_successor_available {
    ($state:expr) => {
        matches!($state, Some(ReviewState::Open | ReviewState::Merged))
    };
}

macro_rules! review_rechecked_open_head_matches {
    ($approved:expr, $observed:expr, $state:expr, $equal:expr) => {
        review_head_matches!(Some($approved), $observed, $equal)
            && matches!($state, ReviewState::Open)
    };
}

macro_rules! review_close_permit_after_claim {
    ($claim:expr, $target:expr, $approved_head:expr) => {
        match $claim {
            CloseClaim::Acquired => Ok(ReviewClosePermit {
                target: $target,
                expected_head: $approved_head,
            }),
            CloseClaim::ExistingOrUncertain => Err(CloseOnlyResult::RefreshWithoutReissuing),
            CloseClaim::AuthorizationDenied => Err(CloseOnlyResult::AuthorizationDenied),
            CloseClaim::AuthorizationUnavailable => Err(CloseOnlyResult::AuthorizationUnavailable),
            CloseClaim::JournalUnavailable => Err(CloseOnlyResult::JournalUnavailable),
        }
    };
}

pub(super) use {
    review_approved_head_changed, review_close_permit_after_claim, review_head_ascii_hex,
    review_head_width, review_rechecked_open_head_matches, review_replacement_scope_matches,
    review_successor_available, review_target_matches,
};

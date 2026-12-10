pub(super) enum RecordedPreflightBinding {
    Current,
    MissingRecordedResult,
    StaleContract,
}

macro_rules! review_digest_matches {
    ($supplied:expr, $observed:expr) => {
        $supplied == $observed
    };
}

macro_rules! preflight_record_binding {
    ($recorded:expr, $contract_matches:expr) => {
        if !$recorded {
            RecordedPreflightBinding::MissingRecordedResult
        } else if !$contract_matches {
            RecordedPreflightBinding::StaleContract
        } else {
            RecordedPreflightBinding::Current
        }
    };
}

pub(super) use {preflight_record_binding, review_digest_matches};

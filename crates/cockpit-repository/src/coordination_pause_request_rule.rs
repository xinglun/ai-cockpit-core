pub(super) enum PauseRequestEntry {
    Ordinary,
    InvalidInitialState,
    ReconciliationOnly,
    TrackingOnly,
}

macro_rules! pause_request_entry {
    ($initial:expr, $reconciliation:expr, $tracking:expr) => {
        if !$initial {
            PauseRequestEntry::InvalidInitialState
        } else if $reconciliation {
            PauseRequestEntry::ReconciliationOnly
        } else if $tracking {
            PauseRequestEntry::TrackingOnly
        } else {
            PauseRequestEntry::Ordinary
        }
    };
}

macro_rules! pause_request_intent_matches {
    ($observed:expr, $required:expr) => {
        $observed == $required
    };
}

pub(super) use pause_request_entry;
pub(crate) use pause_request_intent_matches;

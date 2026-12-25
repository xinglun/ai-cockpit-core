#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordState {
    Absent,
    Exact,
    Foreign,
    Unusable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordTarget {
    CanonicalChoice,
    SelectedDestination,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordRoute {
    Install,
    Replay,
    Alternate,
    Refuse,
}

macro_rules! selected_lineage_record_state {
    ($record:expr, $existing:ident => $exact:expr) => {
        match $record {
            Ok(None) => RecordState::Absent,
            Ok(Some($existing)) if $exact => RecordState::Exact,
            Ok(Some(_)) => RecordState::Foreign,
            Err(_) => RecordState::Unusable,
        }
    };
}

macro_rules! selected_lineage_record_route {
    ($state:expr, $target:expr) => {
        match ($state, $target) {
            (RecordState::Absent, _) => RecordRoute::Install,
            (RecordState::Exact, _) => RecordRoute::Replay,
            (RecordState::Foreign, RecordTarget::CanonicalChoice) => RecordRoute::Alternate,
            (RecordState::Foreign, RecordTarget::SelectedDestination)
            | (RecordState::Unusable, _) => RecordRoute::Refuse,
        }
    };
}

pub(crate) use {selected_lineage_record_route, selected_lineage_record_state};

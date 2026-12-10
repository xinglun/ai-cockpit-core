pub(super) enum BatchOutcomeRecordRoute<T> {
    Append,
    Replay(T),
    Conflict,
}

macro_rules! batch_outcome_record_route {
    ($reserved:expr, $prior:expr, $existing:ident => $exact_payload:expr) => {
        match $reserved {
            Err(error) => Err(error),
            Ok(()) => Ok(match $prior {
                None => BatchOutcomeRecordRoute::Append,
                Some($existing) if $exact_payload => BatchOutcomeRecordRoute::Replay($existing),
                Some(_) => BatchOutcomeRecordRoute::Conflict,
            }),
        }
    };
}

pub(super) use batch_outcome_record_route;

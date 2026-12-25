macro_rules! classify_report_publication {
    ($observation:expr, $not_spawned:pat, $success:expr) => {
        match $observation {
            Ok(status) if ($success)(status) => PublicationState::Complete,
            Err($not_spawned) => PublicationState::NotStarted,
            Ok(_) | Err(_) => PublicationState::Unknown,
        }
    };
}

pub(super) use classify_report_publication;

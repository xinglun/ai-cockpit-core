macro_rules! classify_report_publication {
    ($launched:expr, $completed_successfully:expr) => {
        if !$launched {
            PublicationState::NotStarted
        } else if $completed_successfully {
            PublicationState::Complete
        } else {
            PublicationState::Unknown
        }
    };
}

pub(super) use classify_report_publication;

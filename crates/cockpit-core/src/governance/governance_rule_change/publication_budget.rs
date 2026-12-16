macro_rules! configured_budget_transition {
    ($previous:expr, $candidate:expr) => {
        match ($previous, $candidate) {
            (None, None) => ConfiguredPublicationBudgetReview::Unenrolled,
            (Some(_), None) => ConfiguredPublicationBudgetReview::PreviousOriginChanged,
            (Some(old), Some(new)) if old != new => {
                ConfiguredPublicationBudgetReview::PreviousOriginChanged
            }
            (_, Some(_)) => ConfiguredPublicationBudgetReview::EnrollmentUnavailable,
        }
    };
}

pub(crate) use configured_budget_transition;

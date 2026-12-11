#[derive(Clone, Copy)]
pub(super) enum PageVisit {
    Continue,
    Defer,
    Attempted,
    Stop,
}

macro_rules! cleanup_observation_page_visit {
    ($budget_exhausted:expr, $attempted:expr) => {
        if $budget_exhausted {
            PageVisit::Stop
        } else if $attempted {
            PageVisit::Attempted
        } else {
            PageVisit::Continue
        }
    };
}

pub(super) use cleanup_observation_page_visit;

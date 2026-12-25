#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TargetObservation {
    Present,
    Absent,
}

macro_rules! hosted_removal_route {
    ($state:expr, $recorded:expr, $observed:expr, $exit:expr, $success:expr,
     $registered:expr, $target:expr $(,)?) => {{
        let exact_intent = match $state {
            Some(state) => state == "removing",
            None => false,
        } && match $recorded {
            Some(binding) => {
                binding.0 == ($observed).0
                    && binding.1 == ($observed).1
                    && binding.2 == ($observed).2
            }
            None => false,
        } && $exit == Some($success);
        (
            exact_intent && $registered,
            exact_intent && !$registered && matches!($target, TargetObservation::Absent),
        )
    }};
}

macro_rules! recorded_snapshot_matches {
    ($recorded:expr, $observed:expr) => {
        match $recorded {
            None => true,
            Some(Some(head)) => head == $observed,
            Some(None) => false,
        }
    };
}

pub(super) use {hosted_removal_route, recorded_snapshot_matches};

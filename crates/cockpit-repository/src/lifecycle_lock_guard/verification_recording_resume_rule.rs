#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordingResume {
    Refuse,
    RestoreSameGeneration,
    ReleaseSelected,
}

macro_rules! decide_recording_resume {
    ($exact_intent:expr, $selected:expr) => {
        match ($exact_intent, $selected) {
            (false, _) => RecordingResume::Refuse,
            (true, false) => RecordingResume::RestoreSameGeneration,
            (true, true) => RecordingResume::ReleaseSelected,
        }
    };
}

pub(super) use decide_recording_resume;

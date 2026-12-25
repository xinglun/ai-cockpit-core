#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordingResume {
    Refuse,
    RestoreSameGeneration,
    ReleaseSelected,
}

macro_rules! decide_recording_resume {
    ($stored:expr => $requested:expr, $selected:expr, $left:ident, $right:ident => $exact:expr) => {{
        let $left = $stored;
        let $right = $requested;
        decide_recording_resume!($exact, $selected)
    }};
    ($stored:expr => $requested:expr, $selected:expr) => {
        decide_recording_resume!($stored => $requested, $selected, stored, requested => stored == Some(requested))
    };
    ($exact_intent:expr, $selected:expr) => {
        match ($exact_intent, $selected) {
            (false, _) => RecordingResume::Refuse,
            (true, false) => RecordingResume::RestoreSameGeneration,
            (true, true) => RecordingResume::ReleaseSelected,
        }
    };
}

pub(super) use decide_recording_resume;

#[cfg(test)]
mod tests {
    use super::super::OriginalVerificationRecording;
    use super::RecordingResume;
    use cockpit_core::Digest;

    #[test]
    fn recording_resume_requires_exact_attempt_and_receipt_identity() {
        let stored = OriginalVerificationRecording {
            attempt_id: Digest::sha256_bytes(b"attempt-A"),
            receipt_digest: Digest::sha256_bytes(b"receipt-A"),
        };
        let same = stored.clone();
        let different_attempt = OriginalVerificationRecording {
            attempt_id: Digest::sha256_bytes(b"attempt-B"),
            ..stored.clone()
        };
        let different_receipt = OriginalVerificationRecording {
            receipt_digest: Digest::sha256_bytes(b"receipt-B"),
            ..stored.clone()
        };
        assert!(matches!(
            decide_recording_resume!(Some(&stored) => &same, false),
            RecordingResume::RestoreSameGeneration
        ));
        assert!(matches!(
            decide_recording_resume!(Some(&stored) => &same, true),
            RecordingResume::ReleaseSelected
        ));
        for requested in [&different_attempt, &different_receipt] {
            for selected in [false, true] {
                assert!(matches!(
                    decide_recording_resume!(Some(&stored) => requested, selected),
                    RecordingResume::Refuse
                ));
            }
        }
        assert!(matches!(
            decide_recording_resume!(None => &same, true),
            RecordingResume::Refuse
        ));
    }
}

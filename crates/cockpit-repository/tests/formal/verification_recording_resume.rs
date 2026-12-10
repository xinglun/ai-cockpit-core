use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/verification_recording_resume_rule.rs"]
mod rule;
use rule::{RecordingResume, decide_recording_resume};

verus! {
    #[verifier::external_type_specification]
    struct ExRecordingResume(RecordingResume);

    fn classify(exact_intent: bool, selected: bool) -> (route: RecordingResume)
        ensures
            !exact_intent ==> matches!(route, RecordingResume::Refuse),
            exact_intent && !selected ==> matches!(route, RecordingResume::RestoreSameGeneration),
            exact_intent && selected ==> matches!(route, RecordingResume::ReleaseSelected),
    {
        decide_recording_resume!(exact_intent, selected)
    }

    fn exact_pending_record_preserves_generation_until_selection() {
        let restored = classify(true, false);
        let selected = classify(true, true);
        proof {
            assert(matches!(restored, RecordingResume::RestoreSameGeneration));
            assert(matches!(selected, RecordingResume::ReleaseSelected));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn another_attempt_cannot_release_the_selected_generation() {
        let rejected = classify(false, true);
        proof {
            assert(matches!(rejected, RecordingResume::ReleaseSelected));
        }
    }
}

fn main() {}

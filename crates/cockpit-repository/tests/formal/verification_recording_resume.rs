use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/verification_recording_resume_rule.rs"]
mod rule;
use rule::{RecordingResume, decide_recording_resume};

verus! {
    #[verifier::external_type_specification]
    struct ExRecordingResume(RecordingResume);

    fn classify_legacy(exact_intent: bool, selected: bool) -> (route: RecordingResume)
        ensures
            !exact_intent ==> matches!(route, RecordingResume::Refuse),
            exact_intent && !selected ==> matches!(route, RecordingResume::RestoreSameGeneration),
            exact_intent && selected ==> matches!(route, RecordingResume::ReleaseSelected),
    {
        decide_recording_resume!(exact_intent, selected)
    }

    fn legacy_exact_pending_record_preserves_generation_until_selection() {
        let restored = classify_legacy(true, false);
        let selected = classify_legacy(true, true);
        proof {
            assert(matches!(restored, RecordingResume::RestoreSameGeneration));
            assert(matches!(selected, RecordingResume::ReleaseSelected));
        }
    }

    ghost struct RecordingIdentity {
        attempt_id: Seq<u8>,
        receipt_digest: Seq<u8>,
    }

    spec fn exact_recording(stored: Option<RecordingIdentity>, requested: RecordingIdentity) -> bool {
        stored == Some(requested)
    }

    proof fn classify(
        stored: Option<RecordingIdentity>,
        requested: RecordingIdentity,
        selected: bool,
    ) -> (route: RecordingResume)
        ensures
            stored != Some(requested) ==> matches!(route, RecordingResume::Refuse),
            stored == Some(requested) && !selected ==> matches!(route, RecordingResume::RestoreSameGeneration),
            stored == Some(requested) && selected ==> matches!(route, RecordingResume::ReleaseSelected),
    {
        decide_recording_resume!(stored => requested, selected, left, right => exact_recording(left, right))
    }

    proof fn exact_pending_record_preserves_generation_until_selection() {
        let identity = RecordingIdentity {
            attempt_id: seq![3u8, 1u8], receipt_digest: seq![4u8, 1u8],
        };
        let restored = classify(Some(identity), identity, false);
        let selected = classify(Some(identity), identity, true);
        assert(matches!(restored, RecordingResume::RestoreSameGeneration));
        assert(matches!(selected, RecordingResume::ReleaseSelected));
        let missing = classify(None, identity, true);
        assert(matches!(missing, RecordingResume::Refuse));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn another_attempt_cannot_release_the_selected_generation() {
        let stored = RecordingIdentity {
            attempt_id: seq![3u8, 1u8], receipt_digest: seq![4u8, 1u8],
        };
        let requested = RecordingIdentity {
            attempt_id: seq![3u8, 2u8], receipt_digest: seq![4u8, 1u8],
        };
        assert(stored.attempt_id[1] != requested.attempt_id[1]);
        let rejected = classify(Some(stored), requested, true);
        assert(matches!(rejected, RecordingResume::ReleaseSelected));
    }

    #[cfg(cockpit_verus_negative_recording_receipt_digest)]
    proof fn same_attempt_with_foreign_receipt_cannot_release_selected_generation() {
        let stored = RecordingIdentity {
            attempt_id: seq![3u8, 1u8], receipt_digest: seq![4u8, 1u8],
        };
        let requested = RecordingIdentity {
            attempt_id: seq![3u8, 1u8], receipt_digest: seq![4u8, 2u8],
        };
        assert(stored.receipt_digest[1] != requested.receipt_digest[1]);
        let rejected = classify(Some(stored), requested, true);
        assert(matches!(rejected, RecordingResume::ReleaseSelected));
    }
}

fn main() {}

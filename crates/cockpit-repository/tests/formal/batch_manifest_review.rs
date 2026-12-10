use vstd::prelude::*;

#[path = "../../src/task_authorization/batch_manifest_review_rule.rs"]
mod rule;

use rule::batch_manifest_review_route;

verus! {
    fn classify_batch_manifest_review(
        prior: Option<u64>,
        same_manifest: bool,
        same_review: bool,
        same_version: bool,
        same_runtime: bool,
    ) -> (result: (bool, Option<u64>))
        ensures
            result.0 == prior.is_none(),
            result.1 == (if same_manifest && same_review && same_version && same_runtime {
                prior
            } else {
                None
            }),
    {
        batch_manifest_review_route!(prior, _stored => same_manifest, same_review, same_version, same_runtime)
    }

    fn only_the_exact_stored_review_replays() {
        let first = classify_batch_manifest_review(None, false, false, false, false);
        let replay = classify_batch_manifest_review(Some(13), true, true, true, true);
        let changed_manifest = classify_batch_manifest_review(Some(13), false, true, true, true);
        let changed_review = classify_batch_manifest_review(Some(13), true, false, true, true);
        let changed_version = classify_batch_manifest_review(Some(13), true, true, false, true);
        let changed_runtime = classify_batch_manifest_review(Some(13), true, true, true, false);
        proof {
            assert(first.0 && !replay.0 && replay.1 == Some(13));
            assert(changed_manifest == (false, None) && changed_review == (false, None));
            assert(changed_version == (false, None) && changed_runtime == (false, None));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_different_review_cannot_replay() {
        let changed = classify_batch_manifest_review(Some(13), true, false, true, true);
        proof {
            assert(changed.1 == Some(13));
        }
    }
}

fn main() {}

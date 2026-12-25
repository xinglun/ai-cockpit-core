use vstd::prelude::*;

#[path = "../../src/collaboration/coordination_tracking_rule.rs"]
mod rule;

use rule::{may_track_bound_composition, tracking_supervisor_receipt_matches};

verus! {
    fn admit_tracking_after_bound_supervisor_receipt(
        current_registration: bool,
        running_or_unconfirmed: bool,
        needs_tracking: bool,
    ) -> (allowed: bool)
        ensures
            allowed <==> (current_registration && running_or_unconfirmed && needs_tracking),
            allowed ==> current_registration && running_or_unconfirmed && needs_tracking,
    {
        may_track_bound_composition!(current_registration, running_or_unconfirmed, needs_tracking)
    }

    struct ProcessIdentity { process_id: u32 }
    struct Verifier { runtime_version: u64, runtime_digest: u64 }
    struct Binding { repository_id: u64, target_sha: u64, verifier: Verifier }
    struct View { attempt_id: u64, binding: Binding }
    struct Receipt {
        schema_version: u32,
        attempt_id: u64,
        run_nonce: Seq<u8>,
        owner: ProcessIdentity,
        supervisor: ProcessIdentity,
        generation: u64,
        repository_id: u64,
        target_sha: u64,
        runtime_version: u64,
        runtime_digest: u64,
    }

    proof fn tracking_requires_exact_actual_supervisor_receipt(receipt: Receipt, view: View) {
        let nonempty = receipt.run_nonce.len() > 0;
        let allowed = tracking_supervisor_receipt_matches!(receipt, view, nonempty);
        assert(allowed <==> (receipt.schema_version == 1
            && receipt.attempt_id == view.attempt_id
            && receipt.run_nonce.len() > 0
            && receipt.owner.process_id != 0
            && receipt.supervisor.process_id != 0
            && receipt.generation != 0
            && receipt.repository_id == view.binding.repository_id
            && receipt.target_sha == view.binding.target_sha
            && receipt.runtime_version == view.binding.verifier.runtime_version
            && receipt.runtime_digest == view.binding.verifier.runtime_digest));
    }

    enum RecoveryState { Completed, NeverDispatched, Running, StoppedUnknown, Unconfirmed }
    proof fn only_running_or_unconfirmed_current_attempt_can_track(
        current_registration: bool, state: RecoveryState, needs_tracking: bool,
    ) {
        assert(may_track_bound_composition!(
            current_registration, state => RecoveryState::Running, RecoveryState::Unconfirmed,
            needs_tracking
        ) <==> (current_registration && (state is Running || state is Unconfirmed) && needs_tracking));
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_or_completed_composition_cannot_publish_tracking() {
        let stale = admit_tracking_after_bound_supervisor_receipt(false, true, true);
        let completed = admit_tracking_after_bound_supervisor_receipt(true, false, true);
        proof {
            assert(stale || completed);
        }
    }
}

fn main() {}

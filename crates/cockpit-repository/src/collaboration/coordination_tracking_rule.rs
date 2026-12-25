macro_rules! may_track_bound_composition {
    ($current_registration:expr, $state:expr => $running:path, $unconfirmed:path, $needs_tracking:expr) => {
        may_track_bound_composition!(
            $current_registration,
            matches!($state, $running | $unconfirmed),
            $needs_tracking
        )
    };
    ($current_registration:expr, $running_or_unconfirmed:expr, $needs_tracking:expr) => {
        $current_registration && $running_or_unconfirmed && $needs_tracking
    };
}

macro_rules! tracking_supervisor_receipt_matches {
    ($receipt:expr, $view:expr, $nonempty:expr) => {
        $receipt.schema_version == 1
            && $receipt.attempt_id == $view.attempt_id
            && $nonempty
            && $receipt.owner.process_id != 0
            && $receipt.supervisor.process_id != 0
            && $receipt.generation != 0
            && $receipt.repository_id == $view.binding.repository_id
            && $receipt.target_sha == $view.binding.target_sha
            && $receipt.runtime_version == $view.binding.verifier.runtime_version
            && $receipt.runtime_digest == $view.binding.verifier.runtime_digest
    };
    ($receipt:expr, $view:expr) => {
        tracking_supervisor_receipt_matches!($receipt, $view, !$receipt.run_nonce.is_empty())
    };
}

pub(super) use {may_track_bound_composition, tracking_supervisor_receipt_matches};

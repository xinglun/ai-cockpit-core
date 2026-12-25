macro_rules! verified_receipt_identity {
    ($head:expr, $expected_head:expr, $manifest:expr, $expected_manifest:expr,
     $state:expr, $confirmed:expr, $changes:expr) => {
        match ($head, $manifest, $state, $changes) {
            (Some(head), Some(manifest), Some(state), Some(changes)) => {
                head == $expected_head
                    && manifest == $expected_manifest
                    && state == $confirmed
                    && changes > 0
            }
            _ => false,
        }
    };
}

macro_rules! exact_full_fallback_binding {
    ($expected_base:expr, $observed_base:expr, $time_remaining:expr) => {
        $expected_base == $observed_base && $time_remaining
    };
}

macro_rules! ordinary_uncontracted_route {
    ($stage:expr, $event:expr, $risk:expr, $pr:expr, $merge:expr, $allowed:expr,
     $contract_path:expr, $contract_digest:expr, $development:expr) => {
        match $event {
            Some(event) => {
                (($stage == $pr.0 && event == $pr.1) || ($stage == $merge.0 && event == $merge.1))
                    && ($risk == $allowed.0 || $risk == $allowed.1 || $risk == $allowed.2)
                    && !$contract_path
                    && !$contract_digest
                    && !$development
            }
            None => false,
        }
    };
}

pub(super) use {
    exact_full_fallback_binding, ordinary_uncontracted_route, verified_receipt_identity,
};

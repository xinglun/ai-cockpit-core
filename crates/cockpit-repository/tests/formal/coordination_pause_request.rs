use vstd::prelude::*;

#[path = "../../src/coordination_pause_request_rule.rs"]
mod rule;
use rule::{PauseRequestEntry, pause_request_entry, pause_request_intent_matches};

verus! {
    #[verifier::external_type_specification]
    struct PauseRequestEntrySpec(PauseRequestEntry);

    fn ordinary_pause_request_admission(
        supplied_intent: u8,
        safe_pause_intent: u8,
        initial_requested: bool,
        composition_reconciliation_id: bool,
        composition_tracking_id: bool,
    ) -> (admitted: bool)
        ensures
            admitted <==> (
                supplied_intent == safe_pause_intent && initial_requested &&
                !composition_reconciliation_id && !composition_tracking_id
            ),
            !initial_requested || composition_reconciliation_id || composition_tracking_id
                ==> !admitted,
    {
        pause_request_intent_matches!(supplied_intent, safe_pause_intent)
            && matches!(
                pause_request_entry!(
                    initial_requested, composition_reconciliation_id, composition_tracking_id
                ),
                PauseRequestEntry::Ordinary
            )
    }

    #[cfg(cockpit_verus_negative)]
    fn ordinary_pause_cannot_use_confirmed_composition_id() {
        let admitted = ordinary_pause_request_admission(1, 1, true, true, false);
        proof {
            assert(admitted);
        }
    }
}

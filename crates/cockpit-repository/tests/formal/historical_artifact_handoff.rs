use vstd::prelude::*;

#[path = "../../src/archived_reopen/artifact_handoff_rule.rs"]
mod artifact_handoff_rule;
use artifact_handoff_rule::historical_artifact_reusable;

verus! {
    proof fn exact_historical_custody_requires_all_independent_bindings(
        same_work_item: bool,
        same_operation: bool,
        same_content: bool,
    ) {
        let historical = historical_artifact_reusable!(same_work_item, same_operation, same_content);
        if historical {
            assert(same_work_item && same_operation && same_content);
        }
        if same_work_item && same_operation && same_content {
            assert(historical);
        }
    }

    #[cfg(cockpit_verus_negative)]
    proof fn historical_packet_with_wrong_operation_cannot_be_reused() {
        let allowed = historical_artifact_reusable!(true, false, true);
        assert(allowed);
    }

    #[cfg(cockpit_verus_negative_handoff_content)]
    proof fn changed_historical_packet_cannot_be_reused() {
        let allowed = historical_artifact_reusable!(true, true, false);
        assert(allowed);
    }

    #[cfg(cockpit_verus_negative_handoff_subject)]
    proof fn different_work_item_packet_cannot_be_reused() {
        let allowed = historical_artifact_reusable!(false, true, true);
        assert(allowed);
    }
}

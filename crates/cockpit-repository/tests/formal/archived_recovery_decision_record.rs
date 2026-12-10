use vstd::prelude::*;

#[path = "../../src/task_authorization/archived_recovery_decision_rule.rs"]
mod rule;
use rule::{
    archived_approval_is_live, archived_decision_binding_is_valid, archived_decision_bytes_match,
    archived_withdrawal_is_bound,
};

verus! {
    fn archived_decision_record_binding(
        is_approval: bool,
        supported_schema: bool,
        matching_digest: bool,
        recorder_present: bool,
        reason_present: bool,
        already_withdrawn: bool,
        no_expiry: bool,
        prior_approval_present: bool,
        published: u64,
        expected: u64,
    ) -> (recorded: bool)
        ensures
            recorded <==> (
                supported_schema && matching_digest && recorder_present && reason_present &&
                (if is_approval { !already_withdrawn } else { no_expiry && prior_approval_present }) &&
                published == expected
            ),
            !matching_digest || published != expected ==> !recorded,
            is_approval && already_withdrawn ==> !recorded,
            !is_approval && !prior_approval_present ==> !recorded,
    {
        archived_decision_binding_is_valid!(
            supported_schema, matching_digest, recorder_present, reason_present
        ) && (if is_approval {
            archived_approval_is_live!(already_withdrawn)
        } else {
            archived_withdrawal_is_bound!(no_expiry, prior_approval_present)
        }) && archived_decision_bytes_match!(published, expected)
    }

    #[cfg(cockpit_verus_negative)]
    fn withdrawal_without_exact_approval_must_not_be_recorded() {
        let recorded = archived_decision_record_binding(
            false, true, true, true, true, false, true, false, 1, 1
        );
        proof {
            assert(recorded);
        }
    }
}

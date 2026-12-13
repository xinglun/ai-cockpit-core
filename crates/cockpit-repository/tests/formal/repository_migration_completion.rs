use vstd::prelude::*;

#[path = "../../src/repository_facade/migration_completion_rule.rs"]
mod rule;
use rule::{is_recorded_migration_member, may_finish_migration, may_resume_migration};

verus! {
    fn only_exact_intent_and_receipt_may_clear_pending(intent: bool, receipt: bool) -> (allowed: bool)
        ensures allowed <==> (intent && receipt),
    {
        may_finish_migration!(intent, receipt)
    }

    fn accepts_only_exact_before_or_the_next_exact_after(before: bool, next: bool, after: bool) -> (allowed: bool)
        ensures allowed <==> (before || (next && after)),
    {
        is_recorded_migration_member!(before, next, after)
    }

    fn needs_independent_original_approval_and_matching_pending_pointer(original: bool, pointer: bool) -> (allowed: bool)
        ensures allowed <==> (original && pointer),
    {
        may_resume_migration!(original, pointer)
    }

    #[cfg(cockpit_verus_negative_migration_approval)]
    proof fn pending_pointer_cannot_issue_original_authority() {
        assert(may_resume_migration!(false, true));
    }

    #[cfg(cockpit_verus_negative_migration_prefix)]
    proof fn future_member_cannot_authenticate_an_out_of_order_snapshot() {
        assert(is_recorded_migration_member!(false, false, true));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn metadata_without_a_receipt_cannot_clear_pending() {
        assert(may_finish_migration!(true, false));
    }
}

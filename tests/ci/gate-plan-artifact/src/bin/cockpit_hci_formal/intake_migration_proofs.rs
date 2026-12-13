use super::*;

pub(super) const REPOSITORY_MIGRATION_COMPLETION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/repository_migration_completion.rs",
    positive: "repository_migration_completion::only_exact_intent_and_receipt_may_clear_pending",
    negative: "repository_migration_completion::metadata_without_a_receipt_cannot_clear_pending",
    assertion: "assert(may_finish_migration!(true, false))",
};
pub(super) const REPOSITORY_MIGRATION_PREFIX: ProofRegistration = ProofRegistration {
    path: REPOSITORY_MIGRATION_COMPLETION.path,
    positive: "repository_migration_completion::accepts_only_exact_before_or_the_next_exact_after",
    negative: "repository_migration_completion::future_member_cannot_authenticate_an_out_of_order_snapshot",
    assertion: "assert(is_recorded_migration_member!(false, false, true))",
};
pub(super) const REPOSITORY_MIGRATION_ORIGINAL_APPROVAL: ProofRegistration = ProofRegistration {
    path: REPOSITORY_MIGRATION_COMPLETION.path,
    positive: "repository_migration_completion::needs_independent_original_approval_and_matching_pending_pointer",
    negative: "repository_migration_completion::pending_pointer_cannot_issue_original_authority",
    assertion: "assert(may_resume_migration!(false, true))",
};
pub(super) const REPOSITORY_MIGRATION_COMPLETION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/repository_facade/migration_forward.rs",
    "crates/cockpit-repository/src/repository_facade/repository_migration.rs",
    "crates/cockpit-repository/src/repository_facade/migration_completion_rule.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-cli/tests/attach.rs",
];

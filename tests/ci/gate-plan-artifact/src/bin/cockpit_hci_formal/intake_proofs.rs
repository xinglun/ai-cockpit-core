use super::*;

#[path = "intake_observation_proofs.rs"]
mod intake_observation_proofs;
use intake_observation_proofs::{
    ARCHIVE_TERMINAL_OBSERVATION, ARCHIVE_TERMINAL_OBSERVATION_INPUTS, HOSTED_ACTIVE_ADVISORY,
    HOSTED_ACTIVE_ADVISORY_INPUTS, LOCAL_GATE_REPORT_PUBLICATION,
    LOCAL_GATE_REPORT_PUBLICATION_INPUTS, OUTCOME_PUBLICATION_OBSERVATION,
    OUTCOME_PUBLICATION_OBSERVATION_ADDITIONAL_NEGATIVE, OUTCOME_PUBLICATION_OBSERVATION_INPUTS,
    OUTCOME_PUBLICATION_OBSERVATION_NESTED_NEGATIVE, STATUS_PUBLICATION_OBSERVATION,
    STATUS_PUBLICATION_OBSERVATION_INPUTS, VERIFICATION_RECORDING_RESUME,
    VERIFICATION_RECORDING_RESUME_INPUTS, VERIFICATION_RETAINED_GENERATION,
    VERIFICATION_RETAINED_GENERATION_INPUTS,
};
pub(super) use intake_observation_proofs::{
    FINAL_DIMENSIONS_CONTEXT, FINAL_DIMENSIONS_CONTEXT_INPUTS,
};

#[path = "intake_start_cleanup_proofs.rs"]
mod intake_start_cleanup_proofs;
pub(super) use intake_start_cleanup_proofs::{START_CLEANUP, START_CLEANUP_PRODUCERS};

#[path = "intake_migration_proofs.rs"]
mod intake_migration_proofs;
pub(super) use intake_migration_proofs::REPOSITORY_MIGRATION_COMPLETION;
use intake_migration_proofs::{
    REPOSITORY_MIGRATION_COMPLETION_INPUTS, REPOSITORY_MIGRATION_ORIGINAL_APPROVAL,
    REPOSITORY_MIGRATION_PREFIX,
};

#[path = "intake_composition_scope_proofs.rs"]
mod intake_composition_scope_proofs;
use intake_composition_scope_proofs::{
    COMPOSITION_REGISTERED_SCOPE, COMPOSITION_REGISTERED_SCOPE_INPUTS,
    COMPOSITION_REGISTERED_SCOPE_UNBOUND, COMPOSITION_TARGET_OBSERVATION,
    COMPOSITION_TARGET_OBSERVATION_INPUTS,
};
pub(super) use intake_composition_scope_proofs::{
    COMPOSITION_SCOPE_CUSTODY, COMPOSITION_SCOPE_CUSTODY_INPUTS, COMPOSITION_SCOPE_HANDOFF,
    COMPOSITION_SCOPE_HANDOFF_INPUTS,
};

#[path = "declared_verification_binding_proof.rs"]
mod declared_verification_binding_proof;
#[path = "intent_alignment_raw_proof.rs"]
mod intent_alignment_raw_proof;
#[path = "lower_hex_proof.rs"]
mod lower_hex_proof;
#[path = "ordinary_execution_outcome_proof.rs"]
mod ordinary_execution_outcome_proof;
#[path = "ordinary_route_metadata_proof.rs"]
mod ordinary_route_metadata_proof;
#[path = "published_predecessor_version_grammar_proof.rs"]
mod published_predecessor_version_grammar_proof;
#[path = "test_finding_plan_identity_proof.rs"]
mod test_finding_plan_identity_proof;
#[path = "verification_environment_prefix_proof.rs"]
mod verification_environment_prefix_proof;
#[path = "verification_input_observation_proof.rs"]
mod verification_input_observation_proof;
#[path = "verification_relative_reference_lexical_proof.rs"]
mod verification_relative_reference_lexical_proof;
#[path = "work_item_intake_proof.rs"]
mod work_item_intake_proof;

#[path = "intake_ci_proofs.rs"]
mod intake_ci_proofs;
use intake_ci_proofs::{
    ASSURANCE, ASSURANCE_INPUTS, COMMITTED_WORKFLOW_RUSTUP_SELECTOR,
    COMMITTED_WORKFLOW_RUSTUP_SELECTOR_INPUTS, CONFIGURED_RULE_REVIEW,
    CONFIGURED_RULE_REVIEW_INPUTS, DECLARED_RULE_REVIEW, DECLARED_RULE_REVIEW_INPUTS, DRAFT,
    DRAFT_SRC, FULL_BUDGET_ADMISSION, FULL_BUDGET_ADMISSION_INPUTS, GIT_CHANGED_DESTINATION,
    GIT_EFFECT, GIT_EFFECT_AUDIT, GIT_EFFECT_AUDIT_SRC, GIT_EFFECT_HOST, GIT_EFFECT_HOST_SRC,
    GIT_EFFECT_SRC, GIT_MOVED_TIP, GIT_RECEIPT_BINDING, GIT_RECEIPT_INPUTS, GIT_SUBMIT,
    GIT_SUBMIT_SRC, GIT_UNCONFIRMED_SEND, HOST_WRITE, HOST_WRITE_SRC, HOSTED_NATIVE_IMPACT_BINDING,
    HOSTED_NATIVE_IMPACT_BINDING_INPUTS, HOSTED_PROOF_IMPACT_OBSERVATION,
    HOSTED_PROOF_IMPACT_OBSERVATION_INPUTS, HOSTED_PROOF_PHASE_COMPLETION,
    HOSTED_PROOF_PHASE_COMPLETION_INPUTS, LEGACY_TIER_REPLAY, LEGACY_TIER_REPLAY_INPUTS,
    LOCAL_CACHE_LEASE, LOCAL_CACHE_LEASE_INPUTS, LOCAL_RULE_SCOPE, LOCAL_RULE_SCOPE_SRC,
    MANAGED_PLAN_SUBJECT, MANAGED_PLAN_SUBJECT_INPUTS, MANAGED_RULE_READBACK,
    MANAGED_RULE_READBACK_SRC, NATIVE_GATE_IMPACT_MEMBERSHIP, NATIVE_PREFLIGHT_EVIDENCE_GAP,
    ORDINARY_RULE_SUBMISSION_SCOPE, ORDINARY_RULE_SUBMISSION_SCOPE_SRC,
    PARALLEL_CANDIDATE_IMPACT_INPUTS, PARALLEL_CANDIDATE_IMPACT_REPORT,
    PARALLEL_CANDIDATE_PRELAUNCH_NEGATIVE, PARALLEL_CANDIDATE_RECEIPT_NEGATIVE,
    PARALLEL_PR_CONFLICT_HANDOFF, PARALLEL_PR_CONFLICT_HANDOFF_INPUTS, PIPE_DEADLINE,
    PIPE_DEADLINE_INPUTS, PROJECT_CERT_KERNEL, PROJECT_CERT_KERNEL_INPUTS, PROJECT_CERT_STALE,
    PROJECT_CERT_UNKNOWN, PUB_CANDIDATE, PUB_INPUTS, PUB_RULE, RELEASE_RECEIPT_CUSTODY,
    RELEASE_RECEIPT_CUSTODY_INPUTS, RELEASE_VERSION_ROUTE, RELEASE_VERSION_ROUTE_INPUTS, RR,
    RR_INPUTS, RULE_AUTHORITY_LINEAGE, RULE_CASES, RULE_CASES_SRC, RULE_CASES_UNEXECUTED,
    RULE_DEST, RULE_DEST_SRC, RULE_ENABLE, RULE_SUPERVISOR_DUPLEX, RULE_SUPERVISOR_DUPLEX_INPUTS,
    RULE_SUPERVISOR_PEER, RULE_SUPERVISOR_PEER_INPUTS, RULE_WRITE, RULE_WRITE_INPUTS,
    RUNTIME_RULE_INPUTS, RUNTIME_RULE_RECORD, SSH_SCOPE, SSH_SCOPE_SRC, STAGED_RULE_REVISION,
    STAGED_RULE_REVISION_INPUTS, STAGED_RULE_SNAPSHOT, STAGED_RULE_SNAPSHOT_INPUTS,
    STAGED_RULE_TREE, STAGED_RULE_TREE_INPUTS, VERIFIED_NO_CHANGE_DEVELOPMENT,
    VERIFIED_NO_CHANGE_DEVELOPMENT_INPUTS, WINDOWS_REPOSITORY_SHARD_RECEIPT,
    WINDOWS_REPOSITORY_SHARD_RECEIPT_INPUTS,
};
pub(super) use intake_ci_proofs::{
    FILE_SIZE_EXIT, FILE_SIZE_NATIVE, FILE_SIZE_NATIVE_GATE, FILE_SIZE_PRODUCERS,
    MANAGED_VERIFICATION_PREREQUISITE, MANAGED_VERIFICATION_PREREQUISITE_INPUTS,
    RULE_TEMPLATE_EXACT_LEAVES, TEST_FINDING_REVIEW_RECORD_INPUTS,
};

#[path = "intake_reopen_proofs.rs"]
mod intake_reopen_proofs;
use intake_reopen_proofs::{
    DELEGATED_SCOPE_PROTECTED_PATHS, DELEGATED_SCOPE_PROTECTED_PATHS_INPUTS,
    FINISH_REOPENED_REPORT_PREDECESSOR, FINISH_REOPENED_REPORT_PREDECESSOR_INPUTS,
    HISTORICAL_ARTIFACT_HANDOFF, HISTORICAL_ARTIFACT_HANDOFF_CONTENT,
    HISTORICAL_ARTIFACT_HANDOFF_INPUTS, HISTORICAL_ARTIFACT_HANDOFF_SUBJECT,
    LEGACY_REOPEN_BOUND_REMOTE, LEGACY_REOPEN_BOUND_REMOTE_INPUTS,
};

#[path = "intake_slot_proofs.rs"]
mod intake_slot_proofs;
use intake_slot_proofs::{
    PARALLEL_SCOPE_OBSERVATION, PARALLEL_SLOT_ADMISSION, PARALLEL_SLOT_AUTHORITY,
    PARALLEL_SLOT_BORROWED_ACTION_NEGATIVE, PARALLEL_SLOT_OLD_LEASE_NEGATIVE,
    PARALLEL_SLOT_PENDING_RECOVERY_NEGATIVE, PARALLEL_SLOT_QUARANTINE,
    PARALLEL_SLOT_QUARANTINE_ADDITIONAL_NEGATIVE, PARALLEL_SLOT_QUARANTINE_DUPLICATE_NEGATIVE,
    PARALLEL_SLOT_QUARANTINE_INPUTS, PARALLEL_SLOT_QUARANTINE_OBSERVATION_NEGATIVE,
    PARALLEL_SLOT_SCOPE_HELD_NEGATIVE, SHARED_PARALLEL_SLOT_PUBLICATION,
    SHARED_PARALLEL_SLOT_STORE, SHARED_PARALLEL_SLOT_STORE_INPUTS,
};
pub(super) use intake_slot_proofs::{
    PARALLEL_SCOPE_OBSERVATION_INPUTS, PARALLEL_SLOT_ADMISSION_INPUTS,
    PARALLEL_SLOT_AUTHORITY_INPUTS,
};

pub(super) const FIRST_SOURCE_RELEASE_PUBLIC_RERUN: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/first_source_release_public_rerun.rs",
    positive: "first_source_release_public_rerun::public_install_rerun",
    negative: "first_source_release_public_rerun::partial_bound_progress_can_start_a_fresh_install",
    assertion: "assert(route is Fresh)",
};

pub(super) const RESERVATION_LIFETIME: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/reservation_lifetime.rs",
    positive: "reservation_lifetime::committed_release_cannot_reopen_the_id",
    negative: "reservation_lifetime::consumed_id_is_reusable",
    assertion: "assert(route.0)",
};
pub(super) const ENVIRONMENT_DRIFT_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/environment_drift_record.rs",
    positive: "environment_drift_record::record_route",
    negative: "environment_drift_record::unchanged_environment_must_not_append_another_event",
    assertion: "assert(route.0)",
};
pub(super) const ENVIRONMENT_DRIFT_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/environment_drift_record_rule.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/tests/coordination_store.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/canonical_tool_contract_tests.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-mcp/tests/collaboration_rpc.rs",
];
pub(super) const PROCESS_CLEANUP_PROJECTION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/process_cleanup_projection.rs",
    positive: "process_cleanup_projection::may_update_current_entry",
    negative: "process_cleanup_projection::wrong_node_must_not_be_marked_reaped",
    assertion: "assert(allowed)",
};
const ARCHIVED_PROCESS_OWNER_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PROCESS_CLEANUP_PROJECTION.path,
    positive: "process_cleanup_projection::may_contact_owner",
    negative: "process_cleanup_projection::archived_record_with_current_grant_cannot_contact_owner",
    assertion: "assert(allowed)",
};
pub(super) const PROCESS_CLEANUP_INPUTS: &[&str] = &[
    "crates/cockpit-cli/tests/support/parallel_finish_timeout.rs",
    "crates/cockpit-repository/src/lifecycle/process_cleanup_projection_rule.rs",
    "crates/cockpit-repository/src/lifecycle/processes.rs",
    "crates/cockpit-verification/src/execution/supervisor_worker.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/tests/usage.rs",
    "crates/cockpit-cli/tests/verify.rs",
];

pub(super) const RETAINED_OWNER_REQUEST: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/retained_owner_request.rs",
    positive: "retained_owner_request::exact_prepared_request_can_publish_once",
    negative: "retained_owner_request::unknown_or_finished_request_cannot_publish",
    assertion: "assert(allowed)",
};
pub(super) const RETAINED_OWNER_REQUEST_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/execution/supervisor_worker.rs",
    "crates/cockpit-verification/src/execution/retained_owner_request_rule.rs",
    "crates/cockpit-verification/src/execution/retained_owner_cleanup_tests.rs",
    "crates/cockpit-verification/src/execution/retained_owner_publication_tests.rs",
];

pub(super) const HOSTED_WORKTREE_REMOVAL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/hosted_worktree_removal.rs",
    positive: "hosted_worktree_removal::resume_removal",
    negative: "hosted_worktree_removal::existing_unregistered_path_must_not_be_considered_removed",
    assertion: "assert(route.1)",
};
pub(super) const HOSTED_RECORDED_SNAPSHOT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: HOSTED_WORKTREE_REMOVAL.path,
    positive: "hosted_worktree_removal::recorded_snapshot_admits",
    negative: "hosted_worktree_removal::changed_recorded_snapshot_must_not_authorize_bound_worktree",
    assertion: "assert(admitted)",
};
pub(super) const HOSTED_WORKTREE_REMOVAL_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/hosted_worktree_removal_rule.rs",
    "crates/cockpit-cli/src/hosted_worktree_cleanup.rs",
    "crates/cockpit-cli/tests/hosted_worktree_cleanup.rs",
    "crates/cockpit-cli/tests/hosted_worktree_prepare_interruption.rs",
    "crates/cockpit-cli/src/dispatch/pre_clap_entry.rs",
];

pub(super) const ARCHIVE_RECOVERY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/archive_publication_recovery.rs",
    positive: "archive_publication_recovery::action",
    negative: "archive_publication_recovery::committed_duplicate_cleanup_can_rollback_archive",
    assertion: "assert(selected is RemoveStagedTarget)",
};
pub(super) const ARCHIVE_RECOVERY_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/tests.rs",
    "crates/cockpit-repository/src/repository_facade/archive_recovery_rule.rs",
    "crates/cockpit-repository/src/repository_facade/archive_recovery_rule_table.rs",
    "crates/cockpit-repository/src/repository_facade/active_artifact_recovery.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
    "crates/cockpit-repository/src/retirement_archive.rs",
    "crates/cockpit-repository/src/repository_facade/archive_publication.rs",
];

pub(super) const STRICT_DELEGATED_REOPEN_WITNESS: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/strict_delegated_reopen_witness.rs",
    positive: "strict_delegated_reopen_witness::exact_current_witness_and_approval_before_mutation",
    negative: "strict_delegated_reopen_witness::stale_decision_approval_cannot_authorize_mutation",
    assertion: "assert(accepted)",
};
pub(super) const STRICT_DELEGATED_REOPEN_WITNESS_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/archived_reopen.rs",
    "crates/cockpit-repository/src/archived_reopen/strict_delegated.rs",
    "crates/cockpit-repository/src/archived_reopen/strict_delegated/witness_rule.rs",
    "crates/cockpit-repository/src/archived_reopen/strict_delegated/tests.rs",
    "crates/cockpit-mcp/src/delegated_reopen.rs",
    "crates/cockpit-mcp/tests/delegated_reopen.rs",
    "crates/cockpit-repository/tests/common/synthetic_delegated_reopen.rs",
];
pub(super) const OUTCOME_HOST_IO: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-agent/tests/formal/outcome_host_io.rs",
    positive: "outcome_host_io::accept_only_naturally_completed_output",
    negative: "outcome_host_io::incomplete_output_cannot_confirm_delivery",
    assertion: "assert(step is Complete)",
};
pub(super) const OUTCOME_HOST_IO_INPUTS: &[&str] = &[
    "crates/cockpit-cli/tests/outcome_handoff.rs",
    "crates/cockpit-agent/Cargo.toml",
    "Cargo.lock",
    "crates/cockpit-agent/src/outcome_host_io_rule.rs",
    "crates/cockpit-agent/src/outcome_host_io.rs",
    "crates/cockpit-agent/src/lib.rs",
    "crates/cockpit-agent/tests/outcome_host_command.rs",
    "crates/cockpit-agent/tests/outcome_delivery.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

pub(super) const MATERIAL_CANDIDATE_REPLAY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/material_candidate_replay.rs",
    positive: "material_candidate_replay::published_replay",
    negative: "material_candidate_replay::changed_published_candidate_must_not_replay",
    assertion: "assert(replay)",
};

pub(super) const MATERIAL_CANDIDATE_PRESERVE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/material_candidate_preserve.rs",
    positive: "material_candidate_preserve::preserve_after_capture",
    negative: "material_candidate_preserve::changed_worktree_must_not_be_preserved_as_current",
    assertion: "assert(preserve)",
};

pub(super) const MATERIAL_CANDIDATE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/material_candidate_binding_rule.rs",
    "crates/cockpit-repository/src/material_candidate_freeze.rs",
    "crates/cockpit-cli/tests/material_review.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const MATERIAL_REVIEW_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/material_review_record.rs",
    positive: "material_review_record::first_review_or_stale_replacement_requires_no_current_receipt",
    negative: "material_review_record::current_material_review_can_be_replayed",
    assertion: "assert(current.0)",
};
pub(super) const MATERIAL_REVIEW_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-repository/src/registered_worktree_evidence.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/contract_amendment.rs",
    "crates/cockpit-repository/src/material_review_record_recovery.rs",
    "crates/cockpit-repository/src/material_review_record_recovery_tests.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/material_review.rs",
    "crates/cockpit-repository/src/material_review_record_rule.rs",
    "crates/cockpit-cli/tests/contract_amendment_processes.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const SCOPED_RESOURCE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/scoped_resource_conflict.rs",
    positive: "scoped_resource_conflict::conflict",
    negative: "scoped_resource_conflict::disjoint_claim_is_blocked",
    assertion: "assert(blocked)",
};
pub(super) const PARALLEL_SLOT_IDENTITY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/parallel_slot_identity.rs",
    positive: "parallel_slot_identity::inspect_occupied_slot",
    negative: "parallel_slot_identity::a_delayed_release_can_remove_a_replacement_lease",
    assertion: "assert(allowed)",
};
pub(super) const PARALLEL_SLOT_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/parallel_slot_rule.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/tests/parallel_boundary.rs",
    "crates/cockpit-mcp/tests/collaboration_rpc.rs",
];

pub(super) const CONTRACT_AMENDMENT_SOURCE_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/contract_amendment_source_binding.rs",
    positive: "contract_amendment_source_binding::amendment_source_binding",
    negative: "contract_amendment_source_binding::stale_typed_source_must_not_prepare_amendment",
    assertion: "assert(binding.0 || binding.1)",
};
pub(super) const CONTRACT_AMENDMENT_SOURCE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/contract_amendment.rs",
    "crates/cockpit-repository/src/contract_amendment/source_binding_rule.rs",
    "crates/cockpit-mcp/tests/work_item_amendment_parity.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];
pub(super) const UNPREPARED_START_SCAFFOLD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/unprepared_start_scaffold.rs",
    positive: "unprepared_start_scaffold::scaffold_resume_and_replay",
    negative: "unprepared_start_scaffold::substituted_contract_sources_must_not_resume",
    assertion: "assert(route.1)",
};
pub(super) const UNPREPARED_START_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle/start.rs",
    "crates/cockpit-repository/src/lifecycle/scaffold_start_rule.rs",
    "crates/cockpit-cli/tests/work_item_scaffold.rs",
    "crates/cockpit-mcp/tests/rpc.rs",
    "crates/cockpit-mcp/tests/rpc/verification_execution.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const MATERIAL_CANDIDATE_FIRST_PUBLICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/material_candidate_first_publication.rs",
    positive: "material_candidate_first_publication::persist_first_receipt",
    negative: "material_candidate_first_publication::wrong_custody_must_not_publish_first_receipt",
    assertion: "assert(admitted)",
};
pub(super) const MATERIAL_CANDIDATE_FIRST_PUBLICATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/material_candidate_freeze.rs",
    "crates/cockpit-repository/src/material_candidate_first_publication_rule.rs",
    "crates/cockpit-git/src/local_candidate.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-cli/tests/material_review.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const PREFLIGHT_REVIEW_RECEIPT_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/preflight_review_receipt_binding.rs",
    positive: "preflight_review_receipt_binding::current_review_receipt_binding",
    negative: "preflight_review_receipt_binding::stale_snapshot_is_not_a_current_review_receipt",
    assertion: "assert(bound)",
};
pub(super) const PREFLIGHT_REVIEW_RECEIPT_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/preflight_review_record_rule.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/tests/preflight_review.rs",
    "crates/cockpit-mcp/tests/rpc.rs",
    "crates/cockpit-mcp/tests/rpc/verification_execution.rs",
    "crates/cockpit-mcp/src/lib.rs",
];
pub(super) const ORDINARY_CLEANUP_APPLY_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/ordinary_cleanup_apply_binding.rs",
    positive: "ordinary_cleanup_apply_binding::cleanup_bindings_are_current",
    negative: "ordinary_cleanup_apply_binding::stale_approval_does_not_bind_current_cleanup",
    assertion: "assert(bound || missing || changed_source || changed_revision || withdrawn.1)",
};
pub(super) const ORDINARY_CLEANUP_APPLY_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/lower_hex.rs",
    "crates/cockpit-core/src/lower_hex_rule.rs",
    "crates/cockpit-repository/src/final_effect_authority.rs",
    "crates/cockpit-cli/tests/support/close_handoff.rs",
    "crates/cockpit-repository/tests/ordinary_cleanup.rs",
    "crates/cockpit-cli/tests/support/automatic_absence.rs",
    "crates/cockpit-repository/src/cleanup_recheck.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/authority_termination_startup_rule.rs",
    "crates/cockpit-repository/src/resource_lifecycle/ordinary_cleanup_custody.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
    "crates/cockpit-repository/src/resource_lifecycle/ordinary_cleanup.rs",
    "crates/cockpit-repository/src/resource_lifecycle/ordinary_cleanup_binding_rule.rs",
    "crates/cockpit-cli/tests/lifecycle.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

pub(super) const PREPARED_START_PROGRESS_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PREPARED_START.path,
    positive: PREPARED_START.positive,
    negative: "governance_reachability::an_automatic_self_loop_is_admissible",
    assertion: "assert(progress)",
};

const REGISTRATION_HEAD_SCOPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/registration_head_scope.rs",
    positive: "registration_head_scope::attributable_head_drift_blocks_only_dependent_or_shared_resource",
    negative: "registration_head_scope::drift_on_shared_live_reservation_cannot_be_ignored",
    assertion: "assert(!head_drift_blocks_current_action!(false, false, true))",
};

const REGISTRATION_HEAD_SCOPE_UNOWNED_NEGATIVE: ProofRegistration = ProofRegistration {
    path: REGISTRATION_HEAD_SCOPE.path,
    positive: "registration_head_scope::scoped_drift_never_hides_unowned_unknown_observation",
    negative: "registration_head_scope::unknown_registration_ownership_cannot_admit_unrelated_action",
    assertion: "assert(registration_scope_allows_action!(true, false))",
};

const REGISTRATION_HEAD_SCOPE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/registration_head_scope.rs",
    "crates/cockpit-repository/src/collaboration/registration_head_scope/registration_head_scope_rule.rs",
    "crates/cockpit-repository/tests/collaboration_admission/dependencies_and_outcomes.rs",
    "crates/cockpit-cli/examples/coordination_worktree_processes/acceptance.rs",
];

const DEPENDENCY_CYCLE_PROJECTION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/dependency_cycle_projection.rs",
    positive: "dependency_cycle_projection::revisiting_a_discovered_node_does_not_schedule_more_work",
    negative: "dependency_cycle_projection::revisiting_an_already_seen_node_cannot_schedule_it",
    assertion: "assert(retry.0)",
};

const DEPENDENCY_CYCLE_PROJECTION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/dependency_cycle.rs",
    "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
    "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
    "crates/cockpit-repository/src/collaboration/dependency_cycle_tests.rs",
    "crates/cockpit-repository/tests/collaboration_admission/dependencies_and_outcomes.rs",
    "crates/cockpit-cli/tests/dependency_cycle_consumers.rs",
];

const DEPENDENCY_CYCLE_PROJECTION_ADDITIONAL_NEGATIVE: ProofRegistration = ProofRegistration {
    path: DEPENDENCY_CYCLE_PROJECTION.path,
    positive: DEPENDENCY_CYCLE_PROJECTION.positive,
    negative: "dependency_cycle_projection::an_unrelated_singleton_cannot_be_cycle_blocked",
    assertion: "assert(ordinary)",
};

const UPSTREAM_DEPENDENCY_CYCLE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: DEPENDENCY_CYCLE_PROJECTION.path,
    positive: "dependency_cycle_projection::only_a_consumed_edge_to_a_cycle_reaching_provider_blocks",
    negative: "dependency_cycle_projection::unrelated_or_unselected_consumption_cannot_project_cycle_blocker",
    assertion: "assert(unrelated || unselected)",
};

const FINISH_REPORT_PROTECTION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/finish_report_protection.rs",
    positive: "finish_report_protection::unbound_reports_stop_finish_without_a_journal",
    negative: "finish_report_protection::an_unbound_report_can_be_replaced_without_a_journal",
    assertion: "assert(can_replace)",
};

const PHANTOM_RECOVERY_PROJECTION_NEGATIVE: ProofRegistration = ProofRegistration {
    path: FINISH_REPORT_PROTECTION.path,
    positive: "finish_report_protection::admitting_retry_is_not_publication",
    negative: "finish_report_protection::retry_with_no_outcome_can_claim_publication",
    assertion: "reconciliation_publishes_projection!(true, false)",
};

const FINISH_REPORT_PROTECTION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle/finish_retry_consumption.rs",
    "crates/cockpit-repository/src/lifecycle/finish_retry_consumption_tests.rs",
    "crates/cockpit-repository/src/lifecycle/recovery_admission.rs",
    "crates/cockpit-repository/src/lifecycle/recovery_retry_consumption_tests.rs",
    "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
    "crates/cockpit-repository/src/lifecycle/verification_publication.rs",
    "crates/cockpit-repository/tests/lifecycle_order.rs",
    "crates/cockpit-repository/src/lifecycle/finish.rs",
    "crates/cockpit-repository/src/lifecycle/finish_report_protection_rule.rs",
    "crates/cockpit-repository/tests/closeout_recovery.rs",
    "crates/cockpit-repository/tests/closeout_recovery/configured_finish.rs",
];

const COORDINATION_EGRESS: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_egress.rs",
    positive: "coordination_egress::committed_result_survives_projection_failure",
    negative: "coordination_egress::projection_failure_replaces_committed_receipt",
    assertion: "assert(reply.0 != 42)",
};

const COORDINATION_EGRESS_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/coordination_egress.rs",
    "crates/cockpit-repository/src/coordination_egress_rule.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-cli/src/dispatch/collaboration.rs",
    "crates/cockpit-cli/tests/collaboration_cli.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

const PREPARATORY_PROBE_RETRY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/preparatory_probe_retry.rs",
    positive: "preparatory_probe_retry::retry_requires_complete_success_and_remaining_budget",
    negative: "preparatory_probe_retry::unknown_probe_cannot_retry",
    assertion: "assert(retry)",
};

const PREPARATORY_PROBE_RETRY_INPUTS: &[&str] = &[
    "crates/cockpit-cli/tests/dependency_audit.rs",
    "crates/cockpit-cli/tests/fixtures/dependency_audit_probe.rs",
    "crates/cockpit-cli/src/workspace_package_runner.rs",
    "crates/cockpit-cli/src/workspace_package_runner/probe_tests.rs",
    "crates/cockpit-cli/src/native_gate_execution.rs",
    "crates/cockpit-cli/src/dependency_audit.rs",
    "crates/cockpit-cli/src/dependency_audit/scan_retry_rule.rs",
    "crates/cockpit-agent/src/outcome_host_io.rs",
    "crates/cockpit-agent/src/outcome_host_io_rule.rs",
    "crates/cockpit-agent/src/lib.rs",
];

const EXACT_REVIEW_CLOSE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-agent/tests/formal/exact_review_close.rs",
    positive: "exact_review_close::fresh_observation_never_substitutes_for_head_binding_or_atomic_capability",
    negative: "exact_review_close::an_observation_only_adapter_cannot_acquire_a_close_claim",
    assertion: "assert(unsupported.1)",
};

const EXACT_REVIEW_CLOSE_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/bin/projection_boundary/exact_review_close_binding.rs",
    "crates/cockpit-verification/src/bin/projection_boundary/module_direction.rs",
    "crates/cockpit-verification/src/bin/projection_boundary/reviewed_module_sources.rs",
    "crates/cockpit-protocol/src/superseded_review.rs",
    "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
    "crates/cockpit-agent/src/superseded_review.rs",
    "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
    "crates/cockpit-agent/src/hosted_review_api.rs",
    "crates/cockpit-cli/src/superseded_review.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-repository/src/superseded_review.rs",
    "docs/reference/agent-workflow-provider-operations.md",
    "docs/reference/agent-workflow-provider-operations.ja.md",
    "docs/reference/agent-workflow-provider-operations.zh-CN.md",
];

const EXACT_REVIEW_CLOSE_ADDITIONAL_NEGATIVE: ProofRegistration = ProofRegistration {
    path: EXACT_REVIEW_CLOSE.path,
    positive: EXACT_REVIEW_CLOSE.positive,
    negative: "exact_review_close::a_missing_approved_head_cannot_acquire_a_close_claim",
    assertion: "assert(unbound.1)",
};

const EXACT_REVIEW_CLOSE_MISMATCH_NEGATIVE: ProofRegistration = ProofRegistration {
    path: EXACT_REVIEW_CLOSE.path,
    positive: "exact_review_close::approved_head_binding_requires_exact_current_bytes",
    negative: "exact_review_close::a_different_approved_head_cannot_match_current_bytes",
    assertion: "assert(review_head_matches!(Some(approved), current, exact_head_bytes_equal))",
};

const OUTCOME_DISPATCH_JOURNAL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-agent/tests/formal/outcome_dispatch_journal.rs",
    positive: "outcome_dispatch_journal::dispatch_only_a_fresh_unattempted_segment",
    negative: "outcome_dispatch_journal::a_pending_external_effect_may_be_resent",
    assertion: "assert(matches!(step, DispatchStep::StartNext))",
};

const OUTCOME_DISPATCH_JOURNAL_INPUTS: &[&str] = &[
    "crates/cockpit-agent/src/lib.rs",
    "crates/cockpit-agent/src/outcome_host_io.rs",
    "crates/cockpit-agent/src/outcome_dispatch_journal.rs",
    "crates/cockpit-agent/src/outcome_dispatch_journal_rule.rs",
    "crates/cockpit-agent/tests/outcome_delivery.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/tests/outcome_handoff.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

const OUTCOME_RECEIPT_ROUTE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-agent/tests/formal/outcome_receipt_route.rs",
    positive: "outcome_receipt_route::select_outcome_receipt_route",
    negative: "outcome_receipt_route::return_only_outcome_can_consume_an_untrusted_receipt_prefix",
    assertion: "assert(selection.1.is_some())",
};

const OUTCOME_RECEIPT_ROUTE_INPUTS: &[&str] = &[
    "crates/cockpit-agent/tests/outcome_delivery.rs",
    "crates/cockpit-agent/src/lib.rs",
    "crates/cockpit-agent/src/outcome_receipt_route_rule.rs",
    "crates/cockpit-cli/tests/outcome_handoff.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

const LIFECYCLE_WRITER_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/lifecycle_writer_admission.rs",
    positive: "lifecycle_writer_admission::exhausted_contender_never_enters_writer_or_restarts_waiting",
    negative: "lifecycle_writer_admission::a_held_writer_cannot_become_the_current_owner_on_timeout",
    assertion: "assert(matches!(exhausted, WriterWaitRoute::Proceed))",
};

const LIFECYCLE_WRITER_ADMISSION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/writer_admission_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/writer_admission_tests.rs",
    "crates/cockpit-repository/src/resource_lifecycle.rs",
    "crates/cockpit-repository/src/resource_lifecycle/tests/legacy_source_lock_tests.rs",
];

const LIFECYCLE_WRITER_ADMISSION_ADDITIONAL_NEGATIVE: ProofRegistration = ProofRegistration {
    path: LIFECYCLE_WRITER_ADMISSION.path,
    positive: LIFECYCLE_WRITER_ADMISSION.positive,
    negative: "lifecycle_writer_admission::an_exhausted_budget_cannot_retry_an_occupied_writer",
    assertion: "assert(matches!(exhausted, WriterWaitRoute::Retry))",
};

const WITHDRAWN_ARCHIVE_CLEANUP_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/withdrawn_archive_cleanup_observation.rs",
    positive: "withdrawn_archive_cleanup_observation::archive_cleanup_hold_requires_exact_committed_archive",
    negative: "withdrawn_archive_cleanup_observation::nonmatching_archive_may_be_reported_committed",
    assertion: "observe_exact_cleanup_hold!(false, true)",
};

const WITHDRAWN_ARCHIVE_CLEANUP_OBSERVATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/observation.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/observation_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/tests.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/tests/withdrawn_status.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

const COMPOSITION_EGRESS: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/composition_egress.rs",
    positive: "composition_egress::recorded_execution_and_invocation_refusal_stay_distinct",
    negative: "composition_egress::deferred_cleanup_can_be_reported_as_a_refused_invocation",
    assertion: "assert(matches!(state, CompositionInvocationState::BlockedBeforeExecution))",
};

const COMPOSITION_EGRESS_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/composition_egress.rs",
    "crates/cockpit-repository/src/composition_egress_rule.rs",
    "crates/cockpit-repository/src/composition_egress_tests.rs",
    "crates/cockpit-cli/src/dispatch/collaboration.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-cli/src/main.rs",
];

const FALLBACK_CLEANUP_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/fallback_cleanup_observation.rs",
    positive: "fallback_cleanup_observation::uncertainty_keeps_direct_child_pipe_and_managed_recheck_distinct",
    negative: "fallback_cleanup_observation::directly_reaped_without_managed_recheck_cannot_discharge_forced_stop",
    assertion: "assert(!unknown)",
};

const MANAGED_TIMEOUT_RECONCILIATION: ProofRegistration = ProofRegistration {
    path: FALLBACK_CLEANUP_OBSERVATION.path,
    positive: "fallback_cleanup_observation::only_bound_terminal_descendant_fallback_can_reconcile",
    negative: "fallback_cleanup_observation::another_nodes_stop_cannot_discharge_cleanup_uncertainty",
    assertion: "assert(allowed)",
};

const MANAGED_TIMEOUT_KERNEL: ProofRegistration = ProofRegistration {
    path: FALLBACK_CLEANUP_OBSERVATION.path,
    positive: MANAGED_TIMEOUT_RECONCILIATION.positive,
    negative: "fallback_cleanup_observation::unverified_kernel_supervisor_cannot_discharge_cleanup_uncertainty",
    assertion: "assert(allowed)",
};

const FALLBACK_CLEANUP_OBSERVATION_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/composition/composition_execution_digest_tests.rs",
    "crates/cockpit-verification/src/composition.rs",
    "crates/cockpit-verification/src/timeout_cleanup_reconciliation_rule.rs",
    "crates/cockpit-verification/src/composition/node_dispatch.rs",
    "crates/cockpit-verification/src/composition/recovery_policy.rs",
    "crates/cockpit-verification/src/composition/runner.rs",
    "crates/cockpit-verification/src/execution/native_process.rs",
    "crates/cockpit-verification/src/execution/fallback_cleanup_rule.rs",
    "crates/cockpit-verification/src/execution/supervisor_protocol.rs",
    "crates/cockpit-verification/src/execution/tests.rs",
    "crates/cockpit-verification/src/execution/scheduler.rs",
    "crates/cockpit-cli/src/native_gate_execution.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-verification/src/composition/process_observation.rs",
];

const COMPOSITION_PROTECTIVE_PREDECESSOR: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
    positive: "composition_protective_predecessor::refusal_cannot_displace_retained_cleanup",
    negative: "composition_protective_predecessor::refusal_can_displace_retained_cleanup",
    assertion: "assert(!keep)",
};

const COMPOSITION_PROTECTIVE_PREDECESSOR_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/composition.rs",
    "crates/cockpit-verification/src/composition/node_dispatch.rs",
    "crates/cockpit-verification/src/composition_outcome_rule.rs",
    "crates/cockpit-verification/src/composition/model.rs",
    "crates/cockpit-verification/src/composition/recovery_policy.rs",
    "crates/cockpit-verification/src/composition/composition_parent_tests.rs",
    "crates/cockpit-verification/src/composition/protective_predecessor_rule.rs",
    "crates/cockpit-repository/tests/collaboration_admission.rs",
];

const AUTHORITY_TERMINATION_PENDING_VERIFICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/authority_termination_pending_verification.rs",
    positive: "authority_termination_pending_verification::only_authority_termination_holds_pending_verification_without_repair",
    negative: "authority_termination_pending_verification::ordinary_writer_does_not_share_termination_hold",
    assertion: "assert(competing)",
};

const AUTHORITY_TERMINATION_PENDING_VERIFICATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/authority_termination_startup_rule.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
    "crates/cockpit-cli/src/dispatch/verification.rs",
    "crates/cockpit-cli/tests/verification_pending_withdrawal.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

const VERIFICATION_PENDING_ATTEMPT_HINT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_pending_attempt_hint.rs",
    positive: "verification_pending_attempt_hint::current_exact_recording_is_visible_only_from_the_observation_route",
    negative: "verification_pending_attempt_hint::mismatched_recording_does_not_supply_a_hint",
    assertion: "assert(stale)",
};

const VERIFICATION_PENDING_ATTEMPT_HINT_INPUTS: &[&str] = &[
    "tests/support/native_recovery_output.rs",
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/lifecycle/verification_publication.rs",
    "crates/cockpit-repository/src/lifecycle/verification_pending_hint_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/batch_ledger_publication_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/tests/verification_pending_withdrawal.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish.rs",
];

const PROTECTED_ARCHIVE_SETTLEMENT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/protected_archive_settlement.rs",
    positive: "protected_archive_settlement::settlement_requires_the_original_current_grant_and_exact_custody",
    negative: "protected_archive_settlement::delivery_only_without_the_original_current_grant_may_unlink",
    assertion: "settlement_binding!(false, true)",
};

const PROTECTED_ARCHIVE_SETTLEMENT_INPUTS: &[&str] = &[
    "tests/support/native_recovery_output.rs",
    "crates/cockpit-cli/src/mixed_governance_paired_contract.rs",
    "crates/cockpit-cli/src/mixed_governance_paired_gate.rs",
    "crates/cockpit-cli/src/native_gate_execution.rs",
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/settlement.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/settlement_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/tests.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/archive_transaction/tests/protected_settlement.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-interface/src/interface_description.rs",
];

const RETAINED_VERIFY_INTAKE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/retained_verify_intake.rs",
    positive: "retained_verify_intake::exact_recording_intake_never_falls_through_to_execution",
    negative: "retained_verify_intake::missing_recording_enrollment_cannot_run_standard_verification",
    assertion: "assert(route == Ok(false))",
};

const RETAINED_VERIFY_INTAKE_INPUTS: &[&str] = &[
    "crates/cockpit-interface/src/lib.rs",
    "crates/cockpit-interface/src/recovery_workflow.rs",
    "crates/cockpit-interface/src/recovery_workflow/retained_record_rule.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/verification.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-mcp/src/workflow_intake.rs",
];

const CLI_WORKFLOW_SHAPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/cli_workflow_shape.rs",
    positive: "cli_workflow_shape::changed_cli_shape_requires_reviewed_baseline_and_exact_evidence",
    negative: "cli_workflow_shape::changed_shape_without_proof_cannot_use_legacy_fallback",
    assertion: "assert(allowed)",
};

const CLI_WORKFLOW_SHAPE_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/repository_gate_inventory.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/cli_workflow_inventory.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/cli_workflow_legacy_shapes.tsv",
    "crates/cockpit-cli/src/repository_gate_inventory/cli_workflow_shape_rule.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/tests/repository_manifest_source_facts.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/native_gates.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_proofs.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_slot_proofs.rs",
    "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_ci_proofs.rs",
];

const CANDIDATE_PR_BASE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/candidate_pr_base.rs",
    positive: "candidate_pr_base::unobserved_pr_base_never_borrows_the_release_base",
    negative: "candidate_pr_base::missing_pr_evidence_cannot_reuse_release_base",
    assertion: "assert(stages[0] == Some(7u8))",
};

const CANDIDATE_PR_BASE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/tracked_development_base.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/preflight.rs",
    "crates/cockpit-cli/src/repository_gate_inventory/candidate_pr_base_rule.rs",
    "crates/cockpit-git/src/lib.rs",
];

const PREPARED_CHECKPOINT_IDLE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/prepared_checkpoint_idle.rs",
    positive: "prepared_checkpoint_idle::bounded_prepared_checkpoint_failures",
    negative: "prepared_checkpoint_idle::unchanged_exhausted_checkpoint_cannot_retry",
    assertion: "assert(!result.0)",
};

const PREPARED_CHECKPOINT_IDLE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle/checkpoint/prepared_retry_tests.rs",
    "crates/cockpit-repository/src/lifecycle/preflight.rs",
    "crates/cockpit-repository/src/lifecycle/checkpoint/prepared_idle.rs",
    "crates/cockpit-repository/src/lifecycle/checkpoint.rs",
    "crates/cockpit-repository/src/lifecycle/checkpoint/prepared_idle_rule.rs",
    "crates/cockpit-repository/src/lifecycle/start.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-cli/tests/governance_reachability/idle_checkpoint.rs",
    "crates/cockpit-repository/src/status_projection.rs",
];

const PREPARED_START_REACHABLE_RETRY_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PREPARED_START.path,
    positive: PREPARED_START.positive,
    negative: "governance_reachability::a_reachable_automatic_retry_cycle_with_good_alternate_exit_can_pass",
    assertion: "assert(admissible)",
};

const MATERIAL_REVIEW_INTENT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: MATERIAL_REVIEW_RECORD.path,
    positive: "material_review_record::legacy_or_wrong_binding_never_reconstructs_provenance",
    negative: "material_review_record::an_unjournaled_sidecar_can_be_resumed",
    assertion: "assert(legacy.1)",
};

const MATERIAL_REVIEW_TERMINAL_NEGATIVE: ProofRegistration = ProofRegistration {
    path: MATERIAL_REVIEW_RECORD.path,
    positive: "material_review_record::terminal_intent_cleanup",
    negative: "material_review_record::an_unbound_terminal_state_can_clear_the_private_intent",
    assertion: "assert(clear)",
};

const SCENARIO_COVERAGE_COMPLETION_NEGATIVE: ProofRegistration = ProofRegistration {
    path: SCENARIO_COVERAGE_RECORD.path,
    positive: "scenario_coverage_record::pending_required_scene_blocks_high_risk_completion",
    negative: "scenario_coverage_record::an_unverified_required_scene_cannot_complete_high_risk",
    assertion: "assert(!blocked)",
};
const SCENARIO_COVERAGE_PLAN_NEGATIVE: ProofRegistration = ProofRegistration {
    path: SCENARIO_COVERAGE_RECORD.path,
    positive: "scenario_coverage_record::only_the_unverified_required_status_has_the_plan_exception",
    negative: "scenario_coverage_record::a_ready_plan_cannot_excuse_other_errors",
    assertion: "assert(!blocks)",
};

const EVIDENCE_CLASS_PHASE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: EVIDENCE_CLASS_RECORD.path,
    positive: EVIDENCE_CLASS_RECORD.positive,
    negative: "evidence_class_record::a_terminal_marker_blocks_the_early_phase",
    assertion: "assert(early)",
};

const MIXED_GOVERNANCE_FOREIGN_RECEIPT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: MIXED_GOVERNANCE_PUBLICATION.path,
    positive: MIXED_GOVERNANCE_PUBLICATION.positive,
    negative: "mixed_governance_publication::a_foreign_receipt_cannot_complete_summary",
    assertion: "assert(denied.1)",
};

const LOGICAL_RETIREMENT_OTHER_SUBJECT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: LOGICAL_RETIREMENT_COMMIT.path,
    positive: LOGICAL_RETIREMENT_COMMIT.positive,
    negative: "logical_retirement_commit::current_proof_for_another_resource_can_install_an_absent_receipt",
    assertion: "assert(route.0)",
};

const LOGICAL_RETIREMENT_MARKER_ASSIGNMENT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: LOGICAL_RETIREMENT_COMMIT.path,
    positive: "logical_retirement_commit::new_assignment_requires_known_absence_of_exact_marker",
    negative: "logical_retirement_commit::an_observed_exact_marker_does_not_hold_new_assignment",
    assertion: "assert(may_assign)",
};

const PREPARED_RETRY_STATUS_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PREPARED_CHECKPOINT_IDLE.path,
    positive: "prepared_checkpoint_idle::exhausted_prepared_retry_stays_held_on_status",
    negative: "prepared_checkpoint_idle::refreshing_status_cannot_offer_an_exhausted_prepared_retry",
    assertion: "assert(!hold)",
};

const PREPARED_RETRY_BUDGET_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PREPARED_CHECKPOINT_IDLE.path,
    positive: PREPARED_CHECKPOINT_IDLE.positive,
    negative: "prepared_checkpoint_idle::repeated_observation_cannot_restore_spent_budget",
    assertion: "assert(result.1 == 1)",
};

const CLI_WORKFLOW_SHAPE_RETIREMENT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: CLI_WORKFLOW_SHAPE.path,
    positive: CLI_WORKFLOW_SHAPE.positive,
    negative: "cli_workflow_shape::a_present_cli_shape_cannot_be_retired",
    assertion: "assert(retired)",
};

const VERIFIED_TIMEOUT_CLEANUP: ProofRegistration = ProofRegistration {
    path: VERIFICATION_RESTART.path,
    positive: "verification_restart::may_bind_timeout_wait",
    negative: "verification_restart::timeout_with_unknown_cleanup_can_bind",
    assertion: "assert(bound)",
};

const VERIFIED_TIMEOUT_WAIT: ProofRegistration = ProofRegistration {
    path: VERIFICATION_RESTART.path,
    positive: "verification_restart::may_bind_timeout_wait",
    negative: "verification_restart::timeout_without_native_wait_can_bind",
    assertion: "assert(bound)",
};

const START_CLEANUP_BUDGET_NEGATIVE: ProofRegistration = ProofRegistration {
    path: START_CLEANUP.path,
    positive: "start_cleanup_discovery::expired_observation_cannot_spawn",
    negative: "start_cleanup_discovery::expired_observation_can_spawn",
    assertion: "assert(can_spawn || matches!(visit, PageVisit::Continue))",
};

const START_CLEANUP_LOCKED_NAMESPACE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: START_CLEANUP.path,
    positive: "start_cleanup_discovery::cleanup_scan_respects_locked_namespace",
    negative: "start_cleanup_discovery::stale_or_expired_namespace_can_be_read",
    assertion: "assert(changed || expired)",
};

const ORDINARY_CLEANUP_ABSENCE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: ORDINARY_CLEANUP_APPLY_BINDING.path,
    positive: "ordinary_cleanup_apply_binding::only_exact_proven_absence_may_produce_the_observation_receipt",
    negative: "ordinary_cleanup_apply_binding::partial_absence_or_unbound_authority_cannot_be_recorded_as_complete",
    assertion: "assert(partial || unbound || writer_busy)",
};

const ORDINARY_CLEANUP_DRAFT_NEGATIVE: ProofRegistration = ProofRegistration {
    path: ORDINARY_CLEANUP_APPLY_BINDING.path,
    positive: "ordinary_cleanup_apply_binding::only_exact_unpublished_names_can_be_skipped",
    negative: "ordinary_cleanup_apply_binding::a_malformed_marker_cannot_hide_a_receipt",
    assertion: "assert(hidden)",
};

const WITHDRAWN_ARCHIVE_CONFIRMED_CLOSE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: WITHDRAWN_ARCHIVE_CLEANUP_OBSERVATION.path,
    positive: WITHDRAWN_ARCHIVE_CLEANUP_OBSERVATION.positive,
    negative: "withdrawn_archive_cleanup_observation::withdrawn_cleanup_without_confirmed_close_may_be_closed",
    assertion: "preserve_withdrawn_archive_close!(true, false, false)",
};

#[path = "intake_negative_registry.rs"]
mod intake_negative_registry;
pub(super) use intake_negative_registry::ADDITIONAL_NEGATIVES;

pub(super) const LEGACY_CLOSEOUT_ROOT_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/legacy_closeout_root_record.rs",
    positive: "legacy_closeout_root_record::exact_registered_source",
    negative: "legacy_closeout_root_record::wrong_source_snapshot_must_not_authorize_legacy_root",
    assertion: "assert(admitted)",
};
pub(super) const LEGACY_CLOSEOUT_ROOT_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/legacy_closeout_source.rs",
    "crates/cockpit-repository/src/legacy_closeout_root_record_rule.rs",
    "crates/cockpit-mcp/tests/legacy_closeout_source.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const ACTIVATION_RECOVERY_DECISION_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/activation_recovery_decision_binding.rs",
    positive: "activation_recovery_decision_binding::activation_recovery_decision_binding",
    negative: "activation_recovery_decision_binding::old_response_does_not_bind_current_activation_recovery",
    assertion: "assert(bound)",
};
pub(super) const ACTIVATION_RECOVERY_DECISION_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/contract_amendment/activation_recovery.rs",
    "crates/cockpit-repository/src/contract_amendment/activation_recovery_decision_rule.rs",
    "crates/cockpit-cli/tests/contract_amendment_processes.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const CHECKLIST_PREPARATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/execution_checklist_preparation.rs",
    positive: "execution_checklist_preparation::project",
    negative: "execution_checklist_preparation::unavailable_manifest_may_project_a_check",
    assertion: "assert(failed is ProjectTrustedChecks)",
};
pub(super) const CHECKLIST_EFFECTIVE_SCOPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/execution_checklist_effective_scope.rs",
    positive: "execution_checklist_effective_scope::scope_selection_preserves_possible_unexcluded_impact",
    negative: "execution_checklist_effective_scope::unknown_exclusion_cannot_drop_possible_impact",
    assertion: "assert(!selected)",
};
pub(super) const CHECKLIST_PREPARATION_GATE: &str = "ci_hci_execution_checklist_preparation";
pub(super) const CHECKLIST_PREPARATION_NATIVE: &str =
    "wi_checklist_reports_invalid_manifest_and_recovers_on_the_original_item_in_cli_and_mcp";
pub(super) const CHECKLIST_PREPARATION_PRODUCERS: &[&str] = &[
    "crates/cockpit-cli/tests/preflight.rs",
    "crates/cockpit-repository/src/execution_checklist.rs",
    "crates/cockpit-repository/src/execution_checklist_preparation_rule.rs",
    "crates/cockpit-repository/src/execution_checklist_gate_preparation.rs",
];

pub(super) const CROSS_CHECKOUT_CLOSEOUT_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/cross_checkout_closeout_binding.rs",
    positive: "cross_checkout_closeout_binding::closeout_source_binding_at_publication",
    negative: "cross_checkout_closeout_binding::changed_provider_cannot_publish_recovered_close",
    assertion: "assert(current)",
};
pub(super) const CROSS_CHECKOUT_CLOSEOUT_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/lifecycle/cross_checkout_closeout.rs",
    "crates/cockpit-repository/src/lifecycle/cross_checkout_source_binding_rule.rs",
    "crates/cockpit-repository/src/lifecycle/cross_checkout_closeout_tests.rs",
    "crates/cockpit-repository/tests/closeout_recovery.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-mcp/tests/closeout_recovery.rs",
];

pub(super) const WORK_ITEM_RETRY_SUMMARY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/work_item_retry_summary.rs",
    positive: "work_item_retry_summary::retry_pending_requires_the_current_admitted_summary_state",
    negative: "work_item_retry_summary::ineligible_finish_can_admit_retry",
    assertion: "assert(ineligible_finish.0)",
};
pub(super) const WORK_ITEM_RETRY_SUMMARY_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/lifecycle/retry.rs",
    "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
    "crates/cockpit-repository/src/lifecycle/successor.rs",
    "crates/cockpit-repository/src/lifecycle/recovery_retry_consumption_tests.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-mcp/tests/rpc.rs",
    "crates/cockpit-mcp/tests/rpc/verification_execution.rs",
];

pub(super) const PUBLISHED_PREDECESSOR_EXIT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-release/tests/formal/published_predecessor_exit.rs",
    positive: "published_predecessor_exit::select_exit",
    negative: "published_predecessor_exit::another_older_release_can_satisfy_n_minus_one",
    assertion: "assert(exit is UseExactPredecessor)",
};
pub(super) const PUBLISHED_PREDECESSOR_GATE: &str = "ci_hci_published_predecessor_exit";
pub(super) const PUBLISHED_PREDECESSOR_NATIVE: &str =
    "formal_routes_reject_stale_explicit_predecessors_and_keep_first_release_distinct";
pub(super) const PUBLISHED_PREDECESSOR_PRODUCERS: &[&str] = &[
    "crates/cockpit-release/src/published_predecessor/mod.rs",
    "crates/cockpit-release/src/published_predecessor/version_rule.rs",
    "crates/cockpit-release/src/published_predecessor/version_parser.rs",
    "crates/cockpit-release/src/published_predecessor/rule.rs",
    "crates/cockpit-release/tests/published_predecessor.rs",
    "crates/cockpit-cli/src/bin/cockpit-release/staged_attempt_artifact.rs",
    "crates/cockpit-cli/src/release_plan_resolution.rs",
    "crates/cockpit-cli/src/release_plan_resolution/source_provider.rs",
    "tests/ci/gate-plan-artifact/src/release_close/public.rs",
    ".github/workflows/release.yml",
    "tests/ci/gate-plan-artifact/src/release_close/intel.rs",
    "tests/ci/gate-plan-artifact/src/release_close.rs",
];

pub(super) const BATCH_OUTCOME_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/batch_outcome_record_route.rs",
    positive: "batch_outcome_record_route::batch_outcome_write_route",
    negative: "batch_outcome_record_route::mismatched_result_cannot_append_after_reserved_attempt",
    assertion: "assert(matches!(route, Ok(BatchOutcomeRecordRoute::Append)))",
};
pub(super) const BATCH_OUTCOME_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/task_authorization/batch_outcome_payload_rule.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/batch_outcome_record_rule.rs",
    "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const COORDINATION_RECOVERY_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_recovery_binding.rs",
    positive: "coordination_recovery_binding::exact_event_and_current_consumer_required_for_recovery",
    negative: "coordination_recovery_binding::mismatched_event_cannot_write_recovery",
    assertion: "assert(allowed)",
};
pub(super) const COORDINATION_RECOVERY_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/coordination_recovery_binding_rule.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/tests/coordination_store.rs",
    "crates/cockpit-repository/tests/coordination_store/recovery_binding.rs",
    "crates/cockpit-mcp/tests/coordination_recover_binding.rs",
];

pub(super) const BATCH_TERMINATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/batch_termination.rs",
    positive: "batch_termination::recorded_termination_cannot_append_twice",
    negative: "batch_termination::a_different_reason_cannot_replay",
    assertion: "assert(changed.1 == Some(13))",
};
pub(super) const BATCH_TERMINATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/batch_termination_rule.rs",
    "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const TEST_FINDING_REVIEW_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/test_finding_review_record.rs",
    positive: "test_finding_review_record::current_test_finding_review_plan",
    negative: "test_finding_review_record::stale_test_plan_does_not_allow_manual_review",
    assertion: "assert(reviewable)",
};
pub(super) const COORDINATION_REGISTRATION_ROUTE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_registration_route.rs",
    positive: "coordination_registration_route::exact_replay_or_strictly_new_generation",
    negative: "coordination_registration_route::different_registration_cannot_replace_same_generation",
    assertion: "assert(route.1)",
};
pub(super) const COORDINATION_REGISTRATION_ROUTE_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/coordination_registration_route_rule.rs",
    "crates/cockpit-repository/tests/coordination_store.rs",
    "crates/cockpit-mcp/tests/collaboration_rpc.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const ARCHIVED_RECOVERY_DECISION_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/archived_recovery_decision_record.rs",
    positive: "archived_recovery_decision_record::archived_decision_record_binding",
    negative: "archived_recovery_decision_record::withdrawal_without_exact_approval_must_not_be_recorded",
    assertion: "assert(recorded)",
};
pub(super) const ARCHIVED_RECOVERY_DECISION_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-repository/tests/archived_reopen.rs",
    "crates/cockpit-protocol/src/task_authorization.rs",
    "crates/cockpit-repository/src/lifecycle/archived_verification_publication.rs",
    "crates/cockpit-repository/src/archived_reopen/strict_delegated/readback.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/archived_recovery_decision_rule.rs",
    "crates/cockpit-repository/tests/common/synthetic_delegated_reopen.rs",
    "crates/cockpit-mcp/tests/delegated_reopen.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const BATCH_INSPECTION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/batch_inspection.rs",
    positive: "batch_inspection::only_reserved_uncertainty_can_be_recorded",
    negative: "batch_inspection::conflicting_inspection_cannot_append",
    assertion: "assert(changed == Ok((true, None)))",
};
pub(super) const BATCH_INSPECTION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/task_authorization/batch_outcome_payload_rule.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/batch_inspection_rule.rs",
    "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const OUTCOME_PUBLICATION_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/outcome_publication_binding.rs",
    positive: "outcome_publication_binding::select_outcome_provider_binding",
    negative: "outcome_publication_binding::a_foreign_repository_must_not_publish_for_a_matching_generation",
    assertion: "assert(binding is Exact)",
};
pub(super) const OUTCOME_PUBLICATION_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/outcome_publication_binding_rule.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-mcp/tests/collaboration_rpc.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const INITIAL_ACTIVATION_SOURCE_SELECTION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/initial_activation_source_selection.rs",
    positive: "initial_activation_source_selection::select_initial_sources",
    negative: "initial_activation_source_selection::incoming_append_cannot_replace_an_existing_source_sequence",
    assertion: "assert(route is SetInitial)",
};
pub(super) const INITIAL_ACTIVATION_SOURCE_SELECTION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle/start.rs",
    "crates/cockpit-repository/src/lifecycle/activation_source_rule.rs",
    "crates/cockpit-cli/tests/governance_reachability.rs",
    "crates/cockpit-mcp/tests/initial_source_activation_boundary.rs",
];

pub(super) const BATCH_MANIFEST_REVIEW: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/batch_manifest_review.rs",
    positive: "batch_manifest_review::only_the_exact_stored_review_replays",
    negative: "batch_manifest_review::a_different_review_cannot_replay",
    assertion: "assert(changed.1 == Some(13))",
};
pub(super) const BATCH_MANIFEST_REVIEW_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/task_authorization.rs",
    "crates/cockpit-repository/src/rule_runtime_attempt_journal/parent_spend.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local.rs",
    "crates/cockpit-core/src/governance/parent_effect_budget/rule.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/batch_manifest_review_rule.rs",
    "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-repository/src/task_authorization/registered_publication_batch.rs",
    "crates/cockpit-repository/tests/task_authorization/registered_publication.rs",
    "crates/cockpit-core/src/governance/parent_effect_budget.rs",
    "crates/cockpit-repository/src/task_authorization/capacity_roster.rs",
];

pub(super) const COORDINATION_IMPACT_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_impact_binding.rs",
    positive: "coordination_impact_binding::admit_reported_impact",
    negative: "coordination_impact_binding::stale_provider_cannot_report_even_with_matching_evidence",
    assertion: "assert(admitted)",
};
pub(super) const COORDINATION_IMPACT_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-repository/tests/coordination_store.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/coordination_impact_binding_rule.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-mcp/tests/coordination_impact_binding.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const COORDINATION_ACKNOWLEDGE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_acknowledge_binding.rs",
    positive: "coordination_acknowledge_binding::acknowledge_exact_pending_request",
    negative: "coordination_acknowledge_binding::stale_request_cannot_be_acknowledged_by_the_new_generation",
    assertion: "assert(admitted)",
};
pub(super) const COORDINATION_ACKNOWLEDGE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/coordination_acknowledge_rule.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-mcp/tests/coordination_acknowledge_binding.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const SINGLE_GRANT_TERMINATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/single_grant_termination.rs",
    positive: "single_grant_termination::classify_single_grant_termination",
    negative: "single_grant_termination::a_foreign_grant_cannot_publish_termination",
    assertion: "assert(route == Ok((true, None)))",
};
pub(super) const SINGLE_GRANT_TERMINATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/single_grant_termination_rule.rs",
    "crates/cockpit-cli/tests/contract_amendment_processes.rs",
    "crates/cockpit-cli/tests/contract_amendment_processes/adapter_and_governance_boundaries.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const HISTORICAL_MATERIAL_FINALIZATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/historical_material_finalization.rs",
    positive: "historical_material_finalization::historical_finalization_guidance_is_held_only_for_unverifiable_archives",
    negative: "historical_material_finalization::unsupported_archive_may_not_receive_finalization_mutation_guidance",
    assertion: "assert(!hold)",
};
pub(super) const HISTORICAL_MATERIAL_FINALIZATION_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/resource_finalization.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/resource_lifecycle.rs",
    "crates/cockpit-repository/src/resource_lifecycle/signed_layout.rs",
    "crates/cockpit-repository/src/resource_lifecycle/ordinary_cleanup.rs",
    "crates/cockpit-repository/src/outcome_render/presentation.rs",
    "crates/cockpit-repository/src/outcome_render/render_tests.rs",
    "crates/cockpit-repository/src/historical_material_finalization_rule.rs",
];

pub(super) const HISTORICAL_OBJECT_PROJECTION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/historical_object_projection.rs",
    positive: "historical_object_projection::staging_admission_requires_all_exact_bounds",
    negative: "historical_object_projection::over_budget_projection_may_continue",
    assertion: "assert(allowed)",
};
pub(super) const HISTORICAL_OBJECT_PROJECTION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/legacy_closeout_source.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-git/src/local_transport.rs",
    "crates/cockpit-repository/src/resource_lifecycle/git_history.rs",
    "crates/cockpit-repository/src/resource_lifecycle/historical_object_projection.rs",
    "crates/cockpit-repository/src/resource_lifecycle/historical_object_projection_rule.rs",
    "crates/cockpit-repository/src/resource_lifecycle/tests/post_merge_sync_tests.rs",
    "crates/cockpit-repository/tests/formal/historical_object_projection.rs",
];

pub(super) const ORDINARY_ARCHIVE_MANIFEST_SHAPE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/ordinary_archive_manifest_shape.rs",
    positive: "ordinary_archive_manifest_shape::admits_only_legacy_or_exact_transport_origin",
    negative: "ordinary_archive_manifest_shape::unknown_additional_metadata_can_be_accepted",
    assertion: "assert(accepted)",
};
pub(super) const ORDINARY_ARCHIVE_MANIFEST_SHAPE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/resource_lifecycle/signed_layout.rs",
    "crates/cockpit-repository/src/resource_lifecycle/signed_layout/archive_manifest_shape_rule.rs",
    "crates/cockpit-repository/src/resource_lifecycle/tests/post_merge_sync_tests.rs",
    "crates/cockpit-repository/src/resource_lifecycle/tests/post_merge_sync_tests/archive_manifest_origin_tests.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
];

pub(super) const HISTORICAL_ARCHIVE_AUTHORITY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/historical_archive_authority.rs",
    positive: "historical_archive_authority::protected_archive_requires_exact_review_and_active_authority",
    negative: "historical_archive_authority::exact_token_allows_a_terminated_historical_grant",
    assertion: "assert(historical_archive_authorized!(true, true, true, true, false))",
};
pub(super) const HISTORICAL_ARCHIVE_AUTHORITY_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/resource_finalization.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/historical_archive.rs",
    "crates/cockpit-repository/src/task_authorization/historical_archive/historical_archive_rule.rs",
    "crates/cockpit-repository/src/resource_lifecycle.rs",
    "crates/cockpit-repository/src/resource_lifecycle/signed_layout.rs",
    "crates/cockpit-repository/src/resource_lifecycle/signed_layout/archived_authority.rs",
    "crates/cockpit-repository/src/resource_lifecycle/signed_layout/archive_manifest_shape_rule.rs",
    "crates/cockpit-repository/src/resource_lifecycle/tests/post_merge_sync_tests.rs",
    "crates/cockpit-repository/src/resource_lifecycle/tests/post_merge_sync_tests/archive_manifest_origin_tests.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/outcome_render/presentation.rs",
    "crates/cockpit-repository/src/outcome_render/render_tests.rs",
    "crates/cockpit-repository/src/status_projection.rs",
];

pub(super) const SUPERVISOR_REGISTRATION_NAME: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/supervisor_registration_name.rs",
    positive: "supervisor_registration_name::portable_encoding_does_not_merge_digest_bytes",
    negative: "supervisor_registration_name::colon_can_remain_in_registration_name",
    assertion: "assert(encoded == b':')",
};

const SUPERVISOR_REGISTRATION_NAME_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_tests.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision/composition_parent_observation_tests.rs",
];

const RETAINED_RESOURCE_HUMAN_CLOSE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/retained_human_close.rs",
    positive: "retained_human_close::retained_close_requires_merged_exact_resource_facts",
    negative: "retained_human_close::missing_merge_or_receipt_cannot_request_retained_close",
    assertion: "assert(unmerged || missing)",
};
const RETAINED_RESOURCE_HUMAN_CLOSE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/retained_human_close_rule.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_close.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/outcome_render/presentation.rs",
    "crates/cockpit-cli/tests/resource_finalization.rs",
];

pub(super) const COMMITTED_CLOSE_OUTCOME_HANDOFF: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/close_outcome_handoff.rs",
    positive: "close_outcome_handoff::receipt_only_is_a_read_only_followup",
    negative: "close_outcome_handoff::a_failed_close_can_be_reported_as_committed",
    assertion: "assert(receipt_only)",
};

const COMMITTED_CLOSE_OUTCOME_HANDOFF_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/close_outcome_handoff_rule.rs",
    "crates/cockpit-cli/tests/closeout_recovery.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
];

pub(super) const QUARANTINED_CLOSE_USAGE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/quarantined_close_usage.rs",
    positive: "quarantined_close_usage::use_live_usage",
    negative: "quarantined_close_usage::quarantined_close_can_reread_live_usage",
    assertion: "assert(use_live || !unbound || !measured)",
};

pub(super) const EXACT_CLOSE_REPLAY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/exact_close_replay.rs",
    positive: "exact_close_replay::replay_exact_close",
    negative: "exact_close_replay::projection_cannot_substitute_for_the_original_archive",
    assertion: "assert(replay)",
};

const EXACT_CLOSE_REPLAY_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/repository_facade/work_item_close.rs",
    "crates/cockpit-repository/src/repository_facade/exact_close_replay_rule.rs",
    "crates/cockpit-repository/src/repository_facade/documentation_projection.rs",
    "crates/cockpit-repository/src/repository_facade/archive_manifest.rs",
    "crates/cockpit-repository/src/historical_compatibility.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/resource_lifecycle/ordinary_cleanup.rs",
    "crates/cockpit-repository/src/usage.rs",
    "crates/cockpit-repository/tests/lifecycle_entry.rs",
];

pub(super) const LOCAL_CLEANUP_POLICY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/local_cleanup_policy.rs",
    positive: "local_cleanup_policy::select_local_cleanup",
    negative: "local_cleanup_policy::uncertain_worktree_authorizes_branch_removal",
    assertion: "assert(step is RemoveBranch)",
};

pub(super) const LOCAL_CLEANUP_POLICY_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/cleanup_policy.rs",
    "crates/cockpit-core/src/cleanup_policy_rule.rs",
    "crates/cockpit-repository/src/resource_lifecycle/ordinary_cleanup.rs",
    "crates/cockpit-agent/tests/cleanup_resume.rs",
];

pub(super) const FULL_FALLBACK_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/full_fallback_admission.rs",
    positive: "full_fallback_admission::admits_exact_live_binding",
    negative: "full_fallback_admission::exact_base_does_not_renew_expired_binding",
    assertion: "assert(admitted)",
};

pub(super) const FULL_FALLBACK_ADMISSION_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/local_repository_gates/hosted_optional_impact.rs",
    "crates/cockpit-cli/src/local_repository_gates/workspace_fallback_partition.rs",
    "crates/cockpit-cli/src/local_repository_gates/ordinary_workspace_lane.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
    "crates/cockpit-cli/src/local_repository_gates/source_policy_revision.rs",
    "crates/cockpit-cli/src/workspace_package_runner/hosted_source_impact.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-cli/src/local_repository_gates/full_fallback_admission.rs",
    "crates/cockpit-cli/src/local_repository_gates/full_fallback_admission/binding_rule.rs",
];

pub(super) const CANDIDATE_VERSION_POLICY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-release/tests/formal/candidate_version_policy.rs",
    positive: "candidate_version_policy::candidate_manifest_preserves_exact_nonempty_version",
    negative: "candidate_version_policy::stale_manifest_cannot_match_target_tag",
    assertion: "assert(admitted)",
};

pub(super) const CANDIDATE_VERSION_POLICY_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/bin/projection_boundary/candidate_version_binding.rs",
    "crates/cockpit-verification/src/bin/projection_boundary/module_direction.rs",
    "crates/cockpit-verification/src/bin/projection_boundary/reviewed_module_sources.rs",
    "crates/cockpit-release/src/version_consistency.rs",
    "crates/cockpit-release/src/version_consistency/candidate_policy.rs",
    "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
    "crates/cockpit-cli/src/candidate_version.rs",
    "crates/cockpit-release/tests/check_version_policy.rs",
];

pub(super) const VERIFICATION_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_admission.rs",
    positive: "verification_admission::exact_verification_binding_requires_all_fields_and_current_trusted_subject",
    negative: "verification_admission::changed_path_cannot_use_original_admission",
    assertion: "assert(admitted)",
};

pub(super) const VERIFICATION_ADMISSION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/verification_admission.rs",
    "crates/cockpit-repository/src/verification_admission_rule.rs",
    "crates/cockpit-repository/src/verification_admission_tests.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle/verification_publication.rs",
    "crates/cockpit-repository/src/resource_lifecycle/signed_layout.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-mcp/src/lib.rs",
];

#[path = "required_checks_proofs.rs"]
mod required_checks_proofs;
use required_checks_proofs::{LOCAL_GATE_STOP, LOCAL_GATE_STOP_INPUTS};

pub(super) const ACTIVATION_PUBLICATION_PREFIX: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/activation_publication_prefix.rs",
    positive: "activation_publication_prefix::select_next_write",
    negative: "activation_publication_prefix::summary_written_before_contract_can_resume",
    assertion: "assert(step.is_some())",
};

pub(super) const PROOF_IMPACT: &[(&str, &ProofRegistration, &[&str])] = &[
    (
        "verificationAdmission",
        &VERIFICATION_ADMISSION,
        VERIFICATION_ADMISSION_INPUTS,
    ),
    (
        "candidateVersionPolicy",
        &CANDIDATE_VERSION_POLICY,
        CANDIDATE_VERSION_POLICY_INPUTS,
    ),
    (
        "fullFallbackAdmission",
        &FULL_FALLBACK_ADMISSION,
        FULL_FALLBACK_ADMISSION_INPUTS,
    ),
    (
        "localCleanupPolicy",
        &LOCAL_CLEANUP_POLICY,
        LOCAL_CLEANUP_POLICY_INPUTS,
    ),
    intake_ci_proofs::ORDINARY_PREFIX_DIAGNOSTIC_ENTRY,
    intake_ci_proofs::LINUX_QUALITY_FANOUT_ENTRY,
    intake_ci_proofs::MANAGED_SUMMARY_WRITE_ENTRY,
    intake_ci_proofs::OBJECT_EXECUTION_DECISION_ENTRY,
    intake_ci_proofs::MANAGED_OBJECT_EFFECT_LIFECYCLE_ENTRY,
    intake_ci_proofs::HOSTED_AGENT_ATTACHMENT_ENTRY,
    intake_ci_proofs::SYNCED_OBJECT_POLICY_ENTRY,
    intake_ci_proofs::OBJECT_SCOPE_POLICY_ENTRY,
    intake_ci_proofs::EVIDENCE_OBSERVATION_ENTRY,
    work_item_intake_proof::ENTRY,
    lower_hex_proof::ENTRY,
    declared_verification_binding_proof::ENTRY,
    verification_input_observation_proof::ENTRY,
    verification_relative_reference_lexical_proof::ENTRY,
    verification_environment_prefix_proof::ENTRY,
    published_predecessor_version_grammar_proof::ENTRY,
    intent_alignment_raw_proof::ENTRY,
    test_finding_plan_identity_proof::ENTRY,
    ordinary_execution_outcome_proof::ENTRY,
    ordinary_route_metadata_proof::ENTRY,
    ("configuredSshScope", &SSH_SCOPE, SSH_SCOPE_SRC),
    (
        "managedRuleReadback",
        &MANAGED_RULE_READBACK,
        MANAGED_RULE_READBACK_SRC,
    ),
    (
        "legacyTierReplay",
        &LEGACY_TIER_REPLAY,
        LEGACY_TIER_REPLAY_INPUTS,
    ),
    ("governanceAssurance", &ASSURANCE, ASSURANCE_INPUTS),
    ("governanceRuleEnable", &RULE_ENABLE, ASSURANCE_INPUTS),
    ("governanceRuleWrite", &RULE_WRITE, RULE_WRITE_INPUTS),
    intake_ci_proofs::BRANCH_PUBLICATION_ENTRY,
    intake_ci_proofs::EXECUTABLE_LINK_ENTRY,
    intake_ci_proofs::GATE_ADMISSION_ENTRY,
    (
        "ruleAuthorityLineage",
        &RULE_AUTHORITY_LINEAGE,
        RULE_WRITE_INPUTS,
    ),
    ("rulePublication", &PUB_RULE, PUB_INPUTS),
    ("rulePublishCandidate", &PUB_CANDIDATE, PUB_INPUTS),
    (
        "runtimeRuleRecord",
        &RUNTIME_RULE_RECORD,
        RUNTIME_RULE_INPUTS,
    ),
    ("ruleDraft", &DRAFT, DRAFT_SRC),
    (
        "projectRuleCandidateCertificate",
        &PROJECT_CERT_KERNEL,
        PROJECT_CERT_KERNEL_INPUTS,
    ),
    ("gitEffectAuthority", &GIT_EFFECT, GIT_EFFECT_SRC),
    ("gitEffectHost", &GIT_EFFECT_HOST, GIT_EFFECT_HOST_SRC),
    (
        "gitReceiptBinding",
        &GIT_RECEIPT_BINDING,
        GIT_RECEIPT_INPUTS,
    ),
    ("gitEffectAudit", &GIT_EFFECT_AUDIT, GIT_EFFECT_AUDIT_SRC),
    (
        "ruleSupervisorPeer",
        &RULE_SUPERVISOR_PEER,
        RULE_SUPERVISOR_PEER_INPUTS,
    ),
    (
        "ruleSupervisorDuplex",
        &RULE_SUPERVISOR_DUPLEX,
        RULE_SUPERVISOR_DUPLEX_INPUTS,
    ),
    ("ordinaryGitRuleSubmission", &GIT_SUBMIT, GIT_SUBMIT_SRC),
    (
        "localRuleCandidateScope",
        &LOCAL_RULE_SCOPE,
        LOCAL_RULE_SCOPE_SRC,
    ),
    (
        "ordinaryRuleSubmissionScope",
        &ORDINARY_RULE_SUBMISSION_SCOPE,
        ORDINARY_RULE_SUBMISSION_SCOPE_SRC,
    ),
    ("protectedHostWrite", &HOST_WRITE, HOST_WRITE_SRC),
    ("remoteRuleTip", &RR, RR_INPUTS),
    ("terminalPipeDeadline", &PIPE_DEADLINE, PIPE_DEADLINE_INPUTS),
    (
        "localCacheLease",
        &LOCAL_CACHE_LEASE,
        LOCAL_CACHE_LEASE_INPUTS,
    ),
    (
        "configuredRuleReview",
        &CONFIGURED_RULE_REVIEW,
        CONFIGURED_RULE_REVIEW_INPUTS,
    ),
    (
        "declaredRuleReview",
        &DECLARED_RULE_REVIEW,
        DECLARED_RULE_REVIEW_INPUTS,
    ),
    (
        "isolatedStagedRuleTree",
        &STAGED_RULE_TREE,
        STAGED_RULE_TREE_INPUTS,
    ),
    (
        "isolatedStagedRuleSnapshot",
        &STAGED_RULE_SNAPSHOT,
        STAGED_RULE_SNAPSHOT_INPUTS,
    ),
    (
        "isolatedStagedRuleRevision",
        &STAGED_RULE_REVISION,
        STAGED_RULE_REVISION_INPUTS,
    ),
    (
        "managedRulePlanSubject",
        &MANAGED_PLAN_SUBJECT,
        MANAGED_PLAN_SUBJECT_INPUTS,
    ),
    ("projectRuleAcceptanceCases", &RULE_CASES, RULE_CASES_SRC),
    ("managedRulePushDestination", &RULE_DEST, RULE_DEST_SRC),
    (
        "sharedParallelSlotStore",
        &SHARED_PARALLEL_SLOT_STORE,
        SHARED_PARALLEL_SLOT_STORE_INPUTS,
    ),
    (
        "fullBudgetAdmission",
        &FULL_BUDGET_ADMISSION,
        FULL_BUDGET_ADMISSION_INPUTS,
    ),
    (
        "windowsRepositoryShardReceipt",
        &WINDOWS_REPOSITORY_SHARD_RECEIPT,
        WINDOWS_REPOSITORY_SHARD_RECEIPT_INPUTS,
    ),
    (
        "committedCloseOutcomeHandoff",
        &COMMITTED_CLOSE_OUTCOME_HANDOFF,
        COMMITTED_CLOSE_OUTCOME_HANDOFF_INPUTS,
    ),
    (
        "exactCloseReplay",
        &EXACT_CLOSE_REPLAY,
        EXACT_CLOSE_REPLAY_INPUTS,
    ),
    (
        "supervisorRegistrationName",
        &SUPERVISOR_REGISTRATION_NAME,
        SUPERVISOR_REGISTRATION_NAME_INPUTS,
    ),
    (
        "retainedResourceHumanClose",
        &RETAINED_RESOURCE_HUMAN_CLOSE,
        RETAINED_RESOURCE_HUMAN_CLOSE_INPUTS,
    ),
    (
        "reservationLifetime",
        &RESERVATION_LIFETIME,
        &[
            "crates/cockpit-repository/src/coordination_store.rs",
            "crates/cockpit-repository/src/reservation_lifetime_rule.rs",
            "crates/cockpit-repository/tests/coordination_store.rs",
        ],
    ),
    ("outcomeHostIo", &OUTCOME_HOST_IO, OUTCOME_HOST_IO_INPUTS),
    (
        "environmentDriftRecord",
        &ENVIRONMENT_DRIFT_RECORD,
        ENVIRONMENT_DRIFT_INPUTS,
    ),
    (
        "processCleanupProjection",
        &PROCESS_CLEANUP_PROJECTION,
        PROCESS_CLEANUP_INPUTS,
    ),
    (
        "batchManifestReview",
        &BATCH_MANIFEST_REVIEW,
        BATCH_MANIFEST_REVIEW_INPUTS,
    ),
    (
        "ordinaryVerificationReuse",
        &ORDINARY_VERIFICATION_REUSE,
        ORDINARY_VERIFICATION_REUSE_INPUTS,
    ),
    (
        "acceptanceControlBinding",
        &ACCEPTANCE_CONTROL_BINDING,
        ACCEPTANCE_CONTROL_BINDING_INPUTS,
    ),
    (
        "mixedGovernancePublication",
        &MIXED_GOVERNANCE_PUBLICATION,
        MIXED_GOVERNANCE_PUBLICATION_INPUTS,
    ),
    (
        "supersedeRecoveryBinding",
        &SUPERSEDE_RECOVERY_BINDING,
        SUPERSEDE_RECOVERY_BINDING_INPUTS,
    ),
    (
        "successorProjectionMember",
        &SUCCESSOR_PROJECTION_MEMBER,
        SUCCESSOR_PROJECTION_MEMBER_INPUTS,
    ),
    (
        "legacyCloseoutExtensionRecord",
        &LEGACY_CLOSEOUT_EXTENSION_RECORD,
        LEGACY_CLOSEOUT_EXTENSION_RECORD_INPUTS,
    ),
    (
        "coordinationTrackingBinding",
        &COORDINATION_TRACKING_BINDING,
        COORDINATION_TRACKING_BINDING_INPUTS,
    ),
    (
        "evidenceClassRecord",
        &EVIDENCE_CLASS_RECORD,
        EVIDENCE_CLASS_RECORD_INPUTS,
    ),
    (
        "intentAlignmentControl",
        &INTENT_ALIGNMENT_CONTROL,
        INTENT_ALIGNMENT_CONTROL_INPUTS,
    ),
    (
        "finalDimensionsContext",
        &FINAL_DIMENSIONS_CONTEXT,
        FINAL_DIMENSIONS_CONTEXT_INPUTS,
    ),
    (
        "coordinationPauseRequest",
        &COORDINATION_PAUSE_REQUEST,
        COORDINATION_PAUSE_REQUEST_INPUTS,
    ),
    (
        "scenarioCoverageRecord",
        &SCENARIO_COVERAGE_RECORD,
        SCENARIO_COVERAGE_RECORD_INPUTS,
    ),
    (
        "hostedHandoffPublication",
        &HOSTED_HANDOFF_PUBLICATION,
        HOSTED_HANDOFF_PUBLICATION_INPUTS,
    ),
    (
        "batchLedgerCommittedRead",
        &BATCH_LEDGER_COMMITTED_READ,
        BATCH_LEDGER_COMMITTED_READ_INPUTS,
    ),
    (
        "initialActivationSourceSelection",
        &INITIAL_ACTIVATION_SOURCE_SELECTION,
        INITIAL_ACTIVATION_SOURCE_SELECTION_INPUTS,
    ),
    (
        "outcomePublicationBinding",
        &OUTCOME_PUBLICATION_BINDING,
        OUTCOME_PUBLICATION_BINDING_INPUTS,
    ),
    (
        "batchInspection",
        &BATCH_INSPECTION,
        BATCH_INSPECTION_INPUTS,
    ),
    (
        "archivedRecoveryDecisionRecord",
        &ARCHIVED_RECOVERY_DECISION_RECORD,
        ARCHIVED_RECOVERY_DECISION_RECORD_INPUTS,
    ),
    (
        "coordinationRegistrationRoute",
        &COORDINATION_REGISTRATION_ROUTE,
        COORDINATION_REGISTRATION_ROUTE_INPUTS,
    ),
    (
        "testFindingReviewRecord",
        &TEST_FINDING_REVIEW_RECORD,
        TEST_FINDING_REVIEW_RECORD_INPUTS,
    ),
    (
        "batchTermination",
        &BATCH_TERMINATION,
        BATCH_TERMINATION_INPUTS,
    ),
    (
        "coordinationRecoveryBinding",
        &COORDINATION_RECOVERY_BINDING,
        COORDINATION_RECOVERY_INPUTS,
    ),
    (
        "singleGrantTermination",
        &SINGLE_GRANT_TERMINATION,
        SINGLE_GRANT_TERMINATION_INPUTS,
    ),
    (
        "coordinationAcknowledge",
        &COORDINATION_ACKNOWLEDGE,
        COORDINATION_ACKNOWLEDGE_INPUTS,
    ),
    (
        "coordinationConfirmedPause",
        &COORDINATION_CONFIRMED_PAUSE,
        COORDINATION_CONFIRMED_PAUSE_INPUTS,
    ),
    (
        "coordinationResume",
        &COORDINATION_RESUME,
        COORDINATION_RESUME_INPUTS,
    ),
    (
        "coordinationImpactBinding",
        &COORDINATION_IMPACT_BINDING,
        COORDINATION_IMPACT_BINDING_INPUTS,
    ),
    (
        "batchOutcomeRecord",
        &BATCH_OUTCOME_RECORD,
        BATCH_OUTCOME_INPUTS,
    ),
    (
        "workItemRetrySummary",
        &WORK_ITEM_RETRY_SUMMARY,
        WORK_ITEM_RETRY_SUMMARY_INPUTS,
    ),
    (
        "selectedLineageRecord",
        &SELECTED_LINEAGE_RECORD,
        SELECTED_LINEAGE_RECORD_INPUTS,
    ),
    (
        "crossCheckoutCloseoutBinding",
        &CROSS_CHECKOUT_CLOSEOUT_BINDING,
        CROSS_CHECKOUT_CLOSEOUT_BINDING_INPUTS,
    ),
    (
        "activationRecoveryDecisionBinding",
        &ACTIVATION_RECOVERY_DECISION_BINDING,
        ACTIVATION_RECOVERY_DECISION_BINDING_INPUTS,
    ),
    (
        "legacyCloseoutRootRecord",
        &LEGACY_CLOSEOUT_ROOT_RECORD,
        LEGACY_CLOSEOUT_ROOT_RECORD_INPUTS,
    ),
    (
        "ordinaryArchiveManifestShape",
        &ORDINARY_ARCHIVE_MANIFEST_SHAPE,
        ORDINARY_ARCHIVE_MANIFEST_SHAPE_INPUTS,
    ),
    (
        "historicalObjectProjection",
        &HISTORICAL_OBJECT_PROJECTION,
        HISTORICAL_OBJECT_PROJECTION_INPUTS,
    ),
    (
        "historicalArchiveAuthority",
        &HISTORICAL_ARCHIVE_AUTHORITY,
        HISTORICAL_ARCHIVE_AUTHORITY_INPUTS,
    ),
    (
        "releaseReceiptCustody",
        &RELEASE_RECEIPT_CUSTODY,
        RELEASE_RECEIPT_CUSTODY_INPUTS,
    ),
    (
        "releaseVersionRoute",
        &RELEASE_VERSION_ROUTE,
        RELEASE_VERSION_ROUTE_INPUTS,
    ),
    (
        "committedWorkflowRustupSelector",
        &COMMITTED_WORKFLOW_RUSTUP_SELECTOR,
        COMMITTED_WORKFLOW_RUSTUP_SELECTOR_INPUTS,
    ),
    (
        "historicalMaterialFinalization",
        &HISTORICAL_MATERIAL_FINALIZATION,
        HISTORICAL_MATERIAL_FINALIZATION_INPUTS,
    ),
    (
        "ordinaryCleanupApplyBinding",
        &ORDINARY_CLEANUP_APPLY_BINDING,
        ORDINARY_CLEANUP_APPLY_BINDING_INPUTS,
    ),
    (
        "preflightReviewReceiptBinding",
        &PREFLIGHT_REVIEW_RECEIPT_BINDING,
        PREFLIGHT_REVIEW_RECEIPT_BINDING_INPUTS,
    ),
    (
        "materialCandidateFirstPublication",
        &MATERIAL_CANDIDATE_FIRST_PUBLICATION,
        MATERIAL_CANDIDATE_FIRST_PUBLICATION_INPUTS,
    ),
    (
        "unpreparedStartScaffold",
        &UNPREPARED_START_SCAFFOLD,
        UNPREPARED_START_INPUTS,
    ),
    (
        "contractAmendmentSourceBinding",
        &CONTRACT_AMENDMENT_SOURCE_BINDING,
        CONTRACT_AMENDMENT_SOURCE_INPUTS,
    ),
    (
        "materialReviewRecord",
        &MATERIAL_REVIEW_RECORD,
        MATERIAL_REVIEW_RECORD_INPUTS,
    ),
    (
        "materialCandidatePreserve",
        &MATERIAL_CANDIDATE_PRESERVE,
        MATERIAL_CANDIDATE_INPUTS,
    ),
    (
        "materialCandidateReplay",
        &MATERIAL_CANDIDATE_REPLAY,
        MATERIAL_CANDIDATE_INPUTS,
    ),
    (
        "strictDelegatedReopenWitness",
        &STRICT_DELEGATED_REOPEN_WITNESS,
        STRICT_DELEGATED_REOPEN_WITNESS_INPUTS,
    ),
    (
        "hostedWorktreeRemoval",
        &HOSTED_WORKTREE_REMOVAL,
        HOSTED_WORKTREE_REMOVAL_INPUTS,
    ),
    (
        "retainedOwnerRequest",
        &RETAINED_OWNER_REQUEST,
        RETAINED_OWNER_REQUEST_INPUTS,
    ),
    (
        "archivePublicationRecovery",
        &ARCHIVE_RECOVERY,
        ARCHIVE_RECOVERY_INPUTS,
    ),
    (
        "scopedResourceConflict",
        &SCOPED_RESOURCE,
        &[
            "crates/cockpit-repository/src/resource_claim_rule.rs",
            "crates/cockpit-repository/src/coordination_store.rs",
            "crates/cockpit-repository/src/collaboration.rs",
            "crates/cockpit-repository/tests/coordination_store.rs",
            "crates/cockpit-repository/src/composition_scope_store.rs",
        ],
    ),
    (
        "resourceQuarantineProjection",
        &RESOURCE_QUARANTINE_PROJECTION,
        RESOURCE_QUARANTINE_PROJECTION_INPUTS,
    ),
    (
        "logicalRetirementVerification",
        &LOGICAL_RETIREMENT_VERIFICATION,
        LOGICAL_RETIREMENT_VERIFICATION_INPUTS,
    ),
    (
        "logicalRetirementCommit",
        &LOGICAL_RETIREMENT_COMMIT,
        LOGICAL_RETIREMENT_COMMIT_INPUTS,
    ),
    (
        "compositionScopeHandoff",
        &COMPOSITION_SCOPE_HANDOFF,
        COMPOSITION_SCOPE_HANDOFF_INPUTS,
    ),
    (
        "compositionScopeCustody",
        &COMPOSITION_SCOPE_CUSTODY,
        COMPOSITION_SCOPE_CUSTODY_INPUTS,
    ),
    (
        "discoveryBackfillPublication",
        &DISCOVERY_BACKFILL_PUBLICATION,
        DISCOVERY_BACKFILL_PUBLICATION_INPUTS,
    ),
    (
        "compositionLaunchCustody",
        &COMPOSITION_LAUNCH_CUSTODY,
        COMPOSITION_LAUNCH_CUSTODY_PRODUCERS,
    ),
    (
        "compositionBackendAdmission",
        &COMPOSITION_BACKEND_ADMISSION,
        COMPOSITION_BACKEND_ADMISSION_INPUTS,
    ),
    (
        "quarantinedCloseUsage",
        &QUARANTINED_CLOSE_USAGE,
        QUARANTINED_CLOSE_USAGE_PRODUCERS,
    ),
    (
        "startCleanupDiscovery",
        &START_CLEANUP,
        START_CLEANUP_PRODUCERS,
    ),
    (
        "parallelSlotIdentity",
        &PARALLEL_SLOT_IDENTITY,
        PARALLEL_SLOT_PRODUCERS,
    ),
    (
        "executionChecklistPreparation",
        &CHECKLIST_PREPARATION,
        CHECKLIST_PREPARATION_PRODUCERS,
    ),
    (
        "executionChecklistEffectiveScope",
        &CHECKLIST_EFFECTIVE_SCOPE,
        &[
            "crates/cockpit-repository/src/execution_checklist.rs",
            "crates/cockpit-repository/src/execution_checklist_preparation_rule.rs",
            "crates/cockpit-repository/src/execution_checklist_gate_preparation.rs",
            "crates/cockpit-repository/src/repository_facade/scope_compatibility.rs",
            "crates/cockpit-cli/tests/committed_scope_admission.rs",
        ],
    ),
    ("fileSizeExit", &FILE_SIZE_EXIT, FILE_SIZE_PRODUCERS),
    (
        "publishedPredecessorExit",
        &PUBLISHED_PREDECESSOR_EXIT,
        PUBLISHED_PREDECESSOR_PRODUCERS,
    ),
    (
        "preparedStart",
        &PREPARED_START,
        &[
            "crates/cockpit-core/src/governance_reachability.rs",
            "crates/cockpit-repository/src/execution_checklist.rs",
            "crates/cockpit-repository/src/lifecycle.rs",
            "crates/cockpit-repository/src/contract_amendment.rs",
            "crates/cockpit-repository/tests/usage.rs",
            "crates/cockpit-cli/tests/governance_reachability.rs",
            "crates/cockpit-mcp/tests/rpc.rs",
            "crates/cockpit-mcp/tests/rpc/verification_execution.rs",
            "crates/cockpit-core/src/lib.rs",
        ],
    ),
    (
        "hostedNativeImpactBinding",
        &HOSTED_NATIVE_IMPACT_BINDING,
        HOSTED_NATIVE_IMPACT_BINDING_INPUTS,
    ),
    (
        "compositionRegisteredScope",
        &COMPOSITION_REGISTERED_SCOPE,
        COMPOSITION_REGISTERED_SCOPE_INPUTS,
    ),
    (
        "repositoryMigrationCompletion",
        &REPOSITORY_MIGRATION_COMPLETION,
        REPOSITORY_MIGRATION_COMPLETION_INPUTS,
    ),
    (
        "compositionTargetObservation",
        &COMPOSITION_TARGET_OBSERVATION,
        COMPOSITION_TARGET_OBSERVATION_INPUTS,
    ),
    (
        "registrationHeadScope",
        &REGISTRATION_HEAD_SCOPE,
        REGISTRATION_HEAD_SCOPE_INPUTS,
    ),
    (
        "dependencyCycleProjection",
        &DEPENDENCY_CYCLE_PROJECTION,
        DEPENDENCY_CYCLE_PROJECTION_INPUTS,
    ),
    (
        "finishReportProtection",
        &FINISH_REPORT_PROTECTION,
        FINISH_REPORT_PROTECTION_INPUTS,
    ),
    intake_ci_proofs::PROBE_OUTCOME_PUBLICATION_ENTRY,
    intake_ci_proofs::RULE_TEMPLATE_OFFER_ENTRY,
    intake_ci_proofs::AUDIT_FILE_EXPORT_ENTRY,
    intake_ci_proofs::REPEAT_PRIMARY_ATTACHMENT_ENTRY,
    (
        "hostedProofImpactObservation",
        &HOSTED_PROOF_IMPACT_OBSERVATION,
        HOSTED_PROOF_IMPACT_OBSERVATION_INPUTS,
    ),
    (
        "parallelPrConflictHandoff",
        &PARALLEL_PR_CONFLICT_HANDOFF,
        PARALLEL_PR_CONFLICT_HANDOFF_INPUTS,
    ),
    (
        "parallelCandidateImpactReport",
        &PARALLEL_CANDIDATE_IMPACT_REPORT,
        PARALLEL_CANDIDATE_IMPACT_INPUTS,
    ),
    (
        "verifiedNoChangeDevelopment",
        &VERIFIED_NO_CHANGE_DEVELOPMENT,
        VERIFIED_NO_CHANGE_DEVELOPMENT_INPUTS,
    ),
    (
        "hostedProofPhaseCompletion",
        &HOSTED_PROOF_PHASE_COMPLETION,
        HOSTED_PROOF_PHASE_COMPLETION_INPUTS,
    ),
    (
        "coordinationEgress",
        &COORDINATION_EGRESS,
        COORDINATION_EGRESS_INPUTS,
    ),
    (
        "preparatoryProbeRetry",
        &PREPARATORY_PROBE_RETRY,
        PREPARATORY_PROBE_RETRY_INPUTS,
    ),
    (
        "exactReviewClose",
        &EXACT_REVIEW_CLOSE,
        EXACT_REVIEW_CLOSE_INPUTS,
    ),
    (
        "outcomeDispatchJournal",
        &OUTCOME_DISPATCH_JOURNAL,
        OUTCOME_DISPATCH_JOURNAL_INPUTS,
    ),
    ("localGateStop", &LOCAL_GATE_STOP, LOCAL_GATE_STOP_INPUTS),
    (
        "verificationRetainedGeneration",
        &VERIFICATION_RETAINED_GENERATION,
        VERIFICATION_RETAINED_GENERATION_INPUTS,
    ),
    (
        "outcomeReceiptRoute",
        &OUTCOME_RECEIPT_ROUTE,
        OUTCOME_RECEIPT_ROUTE_INPUTS,
    ),
    (
        "parallelSlotAuthority",
        &PARALLEL_SLOT_AUTHORITY,
        PARALLEL_SLOT_AUTHORITY_INPUTS,
    ),
    (
        "parallelSlotAdmission",
        &PARALLEL_SLOT_ADMISSION,
        PARALLEL_SLOT_ADMISSION_INPUTS,
    ),
    (
        "parallelScopeObservation",
        &PARALLEL_SCOPE_OBSERVATION,
        PARALLEL_SCOPE_OBSERVATION_INPUTS,
    ),
    (
        "parallelSlotQuarantine",
        &PARALLEL_SLOT_QUARANTINE,
        PARALLEL_SLOT_QUARANTINE_INPUTS,
    ),
    (
        "statusPublicationObservation",
        &STATUS_PUBLICATION_OBSERVATION,
        STATUS_PUBLICATION_OBSERVATION_INPUTS,
    ),
    (
        "hostedActiveAdvisory",
        &HOSTED_ACTIVE_ADVISORY,
        HOSTED_ACTIVE_ADVISORY_INPUTS,
    ),
    (
        "lifecycleWriterAdmission",
        &LIFECYCLE_WRITER_ADMISSION,
        LIFECYCLE_WRITER_ADMISSION_INPUTS,
    ),
    (
        "withdrawnArchiveCleanupObservation",
        &WITHDRAWN_ARCHIVE_CLEANUP_OBSERVATION,
        WITHDRAWN_ARCHIVE_CLEANUP_OBSERVATION_INPUTS,
    ),
    (
        "verificationRecordingResume",
        &VERIFICATION_RECORDING_RESUME,
        VERIFICATION_RECORDING_RESUME_INPUTS,
    ),
    (
        "compositionEgress",
        &COMPOSITION_EGRESS,
        COMPOSITION_EGRESS_INPUTS,
    ),
    (
        "fallbackCleanupObservation",
        &FALLBACK_CLEANUP_OBSERVATION,
        FALLBACK_CLEANUP_OBSERVATION_INPUTS,
    ),
    (
        "archiveTerminalObservation",
        &ARCHIVE_TERMINAL_OBSERVATION,
        ARCHIVE_TERMINAL_OBSERVATION_INPUTS,
    ),
    (
        "compositionProtectivePredecessor",
        &COMPOSITION_PROTECTIVE_PREDECESSOR,
        COMPOSITION_PROTECTIVE_PREDECESSOR_INPUTS,
    ),
    (
        "authorityTerminationPendingVerification",
        &AUTHORITY_TERMINATION_PENDING_VERIFICATION,
        AUTHORITY_TERMINATION_PENDING_VERIFICATION_INPUTS,
    ),
    (
        "localGateReportPublication",
        &LOCAL_GATE_REPORT_PUBLICATION,
        LOCAL_GATE_REPORT_PUBLICATION_INPUTS,
    ),
    (
        "outcomePublicationObservation",
        &OUTCOME_PUBLICATION_OBSERVATION,
        OUTCOME_PUBLICATION_OBSERVATION_INPUTS,
    ),
    (
        "verificationPendingAttemptHint",
        &VERIFICATION_PENDING_ATTEMPT_HINT,
        VERIFICATION_PENDING_ATTEMPT_HINT_INPUTS,
    ),
    (
        "protectedArchiveSettlement",
        &PROTECTED_ARCHIVE_SETTLEMENT,
        PROTECTED_ARCHIVE_SETTLEMENT_INPUTS,
    ),
    (
        "retainedVerifyIntake",
        &RETAINED_VERIFY_INTAKE,
        RETAINED_VERIFY_INTAKE_INPUTS,
    ),
    (
        "cliWorkflowShape",
        &CLI_WORKFLOW_SHAPE,
        CLI_WORKFLOW_SHAPE_INPUTS,
    ),
    (
        "candidatePrBase",
        &CANDIDATE_PR_BASE,
        CANDIDATE_PR_BASE_INPUTS,
    ),
    (
        "managedVerificationPrerequisite",
        &MANAGED_VERIFICATION_PREREQUISITE,
        MANAGED_VERIFICATION_PREREQUISITE_INPUTS,
    ),
    (
        "legacyReopenBoundRemote",
        &LEGACY_REOPEN_BOUND_REMOTE,
        LEGACY_REOPEN_BOUND_REMOTE_INPUTS,
    ),
    (
        "delegatedScopeProtectedPaths",
        &DELEGATED_SCOPE_PROTECTED_PATHS,
        DELEGATED_SCOPE_PROTECTED_PATHS_INPUTS,
    ),
    (
        "finishReopenedReportPredecessor",
        &FINISH_REOPENED_REPORT_PREDECESSOR,
        FINISH_REOPENED_REPORT_PREDECESSOR_INPUTS,
    ),
    (
        "historicalArtifactHandoff",
        &HISTORICAL_ARTIFACT_HANDOFF,
        HISTORICAL_ARTIFACT_HANDOFF_INPUTS,
    ),
    (
        "preparedCheckpointIdle",
        &PREPARED_CHECKPOINT_IDLE,
        PREPARED_CHECKPOINT_IDLE_INPUTS,
    ),
    (
        "activationPublicationPrefix",
        &ACTIVATION_PUBLICATION_PREFIX,
        &[
            "crates/cockpit-repository/src/contract_amendment.rs",
            "crates/cockpit-repository/src/contract_amendment/activation_publication_rule.rs",
            "crates/cockpit-repository/src/lifecycle.rs",
            "crates/cockpit-repository/src/contract_amendment/activation_custody.rs",
        ],
    ),
    (
        "workspaceTimeout",
        &WORKSPACE_TIMEOUT,
        &[
            "crates/cockpit-protocol/src/verification_timeout_rule.rs",
            "crates/cockpit-protocol/src/lib.rs",
            "crates/cockpit-cli/src/workspace_package_runner.rs",
            "crates/cockpit-cli/src/workspace_package_runner/timeout_policy.rs",
            "crates/cockpit-cli/tests/workspace_package_runner.rs",
        ],
    ),
    (
        "dependencyAuditVerdict",
        &DEPENDENCY_AUDIT,
        &[
            "crates/cockpit-cli/src/dependency_audit.rs",
            "crates/cockpit-cli/src/dependency_audit_verdict.rs",
            "crates/cockpit-cli/tests/dependency_audit.rs",
            "crates/cockpit-cli/tests/fixtures/dependency_audit_probe.rs",
            "crates/cockpit-cli/src/main.rs",
        ],
    ),
    (
        "firstSourceReleasePublicRerun",
        &FIRST_SOURCE_RELEASE_PUBLIC_RERUN,
        &[
            ".github/workflows/release.yml",
            "tests/ci/gate-plan-artifact/src/release_close/public.rs",
            "tests/ci/gate-plan-artifact/src/verify_release_helper.rs",
            "tests/ci/gate-plan-artifact/src/public_rerun_rule.rs",
            "tests/ci/gate-plan-artifact/tests/public_rerun.rs",
            "tests/ci/gate-plan-artifact/tests/fixtures/public_rerun_transport.rs",
        ],
    ),
    (
        "receiptReplacement",
        &RECEIPT_REPLACEMENT,
        &[
            "crates/cockpit-release/src/resume.rs",
            "crates/cockpit-release/src/resume/receipt_replacement.rs",
            "crates/cockpit-release/tests/receipt_transaction.rs",
            "crates/cockpit-release/src/acceptance.rs",
            "crates/cockpit-release/src/recovery.rs",
            "crates/cockpit-cli/tests/acceptance_recovery.rs",
        ],
    ),
    (
        "compositionOutcome",
        &COMPOSITION_OUTCOME,
        COMPOSITION_PRODUCERS,
    ),
    (
        "compositionTerminal",
        &COMPOSITION_TERMINAL,
        COMPOSITION_PRODUCERS,
    ),
    (
        "verificationRestart",
        &VERIFICATION_RESTART,
        VERIFICATION_RESTART_PRODUCERS,
    ),
    (
        "parentEffectBudget",
        &PARENT_EFFECT_BUDGET,
        PARENT_EFFECT_BUDGET_PRODUCERS,
    ),
    (
        "batchAuthorityInheritance",
        &BATCH_AUTHORITY_INHERITANCE,
        BATCH_AUTHORITY_PRODUCERS,
    ),
    (
        "archivedVerificationDerivative",
        &ARCHIVED_VERIFICATION_DERIVATIVE,
        ARCHIVED_DERIVATIVE_PRODUCERS,
    ),
    (
        "currentScopeAdmission",
        &CURRENT_SCOPE_ADMISSION,
        CURRENT_SCOPE_PRODUCERS,
    ),
    (
        "optionalVerificationCache",
        &OPTIONAL_VERIFICATION_CACHE,
        OPTIONAL_VERIFICATION_CACHE_PRODUCERS,
    ),
    (
        "ordinaryFinishTerminal",
        &ORDINARY_FINISH_TERMINAL,
        ORDINARY_FINISH_PRODUCERS,
    ),
    (
        "verificationAttemptAdvisory",
        &ATTEMPT_ADVISORY,
        ATTEMPT_ADVISORY_PRODUCERS,
    ),
    (
        "requiredTestInventory",
        &required_checks_proofs::REQUIRED_TEST_INVENTORY,
        required_checks_proofs::REQUIRED_TEST_INVENTORY_INPUTS,
    ),
    (
        "requiredTestRows",
        &required_checks_proofs::REQUIRED_TEST_ROWS,
        required_checks_proofs::REQUIRED_TEST_ROWS_INPUTS,
    ),
    (
        "owedChecks",
        &required_checks_proofs::OWED_CHECKS,
        required_checks_proofs::OWED_CHECKS_INPUTS,
    ),
    (
        "linuxDiagnosticBudget",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/linux_diagnostic_budget.rs",
            positive: "linux_diagnostic_budget::linux_diagnostic_budget_preserves_step_and_cleanup",
            negative: "linux_diagnostic_budget::linux_diagnostic_budget_cannot_omit_cleanup_margin",
            assertion: "assert(job < step + 95)",
        },
        &[
            "crates/cockpit-verification/src/workflow_structure/deadlines.rs",
            "crates/cockpit-verification/src/workflow_structure/deadlines/linux_diagnostic_budget_rule.rs",
        ],
    ),
    (
        "diagnosticFirstStop",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/diagnostic_first_stop.rs",
            positive: "diagnostic_first_stop::diagnostic_first_stop_preserves_priority",
            negative: "diagnostic_first_stop::diagnostic_first_stop_cannot_lose_signal_priority",
            assertion: "assert(matches!(result, Some(CaptureStop::Drain)))",
        },
        &[
            "crates/cockpit-cli/src/local_repository_gates/hosted/session.rs",
            "crates/cockpit-cli/src/local_repository_gates/hosted/first_stop_rule.rs",
        ],
    ),
];

#[path = "intake_bound_files.rs"]
mod intake_bound_files;
pub(super) use intake_bound_files::BOUND_FILES;

pub(super) const BATCH_LEDGER_COMMITTED_READ: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/batch_ledger_publication.rs",
    positive: "batch_ledger_publication::committed_only_branch_never_recovers_pending_publication",
    negative: "batch_ledger_publication::committed_reader_cannot_enter_recovery",
    assertion: "assert(matches!(result, PublicationStartup::Recover))",
};
pub(super) const BATCH_LEDGER_COMMITTED_READ_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/batch_ledger_publication_rule.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish.rs",
];

pub(super) const HOSTED_HANDOFF_PUBLICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/hosted_handoff_publication.rs",
    positive: "hosted_handoff_publication::exact_open_review_and_unchanged_local_binding_admit_publication",
    negative: "hosted_handoff_publication::changed_local_binding_cannot_publish_an_open_review",
    assertion: "assert(publish)",
};
const HOSTED_BACKGROUND_OBSERVATION: ProofRegistration = ProofRegistration {
    path: HOSTED_HANDOFF_PUBLICATION.path,
    positive: "hosted_handoff_publication::only_current_background_binding_may_record",
    negative: "hosted_handoff_publication::expired_or_stale_background_observation_can_record",
    assertion: "assert(stale || expired)",
};
pub(super) const HOSTED_HANDOFF_PUBLICATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/cleanup_recheck/hosted_handoff.rs",
    "crates/cockpit-repository/src/cleanup_recheck/hosted_handoff_publication_rule.rs",
    "crates/cockpit-repository/src/cleanup_recheck/hosted_scan_lock.rs",
    "crates/cockpit-cli/tests/hosted_handoff_first_publication.rs",
    "crates/cockpit-cli/tests/support/native_fixture.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const SCENARIO_COVERAGE_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/scenario_coverage_record.rs",
    positive: "scenario_coverage_record::neither_direction_of_required_flag_drift_is_excused_by_a_ready_plan",
    negative: "scenario_coverage_record::a_required_scenario_cannot_become_optional",
    assertion: "assert(!drift)",
};
pub(super) const SCENARIO_COVERAGE_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-protocol/src/contract_amendment.rs",
    "crates/cockpit-repository/tests/lifecycle_entry.rs",
    "crates/cockpit-protocol/src/work_item_contract.rs",
    "crates/cockpit-repository/src/repository_facade/verification_quality.rs",
    "crates/cockpit-repository/tests/governance_controls.rs",
    "crates/cockpit-repository/tests/contract_preflight.rs",
    "crates/cockpit-mcp/tests/standard_governance_controls_boundary.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/scenario_coverage_record_rule.rs",
    "crates/cockpit-mcp/tests/scenario_coverage_control_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const SELECTED_LINEAGE_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/selected_lineage_record.rs",
    positive: "selected_lineage_record::existing_selected_lineage_is_never_replaced_by_the_record_route",
    negative: "selected_lineage_record::distinct_selected_lineage_can_target_the_existing_canonical_record",
    assertion: "assert(different.0)",
};
pub(super) const SELECTED_LINEAGE_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/legacy_closeout_source.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-repository/src/lifecycle/selected_lineage.rs",
    "crates/cockpit-repository/src/lifecycle/successor.rs",
    "crates/cockpit-repository/src/lifecycle/selected_lineage_record_rule.rs",
    "crates/cockpit-repository/tests/selected_successor_lineage_recovery.rs",
    "crates/cockpit-repository/tests/support/selected_lineage_fixture.rs",
    "crates/cockpit-mcp/tests/selected_lineage_recovery_adapter.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const COORDINATION_RESUME: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_resume_binding.rs",
    positive: "coordination_resume_binding::select_exact_safely_paused_resume",
    negative: "coordination_resume_binding::stale_generation_cannot_select_a_resume_write",
    assertion: "assert(selected)",
};
pub(super) const COORDINATION_RESUME_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/coordination_resume_rule.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-mcp/tests/coordination_resume_binding.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const COORDINATION_PAUSE_REQUEST: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_pause_request.rs",
    positive: "coordination_pause_request::ordinary_pause_request_admission",
    negative: "coordination_pause_request::ordinary_pause_cannot_use_confirmed_composition_id",
    assertion: "assert(admitted)",
};
pub(super) const COORDINATION_PAUSE_REQUEST_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/coordination_pause_request_rule.rs",
    "crates/cockpit-mcp/tests/coordination_pause_request.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const EVIDENCE_CLASS_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/evidence_class_record.rs",
    positive: "evidence_class_record::only_the_staged_active_phase_with_complete_evidence_can_use_early_recording",
    negative: "evidence_class_record::stale_evidence_cannot_be_recorded",
    assertion: "assert(allowed)",
};
pub(super) const EVIDENCE_CLASS_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-mcp/tests/standard_governance_controls_boundary.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/evidence_class_record_rule.rs",
    "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
    "crates/cockpit-mcp/tests/evidence_class_control_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const COORDINATION_TRACKING_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_tracking_binding.rs",
    positive: "coordination_tracking_binding::admit_tracking_after_bound_supervisor_receipt",
    negative: "coordination_tracking_binding::stale_or_completed_composition_cannot_publish_tracking",
    assertion: "assert(stale || completed)",
};
pub(super) const COORDINATION_TRACKING_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/coordination_tracking_rule.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix/track_unknown.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const LEGACY_CLOSEOUT_EXTENSION_RECORD: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/legacy_closeout_extension_record.rs",
    positive: "legacy_closeout_extension_record::exact_extension_admission",
    negative: "legacy_closeout_extension_record::no_surviving_obligation_cannot_admit_extension_resume",
    assertion: "assert(choice.1)",
};
pub(super) const LEGACY_CLOSEOUT_EXTENSION_RECORD_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/legacy_closeout_source.rs",
    "crates/cockpit-repository/src/legacy_closeout_extension_record_rule.rs",
    "crates/cockpit-repository/tests/legacy_closeout_source.rs",
    "crates/cockpit-mcp/tests/legacy_closeout_source.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const SUCCESSOR_PROJECTION_MEMBER: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/successor_projection_member.rs",
    positive: "successor_projection_member::successor_projection_resumes_without_replacing_a_foreign_member",
    negative: "successor_projection_member::a_foreign_successor_member_is_overwritten",
    assertion: "assert(foreign.1)",
};
pub(super) const SUCCESSOR_PROJECTION_MEMBER_INPUTS: &[&str] = &[
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle/successor.rs",
    "crates/cockpit-repository/src/lifecycle/successor_projection_member_rule.rs",
    "crates/cockpit-repository/src/lifecycle/recovery_retry_consumption_tests.rs",
    "crates/cockpit-mcp/tests/successor_recovery_adapter.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const SUPERSEDE_RECOVERY_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/supersede_recovery_binding.rs",
    positive: "supersede_recovery_binding::strict_supersede_requires_bound_contract_reciprocal_summary_and_compatible_mode",
    negative: "supersede_recovery_binding::strict_supersede_can_accept_missing_reciprocal_summary",
    assertion: "assert(admitted || stale_archive || stale_supplied_current)",
};
pub(super) const SUPERSEDE_RECOVERY_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle/successor.rs",
    "crates/cockpit-repository/src/lifecycle/recovery_admission.rs",
    "crates/cockpit-repository/src/lifecycle/supersede_recovery_binding_rule.rs",
    "crates/cockpit-mcp/tests/supersede_recovery_adapter.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-repository/src/repository_facade/archive_outcome_binding.rs",
    "crates/cockpit-repository/tests/recovery_decision.rs",
];

pub(super) const COORDINATION_CONFIRMED_PAUSE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/coordination_confirmed_pause_binding.rs",
    positive: "coordination_confirmed_pause_binding::route_only_validated_stop_for_current_owner",
    negative: "coordination_confirmed_pause_binding::unconfirmed_stop_cannot_publish_a_confirmed_pause",
    assertion: "assert(matches!(publication, Ok(Some(_))))",
};
pub(super) const COORDINATION_CONFIRMED_PAUSE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/collaboration/coordination_confirmed_pause_rule.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-verification/src/composition/runner.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix/pause_unknown.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix/track_unknown.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const RESOURCE_QUARANTINE_PROJECTION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/resource_quarantine_projection.rs",
    positive: "resource_quarantine_projection::quarantine_reporting_keeps_only_current_repository_generation",
    negative: "resource_quarantine_projection::stale_occupation_is_not_reported",
    assertion: "assert(!report.1)",
};
pub(super) const RESOURCE_QUARANTINE_PROJECTION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/resource_quarantine_projection_rule.rs",
    "crates/cockpit-repository/tests/coordination_store/legacy_resource_projection.rs",
    "crates/cockpit-cli/src/dispatch/collaboration.rs",
    "crates/cockpit-cli/tests/collaboration_cli.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const MIXED_GOVERNANCE_PUBLICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/mixed_governance_publication.rs",
    positive: "mixed_governance_publication::exact_receipt_only_resumes_summary_without_rewriting_receipt",
    negative: "mixed_governance_publication::a_revoked_authority_cannot_resume",
    assertion: "assert(denied.1)",
};
pub(super) const MIXED_GOVERNANCE_PUBLICATION_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/local_repository_gates.rs",
    "crates/cockpit-cli/src/mixed_governance_paired_contract.rs",
    "crates/cockpit-cli/src/mixed_governance_paired_gate.rs",
    "crates/cockpit-cli/src/native_gate_execution.rs",
    "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
    "crates/cockpit-cli/tests/mixed_governance_dispatch_fault.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/mixed_governance_publication.rs",
    "crates/cockpit-repository/src/mixed_governance_publication_rule.rs",
    "crates/cockpit-repository/src/mixed_governance_publication_tests.rs",
    "tests/support/mixed_fixture_worker_capture.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-mcp/tests/mixed_governance_controls_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const ACCEPTANCE_CONTROL_BINDING: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/acceptance_control_binding.rs",
    positive: "acceptance_control_binding::acceptance_control_reference",
    negative: "acceptance_control_binding::undeclared_criterion_does_not_bind_planned_acceptance_evidence",
    assertion: "assert(matches!(route, AcceptanceReference::Current))",
};
pub(super) const ACCEPTANCE_CONTROL_BINDING_INPUTS: &[&str] = &[
    "crates/cockpit-mcp/tests/standard_governance_controls_boundary.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/acceptance_control_rule.rs",
    "crates/cockpit-mcp/tests/acceptance_control_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const COMPOSITION_BACKEND_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/composition_backend_admission.rs",
    positive: "composition_backend_admission::composition_backend_admission",
    negative: "composition_backend_admission::non_linux_unix_can_launch_composition_supervision",
    assertion: "assert(supports)",
};
pub(super) const COMPOSITION_BACKEND_ADMISSION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
    "crates/cockpit-repository/src/collaboration/composition_supervision/backend_rule.rs",
    "crates/cockpit-verification/src/composition/runner.rs",
    "crates/cockpit-cli/tests/collaboration_scenario_matrix.rs",
    "crates/cockpit-mcp/tests/rpc.rs",
    "crates/cockpit-mcp/tests/rpc/verification_execution.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const DISCOVERY_BACKFILL_PUBLICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/discovery_backfill_publication.rs",
    positive: "discovery_backfill_publication::backfill_stage_and_commit_are_fenced",
    negative: "discovery_backfill_publication::a_stale_backfill_writer_can_commit",
    assertion: "assert(effects.1)",
};
pub(super) const DISCOVERY_BACKFILL_PUBLICATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/cleanup_recheck.rs",
    "crates/cockpit-repository/src/cleanup_recheck/discovery.rs",
    "crates/cockpit-repository/src/cleanup_recheck/discovery_backfill_rule.rs",
    "crates/cockpit-repository/src/cleanup_recheck/discovery_backfill_tests.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
];

pub(super) const INTENT_ALIGNMENT_CONTROL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/intent_alignment_control_record.rs",
    positive: "intent_alignment_control_record::intent_alignment_control_readiness",
    negative: "intent_alignment_control_record::missing_evidence_cannot_record_resolved_alignment",
    assertion: "assert(matches!(result, IntentAlignmentControl::StructurallyComplete))",
};
pub(super) const INTENT_ALIGNMENT_CONTROL_INPUTS: &[&str] = &[
    "crates/cockpit-mcp/tests/standard_governance_controls_boundary.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/intent_alignment_control_rule.rs",
    "crates/cockpit-repository/src/intent_alignment_raw_rule.rs",
    "crates/cockpit-repository/src/intent_alignment_raw.rs",
    "crates/cockpit-repository/tests/common/intent_alignment_scalar_model.rs",
    "crates/cockpit-mcp/tests/intent_alignment_control_boundary.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
];

pub(super) const ORDINARY_VERIFICATION_REUSE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/ordinary_verification_reuse.rs",
    positive: "ordinary_verification_reuse::fresh_reuse_receipt_observation_is_conservative",
    negative: "ordinary_verification_reuse::successful_macos_execution_cannot_mint_a_fresh_reuse_receipt",
    assertion: "assert(admissible)",
};
pub(super) const ORDINARY_VERIFICATION_REUSE_INPUTS: &[&str] = &[
    "crates/cockpit-verification/src/execution/command_plan.rs",
    "crates/cockpit-verification/src/execution/supervisor_protocol.rs",
    "crates/cockpit-verification/src/execution/supervisor_worker.rs",
    "crates/cockpit-verification/src/execution/native_process.rs",
    "crates/cockpit-evidence/src/lib.rs",
    "crates/cockpit-verification/tests/execution.rs",
    "crates/cockpit-repository/src/verification_use_case.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-mcp/src/detected_verification_policy_rule.rs",
    "crates/cockpit-verification/src/execution/scheduler.rs",
    "crates/cockpit-verification/src/execution/fresh_reuse_receipt_rule.rs",
    "crates/cockpit-cli/tests/mcp_detected_verification.rs",
    "crates/cockpit-cli/tests/mcp.rs",
    "crates/cockpit-mcp/tests/rpc.rs",
    "crates/cockpit-mcp/tests/rpc/verification_execution.rs",
];

pub(super) const LOGICAL_RETIREMENT_VERIFICATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/logical_retirement_verification.rs",
    positive: "logical_retirement_verification::only_current_exact_trusted_logical_retirement_mints_a_witness",
    negative: "logical_retirement_verification::a_valid_signature_can_retire_a_sibling_resource",
    assertion: "assert(witness)",
};
pub(super) const LOGICAL_RETIREMENT_VERIFICATION_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/logical_retirement.rs",
    "crates/cockpit-repository/src/logical_retirement_tests.rs",
    "crates/cockpit-repository/src/logical_retirement_verification_rule.rs",
    "crates/cockpit-repository/Cargo.toml",
    "Cargo.lock",
];

pub(super) const LOGICAL_RETIREMENT_COMMIT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/logical_retirement_commit.rs",
    positive: "logical_retirement_commit::exact_current_subject_can_install_at_most_once",
    negative: "logical_retirement_commit::exact_replay_can_install_another_receipt",
    assertion: "assert(route.0)",
};
pub(super) const LOGICAL_RETIREMENT_COMMIT_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/logical_retirement.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/coordination_store/logical_resource_retirement.rs",
    "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-repository/tests/coordination_store.rs",
    "crates/cockpit-repository/tests/coordination_store/logical_resource_retirement.rs",
];

pub(super) const OPTIONAL_VERIFICATION_CACHE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/optional_verification_cache.rs",
    positive: "optional_verification_cache::keep_exact_or_persisted_id",
    negative: "optional_verification_cache::unpublished_fresh_cache_id_can_appear",
    assertion: "assert(visible)",
};

pub(super) const ORDINARY_FINISH_TERMINAL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/ordinary_finish_terminal.rs",
    positive: "ordinary_finish_terminal::select_old_finish_write",
    negative: "ordinary_finish_terminal::terminal_finish_can_write_its_old_summary",
    assertion: "assert(route is CommitPendingSummary)",
};

pub(super) const ATTEMPT_ADVISORY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_attempt_advisory.rs",
    positive: "verification_attempt_advisory::project",
    negative: "verification_attempt_advisory::missing_authoritative_binding_still_produces_advisory_state",
    assertion: "assert(result is Ok)",
};

pub(super) const CURRENT_SCOPE_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/scope_path_classification.rs",
    positive: "scope_path_classification::classify",
    negative: "scope_path_classification::unknown_exclusion_can_pass",
    assertion: "assert(!blockers.0 && !blockers.1)",
};

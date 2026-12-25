use crate::ProofRegistration;

pub(crate) const PARALLEL_SLOT_AUTHORITY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/parallel_slot_authority.rs",
    positive: "parallel_slot_authority::admission_requires_current_explicit_parallel_authority",
    negative: "parallel_slot_authority::a_withdrawn_grant_does_not_reserve_a_parallel_slot",
    assertion: "assert(allowed)",
};

pub(crate) const PARALLEL_SLOT_BORROWED_ACTION_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_SLOT_AUTHORITY.path,
    positive: PARALLEL_SLOT_AUTHORITY.positive,
    negative: "parallel_slot_authority::another_action_or_caller_cannot_reserve_a_parallel_slot",
    assertion: "assert(allowed)",
};

pub(crate) const PARALLEL_SLOT_PENDING_RECOVERY_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_SLOT_AUTHORITY.path,
    positive: "parallel_slot_authority::parallel_acquire_does_not_repair_pending",
    negative: "parallel_slot_authority::merely_trying_to_reserve_does_not_recover_another_publication",
    assertion: "assert(repair)",
};

pub(crate) const PARALLEL_SLOT_AUTHORITY_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/tests/collaboration_cli.rs",
    "crates/cockpit-interface/src/interface_description.rs",
    "crates/cockpit-interface/src/mcp_input.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-protocol/src/task_authorization.rs",
    "crates/cockpit-repository/src/authorization_rules.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/authority_termination_startup_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/batch_ledger_publication_rule.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/writer_admission_tests.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_intelligence.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish.rs",
];

pub(crate) const PARALLEL_SLOT_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/parallel_slot_admission.rs",
    positive: "parallel_slot_admission::other_workers_continue_without_allowing_old_lease_release",
    negative: "parallel_slot_admission::an_overlapping_holder_never_authorizes_admission",
    assertion: "assert(accepted)",
};

pub(crate) const PARALLEL_SLOT_SCOPE_HELD_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_SLOT_ADMISSION.path,
    positive: "parallel_slot_admission::scope_change",
    negative: "parallel_slot_admission::a_known_holder_cannot_change_its_scope_in_place",
    assertion: "assert(accepted)",
};

pub(crate) const PARALLEL_SLOT_OLD_LEASE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: PARALLEL_SLOT_ADMISSION.path,
    positive: PARALLEL_SLOT_ADMISSION.positive,
    negative: "parallel_slot_admission::a_delayed_release_does_not_authorize_the_replacement_generation",
    assertion: "assert(allowed.1)",
};

pub(crate) const PARALLEL_SLOT_ADMISSION_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/tests/collaboration_cli.rs",
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-protocol/src/contract_amendment.rs",
    "crates/cockpit-protocol/src/work_item_contract.rs",
    "crates/cockpit-repository/src/contract_amendment.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-repository/src/parallel_slot_rule.rs",
    "crates/cockpit-repository/src/repository_facade/archive_manifest.rs",
    "crates/cockpit-repository/src/repository_facade/exact_close_replay_rule.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/admission_rule.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/quarantine_rule.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility/observation_rule.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_close.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_intelligence.rs",
];

pub(crate) const PARALLEL_SCOPE_OBSERVATION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/parallel_scope_observation.rs",
    positive: "parallel_scope_observation::projected_compatibility",
    negative: "parallel_scope_observation::a_missing_sibling_cannot_be_assumed_compatible",
    assertion: "assert(result)",
};

pub(crate) const PARALLEL_SCOPE_OBSERVATION_INPUTS: &[&str] = &[
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/tests/collaboration_cli.rs",
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-protocol/src/work_item_contract.rs",
    "crates/cockpit-repository/src/knowledge_projection.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/parallel_slot_rule.rs",
    "crates/cockpit-repository/src/repository_facade/documentation_projection.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/quarantine_rule.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility/observation_rule.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_intelligence.rs",
];

pub(crate) const PARALLEL_SLOT_QUARANTINE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/parallel_slot_quarantine.rs",
    positive: "parallel_slot_quarantine::quarantined_owner_does_not_erase_exact_release_or_prove_archive",
    negative: "parallel_slot_quarantine::an_unreadable_record_cannot_authorize_release",
    assertion: "assert(unknown.0)",
};

pub(crate) const PARALLEL_SLOT_QUARANTINE_INPUTS: &[&str] = &[
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/quarantine_rule.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
    "crates/cockpit-repository/tests/parallel_boundary.rs",
    "crates/cockpit-repository/tests/archive_integrity.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/command_schema.rs",
    "crates/cockpit-cli/tests/collaboration_cli.rs",
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
    "crates/cockpit-mcp/src/wire.rs",
    "crates/cockpit-protocol/src/work_item_contract.rs",
    "crates/cockpit-repository/src/knowledge_projection.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/parallel_slot_rule.rs",
    "crates/cockpit-repository/src/repository_facade/documentation_projection.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility/observation_rule.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_intelligence.rs",
];

pub(crate) const PARALLEL_SLOT_QUARANTINE_OBSERVATION_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: PARALLEL_SLOT_QUARANTINE.path,
        positive: "parallel_slot_quarantine::observe_inventory",
        negative: "parallel_slot_quarantine::a_visible_healthy_slot_does_not_prove_the_inventory_complete",
        assertion: "assert(observed.1)",
    };

pub(crate) const PARALLEL_SLOT_QUARANTINE_DUPLICATE_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: PARALLEL_SLOT_QUARANTINE.path,
        positive: PARALLEL_SLOT_QUARANTINE.positive,
        negative: "parallel_slot_quarantine::duplicate_healthy_matches_are_not_an_exact_release",
        assertion: "assert(ambiguous.0)",
    };

pub(crate) const PARALLEL_SLOT_QUARANTINE_ADDITIONAL_NEGATIVE: ProofRegistration =
    ProofRegistration {
        path: PARALLEL_SLOT_QUARANTINE.path,
        positive: PARALLEL_SLOT_QUARANTINE.positive,
        negative: "parallel_slot_quarantine::an_unknown_owner_cannot_be_assumed_disjoint_for_archiving",
        assertion: "assert(unknown.1)",
    };

pub(super) const SHARED_PARALLEL_SLOT_STORE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/shared_parallel_slot_store.rs",
    positive: "shared_parallel_slot_store::shared_slot_requires_resolved_legacy_and_a_vacant_index",
    negative: "shared_parallel_slot_store::occupied_shared_index_cannot_be_admitted_by_a_second_worktree",
    assertion: "assert(admitted)",
};

pub(super) const SHARED_PARALLEL_SLOT_PUBLICATION: ProofRegistration = ProofRegistration {
    path: SHARED_PARALLEL_SLOT_STORE.path,
    positive: "shared_parallel_slot_store::shared_slot_publication_requires_exact_topology",
    negative: "shared_parallel_slot_store::changed_shared_slot_topology_cannot_validate_publication",
    assertion: "assert(published)",
};

pub(super) const SHARED_PARALLEL_SLOT_STORE_INPUTS: &[&str] = &[
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-repository/src/coordination_store.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-repository/src/legacy_closeout_source.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/admission_rule.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/publication_tests.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/quarantine_rule.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/shared_admission_rule.rs",
    "crates/cockpit-repository/src/repository_facade/parallel_slot_leases/store.rs",
    "crates/cockpit-repository/src/repository_facade/scope_compatibility.rs",
    "crates/cockpit-repository/tests/parallel_boundary.rs",
];

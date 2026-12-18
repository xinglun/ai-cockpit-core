use super::{
    ARCHIVED_DERIVATIVE_GATE,
    ARCHIVED_DERIVATIVE_NATIVE_TEST,
    ATTEMPT_ADVISORY_GATE,
    ATTEMPT_ADVISORY_NATIVE,
    CHECKLIST_PREPARATION_GATE,
    CHECKLIST_PREPARATION_NATIVE,
    FILE_SIZE_NATIVE,
    FILE_SIZE_NATIVE_GATE,
    OPTIONAL_VERIFICATION_CACHE_GATE,
    ORDINARY_FINISH_GATE,
    ORDINARY_FINISH_WITHDRAWAL_GATE,
    ORDINARY_FINISH_WITHDRAWAL_NATIVE,
    PUBLISHED_PREDECESSOR_GATE,
    PUBLISHED_PREDECESSOR_NATIVE,
    SCOPE_OLD_GREEN_GATE,
    SCOPE_OLD_GREEN_NATIVE,
    SCOPE_RECOVERY_GATE,
    SCOPE_RECOVERY_NATIVE,
};

const HUMAN_TAKEOVER_OUTCOME_GATE: &str = "ci_hci_human_takeover_outcome";

use super::{RULE_PUBLICATION_GATE, RULE_PUBLICATION_NATIVE};

pub(super) const EXPLICIT_EXACT_GATES: &[&str] = &[
    "ci_hci_optional_verification_dispatch",
    "ci_hci_release_receipt_custody",
    "ci_hci_audit_file_export_admission",
    "ci_hci_object_execution_batch",
    "ci_hci_object_execution_decision",
    "ci_hci_object_execution_lifecycle",
    "ci_hci_object_execution_mcp",
    "ci_hci_object_execution_stock_refusal",
    "ci_hci_object_scope_policy",
    "ci_hci_scenario_coverage_completion",
    "ci_hci_existing_final_effect_authority",
    "ci_hci_hosted_quality_summary",
    "ci_hci_hosted_scan_lock_recovery",
    "ci_hci_committed_workflow_toolchain_authority",
    "ci_hci_managed_summary_write",
    "ci_hci_work_item_intake_admission",
    "ci_hci_repository_migration_completion",
    "ci_hci_repository_migration_entry",
    "ci_hci_verified_no_change_development",
    "ci_hci_configured_ssh_target",
    "ci_hci_project_rule_candidate_certificate",
    "ci_hci_isolated_staged_rule_tree",
    "ci_hci_declared_rule_review_execution",
    "ci_governance_effective_project_rule",
    "ci_governance_ordinary_git_rule_publication",
    "ci_governance_rule_write_binding",
    "ci_hci_retired_tier_cli_contract",
    "ci_hci_dependency_cycle_consumers",
    "ci_hci_composition_registered_scope",
    "ci_hci_composition_registered_scope_custody",
    "ci_hci_composition_registered_scope_transition",
    "ci_hci_ordinary_cleanup_git_budget",
    "ci_hci_ordinary_finish_status_busy",
    "ci_hci_composition_target_observation_budget",
    "ci_hci_parallel_slot_authority",
    "ci_hci_parallel_slot_pending_authority",
    "ci_hci_parallel_slot_publication_identity",
    "ci_hci_parallel_slot_identity",
    "ci_hci_shared_parallel_slot_store",
    "ci_hci_parallel_slot_admission",
    "ci_hci_parallel_pr_conflict_handoff",
    "ci_hci_windows_repository_shard_receipt",
    "ci_hci_parallel_wi_candidate_impact",
    "ci_hci_parallel_scope_observation",
    "ci_hci_parallel_slot_quarantine_observation",
    "ci_hci_composition_supervisor_registration_portable_staging",
    "ci_hci_repository_profile_adoption",
    "ci_hci_governance_assurance_cli_observe",
    "ci_hci_governance_assurance_mcp_observe",
    "ci_hci_repository_profile_reobservation",
    "ci_hci_repository_profile_trust",
    CHECKLIST_PREPARATION_GATE,
    FILE_SIZE_NATIVE_GATE,
    HUMAN_TAKEOVER_OUTCOME_GATE,
    "ci_hci_human_takeover_outcome_parity",
    "ci_hci_human_takeover_outcome_trilingual",
    "ci_hci_prepared_start_cli",
    "ci_hci_resource_quarantine_projection",
    "ci_hci_object_file_size_advisory_outcome",
];

pub(super) const MANAGED_RULE_REVIEW_GATES: &[(&str, &[&str])] = &[
    (
        "ci_governance_effective_project_rule",
        &[
            "current_remote_rule_ignores_worktree_index_local_commit_and_stale_tracking",
            "missing_malformed_and_unavailable_remote_are_distinct_and_never_use_local_shadow",
            "nonregular_and_oversize_remote_rules_cannot_become_effective",
            "configured_rule_review_reads_fresh_selected_base_without_a_tracking_ref",
            "detached_or_mismatched_local_attachment_never_supplies_rule_review_authority",
        ],
    ),
    (
        "ci_governance_ordinary_git_rule_publication",
        &[
            "ordinary_local_git_requires_current_review_and_records_exact_original",
        ],
    ),
    (
        "ci_governance_rule_write_binding",
        &[
            "candidate_must_match_the_exact_reviewed_source",
            "cannot_use_same_bytes_on_another_hosted_endpoint",
            "stale_parent_and_revoked_authority_do_not_prepare_write",
            "unknown_is_not_an_empty_rule_history_and_missing_proof_is_not_green",
        ],
    ),
];

pub(super) const GATES: &[(&str, &[&str])] = &[
    ("ci_hci_audit_file_export_admission", &["audit_export_observation_preserves_filtered_and_legacy_wire", "audit_file_export_without_destination_authority_denies_before_reads_and_writes", "cli_and_mcp_audit_query_share_filtered_page_and_discovery"]),
    ("ci_hci_work_item_intake_admission", &["typed_intake_rejects_unsupported_before_scaffold_and_allows_matching_docs_in_cli_and_mcp"]),
    ("ci_hci_configured_ssh_target", &["only_literal_unambiguous_ssh_targets_parse", "ssh_scope_requires_matching_raw_and_resolved_fetch_and_push", "ssh_branch_read_refuses_mismatched_config_before_transport", "ssh_test_fixture_directory::isolated_ssh_fixture_root_is_relative_to_platform_temp_and_rejects_other_paths"]),
    ("ci_hci_project_rule_candidate_certificate", &["governance::project_rule_draft::candidate_certificate::tests::concrete_rules_require_exact_product_authority_and_preserve_the_floor_at_effect", "governance::project_rule_draft::candidate_certificate::tests::sealed_identity_reports_exact_product_policy_and_authority_version", "governance::project_rule_draft::candidate_certificate::acceptance_cases::tests::every_rule_requires_real_positive_and_negative_cases_and_trusted_facts", "governance::project_rule_draft::candidate_certificate::acceptance_cases::tests::configured_publication_read_only_review_checks_the_fixed_scope_and_actual_cases"]),
    ("ci_hci_isolated_staged_rule_tree", &["isolated_tree_matches_staged_bytes_and_never_changes_source_objects_or_refs"]),
    ("ci_hci_declared_rule_review_execution", &["authorized_staged_rule_change_cannot_substitute_an_ordinary_verify_receipt", "configured_rule_submission_uses_exact_wi_grant_and_local_git_readback", "submit_project_rule_cli_checks_ordinary_wi_and_reads_back_local_git", "submit_project_rule_mcp_requires_explicit_apply_and_reads_back_local_git", "first_rule_requires_verified_remote_absence_in_both_cli_and_mcp", "configured_budget_with_no_original_receipt_cannot_mint_or_send", "confirmed_rule_receipt_write_failure_never_resends", "capacity_bootstrap_is_published_but_unbound_effect_stays_closed"]),
    (RULE_PUBLICATION_GATE, RULE_PUBLICATION_NATIVE),
    ("ci_hci_retired_tier_cli_contract", &["current_gate_commands_reject_removed_tier_options"]),
    ("ci_hci_shared_parallel_slot_store", &["linked_worktree_legacy_occupation_is_preserved_and_only_original_exact_release_unblocks", "linked_worktrees_enforce_one_common_capacity_and_keep_independent_repositories_separate", "linked_worktrees_reject_overlap_and_preserve_lease_through_holder_directory_interruption"]),
    ("ci_hci_parallel_pr_conflict_handoff", &["same_pr_conflict_requires_human_and_keeps_distinct_contracts"]),
    ("ci_hci_windows_repository_shard_receipt", &["repository_receipt_requires_both_actual_shard_outcomes_before_any_write", "workflow_windows_local_runner_rejects_unchecked_success_or_missing_receipt"]),
    ("ci_hci_parallel_wi_candidate_impact", &["parallel_work_items_keep_scope_separate_and_integrated_candidate_runs_gate_union_once", "native_and_hosted_select_the_same_registered_mcp_intake_gate_once"]),
    ("ci_hci_committed_close_outcome_handoff", &["committed_close_survives_outcome_read_failure"]),
    ("ci_hci_exact_close_replay", &["close_rejects_missing_projection_before_writing_a_close_decision"]),
    (
        "ci_hci_composition_supervisor_registration_portable_staging",
        &[
            "collaboration::composition_supervision::composition_parent_observation_tests::outcome_catalog_rechecks_child_published_after_listing",
            "collaboration::composition_supervision::composition_parent_observation_tests::outcome_catalog_does_not_discard_malformed_committed_child",
            "collaboration::composition_supervision::composition_parent_observation_tests::outcome_catalog_continuous_writes_stay_unknown_with_recheck",
            "collaboration::composition_supervision::composition_parent_observation_tests::composition_snapshot_accepts_exact_commit_bytes_but_not_a_tree_as_target",
            "collaboration::composition_supervision::composition_parent_observation_tests::supervisor_registration_staging_name_is_portable_without_changing_the_receipt_name",
            "collaboration::composition_supervision::composition_parent_observation_tests::durable_parent_fault_distinguishes_no_dispatch_from_unknown_execution",
            "collaboration::composition_supervision::composition_parent_observation_tests::saved_success_then_each_parent_failure_stays_unknown_in_both_consumers",
        ],
    ),
    (
        "ci_hci_repository_profile_trust",
        &["repository_material_is_data_and_cannot_change_observer_commands"],
    ),
    (
        "ci_hci_repository_profile_adoption",
        &["bounded_profile_scan_adopts_unrecognized_stack_without_executing_discovery"],
    ),
    (
        "ci_hci_governance_assurance_cli_observe",
        &["observe_returns_languages_build_systems_and_evolution"],
    ),
    (
        "ci_hci_governance_assurance_mcp_observe",
        &["repository_observe_accepts_the_attached_profile_wrapper"],
    ),
    (
        "ci_hci_repository_profile_reobservation",
        &["observer_detects_rust_and_cargo_without_rescanning_per_checker"],
    ),
    (
        super::FIRST_SOURCE_RELEASE_PUBLIC_RERUN_GATE,
        &[
            "same_tag_first_release_rerun_uses_earliest_handoff_when_no_later_handoff_exists",
            "missing_first_release_install_receipt_allows_fresh_read_only_acceptance",
            "existing_partial_install_identity_cannot_be_discarded_and_complete_identity_can_resume",
            "release_workflow_first_source_rerun_orders_staged_install_and_refreshes_public_evidence",
            "public_pair_keeps_roles_and_results_independent",
        ],
    ),
    (
        HUMAN_TAKEOVER_OUTCOME_GATE,
        &[
            "human_renderer_separates_verification_lifecycle_and_human_decision",
            "default_summary_is_four_part_and_full_view_retains_audit_sections",
        ],
    ),
    (
        "ci_hci_human_takeover_outcome_parity",
        &[
            "ordinary_outcome_without_coordination_does_not_suggest_dependency_work",
            "cli_subprocess_and_mcp_handler_agree_on_the_same_outcome",
        ],
    ),
    (
        "ci_hci_human_takeover_outcome_trilingual",
        &[
            "human_outcome_projects_structured_decision_in_all_supported_languages",
            "malformed_or_foreign_decision_records_are_visible_as_unknown",
        ],
    ),
    (
        "ci_hci_object_file_size_advisory_outcome",
        &["object_file_size_is_advisory_even_with_legacy_block_configuration"],
    ),
    ("ci_hci_committed_workflow_toolchain_authority", &["committed_workflow_rejects_rustup_toolchain_drift_at_every_env_scope"]),
    ("ci_hci_release_receipt_custody", &[
        "repository_gate_inventory::tests::release_executor_binds_route_schema_to_the_registered_manifest",
        "repository_gate_inventory::tests::release_executor_rejects_non_release_foreign_and_incomplete_routes",
    ]),
    ("ci_hci_release_version_route", &[
        "workflow_structure::release_version_route::tests::actual_release_yaml_requires_both_version_routes",
        "workflow_structure::release_version_route::tests::deceptive_version_wiring_is_rejected",
        "workflow_structure::release_manifest_wire::staged_driver::tests::staged_acceptance_shares_one_pinned_driver_without_allowing_transport_or_execution_bypasses",
    ]),
    ("ci_hci_outcome_host_entry", &[
        "configured_host_is_called_only_by_explicit_outcome_delivery_in_cli_and_mcp",
        "archive_uses_configured_host_command_and_reports_actual_display_receipts",
        "interrupted_host_effect_remains_pending_without_resend_or_rearchive",
        "outcome_host_registrations_name_actual_nonignored_native_tests",
    ]),
    ("ci_hci_start_cleanup_cli_checkpoint", &["draft_then_checkpoint_schedules_local_cleanup_discovery"]),
    ("ci_hci_outcome_host_io", &[
        "command_host_emits_and_confirms_real_assistant_message_events",
        "command_host_marks_delivery_unknown_when_output_does_not_complete_before_deadline",
        "command_host_rejects_receipts_over_the_capture_limit",
    ]),
    ("ci_hci_start_cleanup_continuation", &["ordinary_cleanup_continues_after_exact_normal_topic_close_commit_lands", "status_projection_recommends_resource_actions_in_prerequisite_order"]),
    ("ci_hci_verification_late_projection_rollback", &["lifecycle::verification_publication::verification_publication_rollback_tests::late_outcome_refresh_failure_restores_previous_generation_and_allows_native_retry"]),
    ("ci_hci_reservation_lifetime", &["released_reservation_id_cannot_be_reused_by_a_later_occupation"]),
    ("ci_hci_archive_publication_recovery", &[
        "lifecycle_lock_guard::archive_transaction::tests::native_archive_restart_preserves_terminal_identity_when_recovery_is_interrupted",
        "lifecycle_lock_guard::archive_transaction::tests::native_archive_recovery_preserves_unexpected_staged_bytes_before_and_after_commit",
        "lifecycle_lock_guard::archive_transaction::tests::native_archive_recovery_respects_withdrawal_before_and_after_commit",
        "lifecycle_lock_guard::archive_transaction::tests::native_retirement_transaction_retries_each_persisted_boundary",
        "lifecycle_lock_guard::archive_transaction::tests::native_superseded_archive_resumes_its_bound_publication",
    ]),
    ("ci_hci_mcp_environment_drift_enrollment", &[
        "canonical_tool_contract_tests::environment_drift_record_requires_workflow_enrollment",
        "environment_drift_mcp_check_is_read_only_and_record_is_exact_and_idempotent",
    ]),
    ("ci_hci_work_item_process_cleanup", &[
        "command_schema::workflow_intake_tests::process_cleanup_intake_requires_its_recovery_mutation_gate",
        "process_cleanup_cold_restart_keeps_an_unowned_child_unknown_and_other_wi_unchanged",
        "process_cleanup_reports_only_this_work_items_unowned_processes",
        "wi_local_cleanup_cold_reads_real_reap_without_touching_another_work_item",
        "parallel_finish_timeout::timeout_custody_is_local_and_does_not_block_an_independent_archive",
    ]),
    ("ci_hci_mcp_derived_knowledge_cache", &[
        "repository_bound_mcp_knowledge_query_reports_derived_write_boundary",
        "knowledge_query_separates_experience_reads_from_derived_index_materialization",
    ]),
    ("ci_hci_mcp_parallel_slot_entry", &[
        "mcp_parallel_acquire_and_release_preserve_the_exact_replacement_lease",
    ]),
    ("ci_hci_cli_hidden_entry_inventory", &[
        "reserved_unenrolled_cli_entry_never_reaches_public_parsing_or_a_writer",
        "pre_clap_dispatch_preserves_public_and_hidden_help_boundaries",
    ]),
    ("ci_hci_hosted_worktree_removal_resume", &["interrupted_cleanup_reopens_after_the_real_git_removal"]),
    ("ci_hci_retained_owner_request_resume", &["supervisor_worker::retained_owner_publication_tests::exact_retained_owner_publication_resumes_without_inventing_completion"]),
    ("ci_hci_mcp_workflow_intake_inventory", &[
        "workflow_intake::all_mcp_workflow_intakes_are_enrolled",
        "workflow_intake::missing_native_gate_for_a_real_record_intake_is_rejected",
        "workflow_intake::conditional_modes_follow_the_actual_mcp_decoder",
        "workflow_intake::authority_gate::actual_authority_rejects_missing_evidence_and_conflicting_owners",
        "workflow_intake::authority_gate::thin_adapters_and_multiple_real_entries_may_share_the_same_authority_evidence",
    ]),
    ("ci_hci_strict_delegated_reopen_mcp", &["delegated_reopen_mcp_uses_only_the_host_observer_and_exact_decision_bytes"]),
    ("ci_hci_strict_delegated_reopen_witness", &["archived_reopen::strict_delegated::tests::strict_delegated_reopen_neutral_target_exact_resume_and_drift"]),
    ("ci_hci_mcp_material_candidate_binding", &[
        "material_candidate_mcp_uses_the_same_native_local_plan",
        "legacy_candidate_preserve_creates_a_private_package_without_advancing_the_work_item",
        "published_candidate_replay_surfaces_foreign_reservation_cleanup",
        "published_candidate_replay_surfaces_mixed_reservation_cleanup",
        "published_candidate_replay_surfaces_missing_reservation_marker",
    ]),
    ("ci_hci_mcp_material_review_record", &["blocked_material_recovery_mcp_record_matches_cli_and_rejects_replay"]),
    ("ci_hci_mcp_contract_amendment_source_binding", &["typed_mcp_scope_amendment_continues_same_wi_without_reusing_old_scope_approval"]),
    ("ci_hci_mcp_batch_start_check", &["mcp_batch_start_and_check_respect_parent_authority_without_writing_after_withdrawal"]),
    ("ci_hci_mcp_supplemental_usage", &["mcp_usage_record_and_import_are_durable_supplemental_evidence"]),
    ("ci_hci_hosted_worktree_prepare_identity", &[
        "interrupted_hosted_prepare_has_a_bound_cleanup_exit_after_the_add_side_is_settled",
        "witnessed_hosted_worktree_refuses_synchronized_head_drift_without_writes",
    ]),
    ("ci_hci_unprepared_start_mcp_intake", &[
        "mcp_staged_start_preserves_the_complete_plan_without_checkpointing",
    ]),
    ("ci_hci_unprepared_start_scaffold_recovery", &[
        "hci_start_replays_incomplete_scaffold_without_replacing_a_foreign_request",
        "an_exact_scaffold_replay_reports_no_new_write_and_preserves_the_existing_records",
    ]),
    ("ci_hci_mcp_material_first_publication", &[
        "material_candidate_mcp_uses_the_same_native_local_plan",
        "protected_candidate_respects_exact_caller_and_withdrawal_before_ref_update",
        "checkpoint_identity_cli::contradictory_native_checkpoint_vetoes_exact_legacy_candidate_ownership",
        "stale_plan_does_not_run_hooks_from_the_actual_primary_update_context",
    ]),
    ("ci_hci_mcp_preflight_review_receipt", &[
        "mcp_work_item_controls_persists_the_same_bound_preflight_receipt_as_cli",
    ]),
    ("ci_hci_preflight_review_receipt_binding", &[
        "foreign_or_stale_preflight_decision_evidence_is_rejected_without_writes",
    ]),
    ("ci_hci_mcp_ordinary_cleanup_binding", &["ordinary_cleanup_cli_keeps_a_held_apply_nonzero_and_reports_the_receipt", "ordinary_cleanup_verifies_manually_removed_resources_after_merge"]),
    ("ci_hci_retained_resource_human_close", &["runtime_accepts_explicitly_abandoned_unmerged_cleanup", "cli_appends_governance_bound_merge_observation_and_cleanup"]),
    ("ci_hci_material_review_intent_resume", &[
        "material_review::material_review_record_recovery_tests::material_review_resumes_exact_intent_after_a_real_process_cut",
        "material_review::material_review_record_recovery_tests::material_review_cuts_preserve_an_unjournaled_sidecar_and_a_committed_receipt",
        "material_review::material_review_record_recovery_tests::material_review_exact_terminal_retry_clears_only_its_bound_intent",
    ]),
    ("ci_hci_mcp_legacy_closeout_root_record", &["complete_source_parity::complete_history_plan_record_resume_offline_and_proof_loss_share_repository_semantics"]),
    ("ci_hci_mcp_activation_recovery_record", &["adapter_and_governance_boundaries::legacy_activation_mcp_record_requires_a_separate_current_contract_review"]),
    ("ci_hci_mcp_cross_checkout_closeout_binding", &[
        "mcp_exposes_read_only_plan_and_explicit_cross_checkout_recovery",
        "mcp_required_receipt_loss_revokes_closed_and_preserves_historical_verification",
    ]),
    ("ci_hci_cross_checkout_closeout_binding", &[
        "lifecycle::cross_checkout_closeout_tests::closeout_projection_only_ignores_exact_local_archive_observation",
        "lifecycle::cross_checkout_closeout_tests::source_change_during_recovery_preserves_pending_destination_writes",
        "provider_finalization_uses_raw_contract_bytes_while_recovery_plan_keeps_canonical_binding",
        "provider_bound_recovery_rejects_canonical_digest_and_tampered_archive_or_provider_facts",
    ]),
    ("ci_hci_mcp_work_item_retry_summary", &[
        "mcp_recovery_authority_is_explicit_and_the_native_owner_grant_allows_retry",
    ]),
    ("ci_hci_work_item_retry_summary", &[
        "lifecycle::recovery_retry_consumption_tests::native_retry_summary_accepts_exact_active_states_only",
    ]),
    ("ci_hci_mcp_batch_outcome_exact", &["mcp_batch_outcome_records_and_replays_only_the_exact_reserved_member_attempt"]),
    ("ci_hci_coordination_recovery_binding", &[
        "recovery_binding::recovery_rejects_nonexact_stored_bindings_before_writing",
        "recovery_consumes_only_matching_event_and_is_idempotent",
    ]),
    ("ci_hci_mcp_coordination_recover_binding", &["mcp_coordination_recover_rejects_wrong_event_before_write_and_replays_exactly"]),
    ("ci_hci_mcp_single_grant_termination", &["adapter_and_governance_boundaries::explicit_task_caller_and_resumption_assessment_match_cli_and_mcp"]),
    ("ci_hci_mcp_coordination_acknowledge_binding", &["mcp_acknowledge_moves_only_the_current_requested_record_once"]),
    ("ci_hci_mcp_coordination_impact_binding", &["mcp_report_impact_writes_exact_event_replays_and_rejects_foreign_bindings"]),
    ("ci_hci_mcp_test_finding_review_record", &["mcp_test_finding_review_records_only_current_manual_disposition"]),
    ("ci_hci_mcp_coordination_registration_binding", &["coordination_rpc_projections_preserve_exact_persisted_store_bytes"]),
    ("ci_hci_mcp_archived_recovery_decision_record", &["mcp_archived_recovery_decision_records_and_revokes_only_exact_approval"]),
    ("ci_hci_mcp_coordination_publish_outcome_binding", &[
        "publish_outcome_mcp_action_uses_the_same_bound_write_path",
        "coordination_rejects_mixed_provider_aliases_before_opening_the_store",
    ]),
    ("ci_hci_cli_initial_activation_source_selection", &[
        "native_start_activates_an_empty_scaffold_with_initial_sources_not_an_amendment",
        "native_start_preserves_exact_existing_activation_sources_and_refuses_an_append",
    ]),
    ("ci_hci_hosted_scan_lock_recovery", &["cleanup_recheck::hosted_handoff::hosted_scan_lock::tests::hosted_scan_lock_recovers_after_real_contention", "cleanup_recheck::hosted_handoff::hosted_scan_lock::tests::hosted_scan_lock_skips_expired_and_stops_on_error"]),
    ("ci_hci_hosted_handoff_lifecycle", &["hosted_handoff_registration_is_visible_without_observation_or_writes", "hosted_handoff_resume_finds_original_work_after_a_squash_in_a_new_cli_process"]),
    ("ci_hci_hosted_native_impact_binding", &["shared_hosted_hci_selection_rejects_missing_or_final_scope", "native_human_takeover_gates_follow_owned_inputs_and_release_runs_all"]),
    (
        "ci_hci_verified_no_change_development",
        &[
            "historical_and_route_parity::exact_clean_no_change_development_does_not_launch_gates",
            "historical_and_route_parity::development_planning_stall_is_bounded_without_replacing_gate_receipts",
            "historical_and_route_parity::unconfirmed_development_driver_cancellation_preserves_original_receipt",
        ],
    ),
    ("ci_hci_mcp_batch_manifest_review", &["explicit_batch_authorization_manifest_has_cli_mcp_parity"]),
    ("ci_hci_mcp_explicit_verification_admission", &["repository_bound_verify_rejects_missing_custom_evidence_before_spawning"]),
    ("ci_hci_mcp_detected_verification_native", &["mcp_detected_cargo_test_reports_success_without_minting_unproved_reuse"]),
    ("ci_hci_mcp_acceptance_control_binding", &["mcp_acceptance_control_records_unverified_mapping_only_for_declared_criterion"]),
    (
        super::mixed_governance_paired_contract::Profile::Mixed.id(),
        super::mixed_governance_paired_contract::Profile::Mixed.tests(),
    ),
    (
        super::mixed_governance_paired_contract::Profile::ArchiveOutput.id(),
        super::mixed_governance_paired_contract::Profile::ArchiveOutput.tests(),
    ),
    ("ci_hci_mixed_governance_native_dispatch", &["mixed_governance_native_cli_and_mcp_refuse_unbound_legacy_receipt_state"]),
    ("ci_hci_dependency_cycle_consumers", &["real_cycle_members_and_dependents_are_blocked_but_unrelated_work_item_can_continue"]),
    ("ci_hci_dependency_cycle_projection", &["collaboration::dependency_cycle_tests::dependency_cycle_projection_walk_budget_does_not_repeat_shared_acyclic_paths", "collaboration::dependency_cycle_tests::dependency_cycle_witness_is_real_and_only_reachable_consumers_are_blocked"]),
    ("ci_hci_composition_registered_scope", &[
        "collaboration::composition_registered_scope::tests::current_scope_requires_each_participant_current_and_known",
        "collaboration::outcome_publication_tests::composition_effect_boundary_tests::cross_wi_composition_effect_rechecks_identity_and_budget",
        "collaboration::outcome_publication_tests::composition_effect_boundary_tests::unknown_only_prepare_refuses_before_launching_supervisor",
        "collaboration::outcome_publication_tests::composition_effect_boundary_tests::composition_drift_history_does_not_reverify_unrelated_worktrees_in_strict_subreads",
        "collaboration::outcome_publication_tests::composition_provider_drift_stale_write_tests::composition_drift_never_appends_against_a_replaced_provider_registration",
    ]),
    ("ci_hci_composition_registered_scope_custody", &["composition::composition_execution_digest_tests::scoped_child_receipt_requires_matching_initial_registration"]),
    ("ci_hci_composition_registered_scope_transition", &["generation_replacement_between_nodes_denies_next_start_and_preserves_first_receipt"]),
    ("ci_hci_ordinary_cleanup_git_budget", &["resource_lifecycle::ordinary_cleanup::effect_boundary_tests::ordinary_cleanup_git_proof_cannot_outlive_inherited_budget_or_start_after_expiry"]),
    ("ci_hci_composition_target_observation_budget", &["collaboration::outcome_publication_tests::stalled_composition_target_git_is_bounded_and_releases_shared_phase"]),
    ("ci_hci_registration_head_scope", &["dependencies_and_outcomes::linked_worktree_head_drift_is_scoped_and_unowned_corruption_is_not"]),
    ("ci_hci_dependency_cycle_admission", &["dependencies_and_outcomes::dependency_cycle_is_diagnosed_without_blocking_unrelated_work"]),
    ("ci_hci_cli_mcp_verification_and_cleanup_parity", &["rejected_cli_and_mcp_verification_keep_the_same_selected_base_without_spawn", "ordinary_cleanup_status_uses_the_task_caller_not_the_nested_assessment_caller", "linked_declaration_is_enforced_at_finish_not_during_verification", "linked_notice_is_returned_only_to_the_current_implementer_plan", "fresh_archive_instructs_the_agent_to_share_one_official_outcome_summary"]),
    ("ci_hci_ordinary_archive_manifest_origin", &[
        "resource_lifecycle::post_merge_sync_tests::archive_manifest_origin_tests::native_ordinary_archive_manifest_preserves_legacy_and_rejects_metadata_drift",
        "resource_lifecycle::post_merge_sync_tests::schema_v3_same_green_finish_requires_valid_material",
        "resource_lifecycle::post_merge_sync_tests::archive_manifest_origin_tests::native_protected_archive_cannot_be_relabelled_as_origin_only",
        "resource_lifecycle::post_merge_sync_tests::post_merge_layout_nested_checkout_uses_local_paths_with_spaces",
        "resource_lifecycle::post_merge_sync_tests::post_merge_layout_refuses_unbound_historical_object_alternate",
        "resource_lifecycle::post_merge_sync_tests::post_merge_layout_preserves_existing_short_linked_source",
        "resource_lifecycle::git_history::windows_transport_spawn_tests::exact_object_export_spawns_outside_the_bound_source",
    ]),
    ("ci_hci_protected_archive_historical_authority", &[
        "resource_lifecycle::signed_layout::archived_authority::tests::malformed_historical_archive_digest_is_rejected_before_git_lookup",
        "task_authorization::historical_archive::tests::historical_archive_authority_binds_scope_review_action_and_cutoff",
        "resource_lifecycle::post_merge_sync_tests::gitlab_finalization_recomputes_post_merge_signed_verification",
        "resource_lifecycle::post_merge_observation_keeps_both_history_reasons_distinct_from_identity_mismatch",
        "outcome_render::render_tests::historical_archive_authority_unavailable_has_no_finalization_command",
    ]),
    ("ci_hci_historical_material_finalization_advisory", &[
        "status_projection::archived_finalization_status_distinguishes_held_history_from_ordinary_closeout",
        "outcome_render::render_tests::unsupported_historical_material_has_no_finalization_command",
        "resource_lifecycle::signed_layout::historical_material_recipe_tests::audited_legacy_recipe_projection_pairs_keep_distinct_formats",
        "resource_lifecycle::signed_layout::historical_material_recipe_tests::current_unrecognized_writer_is_not_historical_recipe_authority",
        "outcome_render::render_tests::finalization_projection_preserves_legacy_raw_reasons_without_claiming_an_error_type",
    ]),
    ("ci_hci_composition_exact_target_snapshot", &["collaboration::composition_supervision::composition_parent_observation_tests::composition_snapshot_accepts_exact_commit_bytes_but_not_a_tree_as_target"]),
    ("ci_hci_configured_finish_recovery", &["configured_finish::configured_finish_preserves_unjournaled_reports_and_stops_retrying"]),
    ("ci_hci_ordinary_prefix_failure_diagnostic", &[
        "local_repository_gates::ordinary_diagnostics::tests::ordinary_prefix_fault_diagnostic_is_accountable",
        "workspace_package_runner::progress::libtest::cross_wi_refusal_tests::exact_chain_rejects_success_foreign_duplicate_and_malformed_frames",
        "workspace_package_runner::progress::libtest::cross_wi_refusal_tests::only_the_exact_failed_output_block_can_carry_the_refusal",
        "workspace_package_runner::owned_failure::tests::refusal_frame_stays_bounded_and_only_attaches_to_completed_cross_wi_group",
    ]),
    ("ci_hci_ordinary_verification_without_projection", &["failed_cli_attempt_allows_mcp_retry_and_preserves_batch_audit_boundaries"]),
    ("ci_hci_finish_reverification_projection", &[
        "verification_promotes_initial_yellow_preflight_and_allows_recovery",
        "lifecycle::recovery_retry_consumption_tests::consumed_retry_receipt_remains_valid_after_verification",
    ]),
    ("ci_hci_hosted_proof_phase_completion", &["bounded_phase_tests::hosted_proof_phase_timeout_reports_failure_without_waiting_for_a_late_green", "bounded_phase_tests::hosted_proof_phase_preserves_real_child_status_and_bounds_inherited_output", "bounded_phase_tests::hosted_proof_phase_refuses_truncated_child_evidence", "bounded_phase_tests::hosted_proof_phase_gate_refuses_another_manifest_id_bin_or_flags", "bounded_phase_tests::hosted_independent_blob_custody_rejects_late_stream", "proof_impact_regressions::native_hci_impact_rebinds_receipt_to_the_actual_tested_pr", "proof_impact_regressions::release_version_writer_sources_select_the_formal_route_and_remain_bound", "proof_impact_regressions::candidate_behavior_observation_source_selects_its_registered_proof_and_witness", "formal_proof_roots_are_invoked_as_libraries", "tests::prepared_start_receipt_keeps_every_executed_verus_result", "tests::native_gate_commands_accept_only_the_registered_test_shapes", "proof_rustup::tests::private_rustup_stage_requires_approved_bytes_and_no_other_launcher", "proof_rustup::tests::installed_toolchain_output_requires_exact_path_and_single_receipt_line", "tests_only_owner::stock_proof_arguments_require_approved_rustup_digest"]),
    ("ci_hci_coordination_committed_receipt_projection", &["committed_coordination_registration_survives_projection_io_failure_in_cli_and_mcp", "coordination_cli_and_mcp_queries_preserve_store_bytes_across_processes"]),
    ("ci_hci_preparatory_probe_retry", &["workspace_package_runner::probe_tests::workspace_metadata_rejects_output_beyond_the_read_only_probe_budget", "workspace_package_runner::probe_tests::preparatory_capture_reports_deadline_and_bound_diagnostics_without_replay", "dependency_audit::tests::registered_audit_handler_preserves_facts_and_only_retries_with_a_bound_host"]),
    ("ci_hci_exact_review_close", &["superseded_review::tests::observation_only_host_never_claims_or_sends_even_with_matching_head", "superseded_review::tests::a_capable_host_requires_independently_approved_head_before_claiming", "superseded_review::tests::an_atomic_adapter_rejects_a_head_change_after_the_last_observation", "hosted_review_api::tests::builtin_review_adapters_are_observation_only"]),
    ("ci_hci_outcome_dispatch_journal", &["accepted_effect_with_lost_receipt_is_not_resent_and_does_not_block_another_wi", "exact_transport_readback_advances_only_to_unsent_part_and_terminal_never_resends", "legacy_partial_progress_is_unknown_not_failed_and_cannot_resend", "process_cut_after_external_effect_keeps_exact_pending_marker_for_next_invocation", "linked_worktrees_share_exact_delivery_lock_without_blocking_another_wi"]),
    ("ci_hci_outcome_dispatch_origin", &["interrupted_host_effect_remains_pending_without_resend_or_rearchive", "historical_outcome_missing_transport_origin_cannot_resend_erased_delivery_history", "configured_host_is_called_only_by_explicit_outcome_delivery_in_cli_and_mcp"]),
    ("ci_hci_local_gate_stop_custody", &["local_repository_gates::bounded_gate_stop_regression::local_gate_wrapper_never_uses_blocking_final_wait", "local_repository_gates::bounded_gate_stop_regression::unavailable_final_reap_is_bounded_and_retains_no_replay_evidence", "development_impact::tests::development_driver_does_not_claim_cleanup_from_a_terminal_status_alone", "cargo_test_evidence::tests::registered_unix_development_gate_rejects_zero_and_partial_execution", "native_gate_execution::registered_test_environment::tests::registered_manifest_argv_refuses_absolute_parent_foreign_and_duplicate_paths", "native_gate_execution::release_test_only::local_entry::workspace_clippy_dispatches_native_clippy_only_on_linux_and_windows", "native_gate_execution::release_test_only::local_entry::native_ledger::tests::native_lane_terminal_rejects_other_routes_ids_and_formal_claims", "native_gate_execution::release_test_only::local_entry::native_ledger::tests::shared_owner_deadline_is_not_reset_per_native_phase", "native_gate_execution::release_test_only::tests::native_terminal_failure_reports_bounded_bound_fields_only"]),
    ("ci_hci_retained_verification_generation", &["lifecycle::verification_publication::verification_retained_generation_tests::explicit_full_capture_recovers_first_record_without_rerunning_verification"]),
    ("ci_hci_outcome_receipt_route", &["mcp_return_only_outcome_does_not_reflect_client_claimed_host_acknowledgement"]),
    ("ci_hci_parallel_slot_authority", &["withdrawn_parallel_grant_cannot_reserve_or_rebind_but_exact_release_and_unrelated_work_continue"]),
    ("ci_hci_parallel_slot_publication_identity", &["parallel_slot_leases::publication_tests::publication_rejects_changed_topology_without_granting_or_erasing_a_slot"]),
    ("ci_hci_parallel_slot_pending_authority", &["lifecycle_lock_guard::writer_admission_tests::withdrawn_parallel_acquire_keeps_a_real_pending_generation_and_the_original_recovery_boundary"]),
    ("ci_hci_parallel_slot_admission", &["killed_slot_restore_stays_quarantined_and_does_not_erase_an_independent_exact_release", "parallel_dependency_requires_the_exact_successfully_closed_archive_before_refill", "parallel_slot_concurrent_overlap_is_rejected_and_only_the_holder_blocks_refill"]),
    ("ci_hci_parallel_scope_observation", &["parallel_declare_rejects_malformed_reference_ids_without_replacing_existing_declaration", "parallel_inspect_distinguishes_native_case_aliases_from_distinct_files", "parallel_inspect_keeps_proven_conflicts_and_marks_an_unreadable_sibling_unknown"]),
    ("ci_hci_parallel_slot_quarantine_observation", &["quarantined_parallel_slot_does_not_hide_healthy_inspection_or_authorize_acquire"]),
    ("ci_hci_parallel_slot_quarantine_release", &["exact_healthy_slot_can_release_without_freeing_an_unreadable_sibling"]),
    ("ci_hci_parallel_slot_quarantine_archive", &["archive_requires_releasing_active_parallel_slot"]),
    ("ci_hci_status_publication_observation", &["public_status_preserves_interrupted_verification_in_cli_and_mcp"]),
    ("ci_hci_hosted_active_availability_notice", &["tests::trusted_active_selection_reports_unavailable_before_expensive_route_work"]),
    ("ci_hci_lifecycle_writer_admission", &["lifecycle_lock_guard::writer_admission_tests::occupied_writer_returns_a_scoped_retry_without_touching_the_held_work_item", "resource_lifecycle::legacy_source_lock_tests::different_work_item_locks_do_not_block_each_other", "resource_lifecycle::legacy_source_lock_tests::public_finalization_waits_for_the_same_work_item_lifecycle_lock", "lifecycle_lock_guard::writer_admission_tests::preflight_rechecks_current_admission_in_the_same_contended_call", "lifecycle_lock_guard::writer_admission_tests::governance_controls_rechecks_current_admission_in_the_same_contended_call"]),
    ("ci_hci_withdrawn_archive_cleanup_observation", &["lifecycle_lock_guard::archive_transaction::tests::withdrawn_status::status_preserves_originals_and_reports_committed_archive_after_withdrawal"]),
    ("ci_hci_verification_record_recovery", &["record_existing_verification_rejects_a_missing_exact_attempt_without_running"]),
    ("ci_hci_verification_record_recovery_cuts", &["lifecycle::verification_publication::verification_retained_generation_tests::bound_attempt_original_and_recovery_cuts_preserve_one_recording_without_running"]),
    ("ci_hci_composition_invocation_egress", &["composition_egress::tests::known_composition_refusal_is_typed_and_preserves_the_exact_attempt", "composition_egress::tests::verified_execution_and_cleanup_are_distinct_and_reused_zero_spawn_is_not_refused", "composition_egress::tests::zero_spawn_unknown_and_other_failures_are_not_a_known_pre_execution_refusal"]),
    ("ci_hci_fallback_cleanup_observation", &["native_process::fallback_reap_tests::fallback_never_blocks_waiting_after_stop", "native_process::fallback_reap_tests::bounded_fallback_poll_retains_only_observed_custody_facts", "tests::cleanup_uncertainty_stops_scheduler_before_unstarted_work"]),
    ("ci_hci_native_gate_cleanup_unconfirmed_receipt", &["native_gate_execution::unconfirmed_gate_result_tests::native_gate_publishes_cleanup_uncertainty_even_without_output_capture"]),
    ("ci_hci_archive_terminal_observation", &["lifecycle_lock_guard::archive_transaction::tests::terminal_reply::read_only_status_confirms_archive_or_retirement_when_final_response_was_lost"]),
    ("ci_hci_composition_protective_predecessor", &["composition::composition_parent_tests::deferred_cleanup_remains_effective_after_a_no_worktree_refusal", "composition::composition_parent_tests::protective_predecessor_is_not_lent_to_an_unrelated_lineage_or_a_new_owner"]),
    ("ci_hci_pending_verification_authority_termination", &["exact_bound_termination_preserves_a_pending_verification_and_refuses_recording"]),
    ("ci_hci_local_report_publication", &["local_repository_gates::local_report_paths_do_not_use_unbounded_child_input_or_wait", "local_repository_gates::report_publication::tests::lost_report_writer_result_is_bounded_and_never_reissued", "local_repository_gates::report_publication::tests::report_input_limit_does_not_change_the_admitted_prefix"]),
    ("ci_hci_plain_outcome_observation", &["plain_outcome_cli_and_mcp_do_not_wait_for_a_live_writer", "plain_outcome_cli_and_mcp_do_not_recover_a_retained_generation", "plain_legacy_outcome_does_not_create_a_missing_lifecycle_lock"]),
    ("ci_hci_pending_verification_attempt_hint", &["current_caller_status_discovers_only_the_exact_pending_recording_attempt", "native_verification_recovers_only_from_its_visible_attempt_binding"]),
    ("ci_hci_protected_archive_settlement", &["lifecycle_lock_guard::archive_transaction::tests::protected_settlement::cutoff_after_active_removal_requires_an_exact_protected_archive_settlement", "lifecycle_lock_guard::archive_transaction::tests::protected_settlement::withdrawn_protected_archive_cannot_settle_its_private_journal"]),
    ("ci_hci_cli_recovery_workflow_intake", &["command_schema::workflow_intake_tests::actual_cli_recovery_entries_require_a_gate_proof_and_credential_source"]),
    ("ci_hci_mcp_recovery_workflow_intake", &["workflow_intake::protected_archive_apply_requires_its_exact_recovery_mode"]),
    ("ci_hci_prepared_retry_budget", &["lifecycle::checkpoint::prepared_retry_tests::repeated_prepared_preflight_blockers_exhaust_only_this_work_item", "lifecycle::checkpoint::prepared_retry_tests::prepared_checkpoint_without_current_authority_never_offers_automatic_retry"]),
    ("ci_hci_cli_workflow_shape", &["repository_gate_inventory::cli_workflow_inventory::tests::authoritative_cli_shape_gate_requires_exact_registrations_for_top_level_and_mode"]),
    ("ci_hci_managed_verification_prerequisite_deadline", &["managed_prerequisite_deadline_stops_once_and_preserves_final_dispatch", "managed_verification_never_redispatches_an_exhausted_prepared_start", "hosted_verification_respects_prepared_hold_in_every_observed_checkout"]),
    ("ci_hci_candidate_pr_base", &["repository_gate_inventory::preflight::candidate_pr_base_tests::candidate_pr_base_is_explicit_or_exact_local_bound_tracking_not_release_base"]),
    ("ci_hci_legacy_reopen_bound_remote", &["legacy_reopen_uses_the_exact_bound_remote_never_guesses"]),
    ("ci_hci_adopter_install_cleanup", &["adopter_cleanup::install_cleanup_tests::install_cleanup_reports_a_persistent_removal_error_and_leaves_the_target", "adopter_cleanup::install_cleanup_tests::install_cleanup_retries_a_transient_removal_error_and_preserves_neighbors"]),
    ("ci_hci_delegated_scope_protected_paths", &["archived_reopen::scope_review_legacy_parity_tests::delegated_scope_grant_refuses_protected_paths_without_writes"]),
    ("ci_hci_reopened_finish_legacy", &["verification_whose_identity_still_matches_is_reused_after_reopen", "reopened_report_without_exact_current_custody_is_preserved", "verification_is_stale_once_the_contract_is_corrected"]),
    ("ci_hci_reopened_finish_modern", &["archived_reopen::strict_delegated::tests::modern_reopened_finish_recovers_after_required_verification", "archived_reopen::strict_delegated::tests::strict_reopen_preserves_archive_when_captured_artifact_changes_after_final_readback"]),
    ("ci_hci_mcp_lifecycle_rechecks", &["runtime_preflight_waits_for_lifecycle_lock_and_rechecks_admission", "runtime_controls_wait_for_lifecycle_lock_and_recheck_admission_before_receipt_write"]),
    ("ci_hci_mcp_transport_line_limit", &["rpc_transport_limit_counts_line_bytes_and_identifies_the_transport", "legacy_wire_diagnostic_does_not_replace_transport_or_close_a_normal_session"]),
    ("ci_hci_delegated_reopen_cli", &["tests::delegated_reopen_cli_routes_only_the_embedded_authorized_observer"]),
    ("ci_hci_historical_artifact_handoff_inventory", &["repository_gate_inventory::historical_artifact_handoff::tests::real_handoff_sites_reject_detached_or_missing_guards", "repository_gate_inventory::historical_artifact_handoff::tests::detached_macro_is_not_an_admission_check", "repository_gate_inventory::historical_artifact_handoff::tests::production_gate_rejects_an_omitted_evidence_binding"]),
    ("ci_hci_optional_verification_dispatch", &[
        "verification_workflow_refuses_drift_in_triggers_authority_commands_and_artifacts",
        "real_dispatcher_requires_owner_main_exact_sha_and_native_case",
        "diagnostic_single_suite_cannot_borrow_a_named_footer_or_official_evidence",
        "real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic",
    ]),
    ("ci_hci_mixed_governance_interruption", &["governance_controls::mixed_governance_publication::tests::mixed_governance_cut_requires_the_expected_marker_contents","governance_controls::mixed_governance_publication::tests::mixed_governance_exact_request_resumes_at_each_real_process_cut","governance_controls::mixed_governance_publication::tests::mixed_governance_receipt_loss_restores_only_the_exact_incomplete_prefix","governance_controls::mixed_governance_publication::tests::mixed_governance_revoked_caller_cannot_resume_receipt_only_state","governance_controls::mixed_governance_publication::tests::mixed_governance_no_intent_cannot_claim_legacy_receipt_or_foreign_prefix","governance_controls::mixed_governance_publication::tests::mixed_governance_pending_work_item_does_not_block_unrelated_controls_or_retirement"]),
    ("ci_hci_mcp_mixed_governance_publication", &["mcp_mixed_control_validation_precedes_summary_and_receipt_publication"]),
    ("ci_hci_mcp_pause_unconfirmed_refusal", &["pause_unknown::mcp_pause_refuses_an_unconfirmed_or_obsolete_composition_without_releasing_anything"]),
    ("ci_hci_mcp_supersede_recovery", &["mcp_supersede_requires_reciprocal_existing_binding_and_appends_once"]),
    ("ci_hci_successor_publication_recovery", &["lifecycle::recovery_retry_consumption_tests::successor_publication_process_exit_and_resubmission"]),
    ("ci_hci_mcp_successor_recovery", &["mcp_successor_recovery_links_same_request_and_rejects_a_competing_item"]),
    ("ci_hci_mcp_legacy_closeout_extension", &["complete_source_parity::mcp_extend_and_resume_extension_require_exact_bound_obligation"]),
    ("ci_hci_mcp_coordination_track_unknown", &["track_unknown::mcp_tracks_only_the_current_unresolved_composition_without_execution"]),
    ("ci_hci_mcp_evidence_class_record", &["mcp_evidence_class_record_binds_stage_contract_and_file_digest"]),
    ("ci_hci_mcp_evidence_observation_boundary", &["evidence_get_reads_only_bounded_canonical_repository_records"]),
    ("ci_hci_mcp_intent_alignment_control", &["mcp_intent_alignment_records_only_structurally_complete_claims"]),
    ("ci_hci_mcp_standard_controls_atomic_projection", &["mcp_standard_overlay_never_partially_writes_summary"]),
    ("ci_hci_mcp_final_dimensions_control_boundary", &["mcp_final_dimensions_only_publishes_current_repository_and_runtime_receipts"]),
    ("ci_hci_mcp_coordination_pause_request", &["mcp_pause_request_requires_current_target_and_never_claims_a_safe_stop"]),
    ("ci_hci_mcp_coordination_resume_binding", &["mcp_coordination_resume_updates_only_exact_safely_paused_requests"]),
    ("ci_hci_mcp_selected_lineage_record", &["selected_lineage_mcp_records_and_replays_only_the_exact_archive_binding"]),
    ("ci_hci_managed_summary_write", &["cli_and_mcp_controls_write_only_current_scoped_summary"]),
    ("ci_hci_object_execution_batch", &["non_rust_two_wi_batch_has_real_effects_only_for_exact_current_authorized_host_calls"]),
    ("ci_hci_object_execution_decision", &["only_exact_current_protected_effect_can_proceed", "untrusted_unknown_and_unverified_routes_never_acquire_authority", "current_project_rules_only_restrict_an_exact_builtin_admission"]),
    ("ci_hci_object_execution_lifecycle", &["exact_registered_invocation_delivers_once_and_a_wrong_object_delivers_nothing", "a_lost_reply_keeps_the_exact_claim_without_restarting_the_receiver", "untrusted_unsupported_and_stale_requests_leave_the_receiver_untouched", "active_configured_rules_decide_exact_registered_selector_before_receiver"]),
    ("ci_hci_object_execution_mcp", &["actual_mcp_stdio_runs_only_the_host_bound_effect_with_current_authority", "actual_mcp_stdio_preserves_unknown_result_and_does_not_repeat_after_reconnect"]),
    ("ci_hci_object_execution_stock_refusal", &["mcp_command_serves_json_rpc_over_stdio"]),
    ("ci_hci_object_scope_policy", &["real_scope_generation_amendment_and_preflight_use_one_synchronized_policy"]),
    ("ci_hci_release_action_references", &["workflow_structure::action_references::tests::release_workflow_action_pinning_accepts_current_yaml_pinned_and_local_routes", "workflow_structure::action_references::tests::release_workflow_action_pinning_rejects_unpinned_steps_and_jobs_without_execution", "workflow_structure::mac_release_strip::tests::keeps_native_mac_strip_provisioning_before_all_stripped_builds"]),
    ("ci_hci_v4_configured_post_merge_target", &["resource_lifecycle::post_merge_sync_tests::github_v4_writer_binds_configured_project_and_exact_development_ref", "resource_lifecycle::post_merge_sync_tests::gitlab_v4_writer_uses_configured_upstream_develop_without_widening_authority", "resource_lifecycle::post_merge_sync_tests::gitlab_finalization_requires_authorized_durable_evidence_at_the_work_item_writer"]),
    ("ci_hci_ordinary_finish_status_busy", &["lifecycle_lock_guard::ordinary_finish::finish_status_observes_real_writer_busy_without_wait_or_cross_item_blocking"]),
    ("ci_hci_existing_final_effect_authority", &["resource_lifecycle::ordinary_cleanup::effect_boundary_tests::changed_close_stops_only_the_remaining_real_git_cleanup_effect", "resource_lifecycle::ordinary_cleanup::effect_boundary_tests::ordinary_cleanup_effect_rechecks_authority_per_operation_without_replaying"]),
    ("ci_hci_scenario_coverage_completion", &["high_risk_scenario_coverage_fails_closed_until_verified", "scenario_shape_is_checked_without_making_low_risk_coverage_mandatory", "high_risk_scenario_coverage_stops_at_preflight_for_human_review"]),
    ("ci_hci_mcp_scenario_coverage_record", &["mcp_scenario_coverage_records_a_plan_without_marking_it_verified"]),
    ("ci_hci_mcp_hosted_handoff_publication", &["hosted_handoff_mcp_first_publication_requires_exact_open_review_and_current_binding"]),
    ("ci_hci_mcp_batch_ledger_committed_read", &["mcp_batch_ledger_observes_committed_state_without_waiting_for_or_repairing_writers"]),
    ("ci_hci_mcp_initial_activation_source_selection", &["mcp_unprepared_start_activates_initial_sources_without_amending_existing_declaration"]),
    ("ci_hci_resource_quarantine_projection", &["legacy_resource_quarantine_is_visible_in_cli_and_mcp_without_releasing"]),
    ("ci_hci_logical_retirement_commit", &[
        "logical_resource_retirement::signed_logical_retirement_keeps_held_and_unrelated_evidence_byte_exact",
        "logical_resource_retirement::logical_retirement_never_records_a_proof_for_a_newer_generation_or_another_store",
        "logical_resource_retirement::exact_logical_retirement_blocks_only_new_assignment_and_preserves_replay",
        "logical_resource_retirement::exact_marker_holds_without_conflicting_live_row_and_does_not_assert_approval",
    ]),
    ("ci_hci_logical_retirement_verification", &[
        "logical_retirement::tests::detached_logical_retirement_verifies_only_for_independent_trusted_host",
        "logical_retirement::tests::detached_logical_retirement_rejects_forgery_scope_drift_and_invalid_wire",
    ]),
    ("ci_hci_backfill_publication_fence", &[
        "cleanup_recheck::discovery::backfill_tests::stale_backfill_writer_cannot_publish_after_snapshot_aba",
        "cleanup_recheck::discovery::backfill_tests::backfill_missing_generation_cannot_cross_first_commit_or_a_replaced_directory",
        "cleanup_recheck::discovery::backfill_tests::backfill_loses_authority_at_the_real_marker_rename",
        "cleanup_recheck::discovery::backfill_tests::backfill_process_interruption_keeps_v1_marker_atomic_and_reopens",
        "cleanup_recheck::tests::cleanup_discovery_incrementally_indexes_git_imported_archives",
    ]),
    ("ci_hci_scoped_resource_conflict", &[
        "stale_generation_cannot_release_an_existing_resource_reservation",
        "legacy_resource_projection::legacy_reservation_is_visible_without_mutating_or_blocking_unrelated_work",
    ]),
    ("ci_hci_composition_launch_custody", &["attempt_record_filename_is_portable_and_preserves_logical_identity", "persistence_error_after_worktree_creation_cleans_the_temporary_worktree"]),
    ("ci_hci_composition_timed_out_cleanup", &["timed_out_node_is_durable_and_reports_cleanup"]),
    ("ci_hci_composition_scope_handoff", &["parallel_handoff::parallel_composition_handoff_waits_then_isolates_unconfirmed_cleanup"]),
    ("ci_hci_hosted_quality_summary", &["actual_summary_paths_preserve_red_unknown_and_unstarted_phases", "ordinary_workflow_binds_the_report_to_observed_phase_outcomes_only", "mac_local_shard_plan_runs_every_role_and_retains_the_first_red"]),
    ("ci_hci_composition_scope_custody", &["composition_scope_store::tests::durable_armed_claim_isolates_only_conflicts_and_outlives_the_parent_lock", "composition_scope_store::tests::composition_conflict_uses_owner_outcome_and_distinguishes_wait_from_handoff"]),
    ("ci_hci_mcp_composition_backend_admission", &["cli_and_mcp_composition_share_exact_runtime_supervisor_and_outcomes"]),
    ("ci_hci_quarantined_close_usage", &["supersede_quarantines_a_bound_optional_archive_report_mismatch", "supersede_accepts_a_successor_bound_before_a_predecessor_amendment"]),
    ("ci_hci_advisory_usage_archive", &["optional_fresh_usage_failure_does_not_block_native_archive_after_finish"]),
    ("ci_hci_mcp_start_cleanup_discovery", &["tests::cleanup_discovery_requires_committed_checkpoint"]),
    ("ci_hci_repository_migration_completion", &["repository_migration::tests::migration_publication_cutpoints_never_report_compatible_without_terminal_confirmation", "repository_migration::tests::migration_forward_rejects_unknown_plans_and_external_member_divergence", "repository_migration::tests::migration_forward_refuses_unowned_historical_directory_without_publishing", "repository_migration::tests::incomplete_protocol_cannot_hide_an_approved_migration_from_managed_entry", "repository_migration::tests::migration_recovery_requires_the_original_approved_intent_and_published_pointer"]),
    ("ci_hci_repository_migration_entry", &["managed_schema_migration_refuses_active_work_and_preserves_current_source", "managed_schema_migration_receipt_destination_failure_keeps_original_schema", "managed_schema_migration_refuses_linked_and_unknown_checkout_work", "same_schema_compatibility_preserves_runtime_independent_repository_bytes", "pending_migration_is_read_only_and_visible_from_real_cli_and_mcp_observers"]),
    ("ci_hci_cleanup_discovery_deadline", &["stalled_cleanup_discovery_does_not_block_cli_or_mcp_checkpoint"]),
    ("ci_hci_start_cleanup_discovery", &["archive_is_not_blocked_by_the_live_cleanup_discovery_publisher"]),
    (
        "ci_hci_parallel_slot_identity",
        &[
            "contract_boundary_overlap_is_conservative_and_windows_safe",
            "binding_boundary_preserves_contract_readability_for_preflight_and_lifecycle",
            "malformed_or_missing_boundary_fails_closed_for_slot_acquisition",
            "slot_capacity_and_duplicate_work_item_are_race_safe",
            "a_vacant_earlier_slot_cannot_hide_an_existing_work_item_lease",
            "a_legacy_marker_and_delayed_release_do_not_stop_a_replacement_slot",
            "first_use_parallel_directories_are_created_race_safe",
            "slots_are_isolated_between_repositories",
        ],
    ),
    (
        "ci_hci_prepared_start_cli",
        &[
            "idle_checkpoint::prepared_preflight_pauses_only_the_affected_work_item_across_cli_and_mcp",
            "idle_checkpoint::prepared_start_stops_repeating_the_same_blocked_checkpoint_and_preserves_a_safe_exit",
            "governance_reachability_prepared_start_makes_the_real_checkpoint_available",
            "native_sourced_start_resumes_from_its_original_scaffold_intent",
            "native_start_activates_an_empty_scaffold_with_initial_sources_not_an_amendment",
            "native_start_preserves_exact_existing_activation_sources_and_refuses_an_append",
            "native_start_reopens_from_both_sides_of_the_durable_checkpoint_without_redispatch",
            "native_start_recovers_a_known_missing_source_through_the_same_item_amendment",
        ],
    ),
    (
        "ci_hci_prepared_start_kernel",
        &[
            "governance_reachability::tests::changing_rules_invalidates_both_previous_results",
            "governance_reachability::tests::loop_with_a_legitimate_exit_is_allowed",
            "governance_reachability::tests::mutual_wait_in_a_reachable_branch_fails_despite_another_successful_branch",
            "governance_reachability::tests::nominal_path_cannot_pass_with_only_a_safe_handoff",
            "governance_reachability::tests::prepared_start_automatic_self_loop_fails_even_with_a_success_exit",
            "governance_reachability::tests::prepared_start_closed_admission_never_offers_checkpoint_attempt",
            "governance_reachability::tests::prepared_start_explicit_resume_can_restart_then_reach_checkpoint",
            "governance_reachability::tests::prepared_start_normal_admission_reaches_the_checkpoint_attempt",
            "governance_reachability::tests::reachable_three_step_automatic_retry_fails_despite_healthy_alternate_exit",
            "governance_reachability::tests::registering_a_workflow_without_checks_refuses_coverage",
            "governance_reachability::tests::removing_recovery_handoff_leaves_a_reachable_branch_without_exit",
            "governance_reachability::tests::unchanged_action_that_now_needs_an_unavailable_fact_is_not_an_exit",
        ],
    ),
    (
        "ci_hci_prepared_start_mcp",
        &[
            "governance_reachability_mcp_prepared_start_persists_preflight_and_exactly_one_checkpoint",
            "governance_reachability_mcp_prepared_start_preserves_human_review_without_checkpointing",
        ],
    ),
    (
        "ci_hci_prepared_start_mcp_authority",
        &["mcp_hci_start_continues_the_same_item_after_bound_owner_confirmation"],
    ),
    (
        "ci_hci_checkpoint_recovery_cli",
        &[
            "checkpoint_identity_cli::checkpoint_retries_at_its_own_step_after_topic_identity_is_restored",
            "checkpoint_identity_cli::contradictory_native_checkpoint_vetoes_exact_legacy_candidate_ownership",
        ],
    ),
    (SCOPE_RECOVERY_GATE, &[SCOPE_RECOVERY_NATIVE]),
    (
        "ci_hci_activation_publication_prefix",
        &[
            "contract_amendment::tests::trusted_activation_custody_recovers_each_exact_durable_prefix",
            "contract_amendment::tests::trusted_activation_custody_does_not_retrofit_no_history_or_task_policy",
        ],
    ),
    (
        "ci_hci_workspace_timeout_cli",
        &["workspace_runner_rejects_timeouts_outside_the_budget"],
    ),
    (
        "ci_hci_dependency_audit_cli",
        &["dependency_audit_reports_clean_hit_and_unavailable"],
    ),
    (
        "ci_hci_receipt_replacement_completed",
        &["completed_receipt_is_unchanged_by_replay_or_conflicting_results"],
    ),
    (
        "ci_hci_receipt_replacement_retry",
        &["failed_phase_is_recorded_and_success_replaces_only_the_latest_result"],
    ),
    (
        "ci_hci_composition_outcome",
        &[
            "composition::composition_outcome_adapter_tests::unresolved_success_never_completes_execution_evidence",
            "composition::composition_outcome_adapter_tests::started_without_terminal_result_stays_unknown_when_cleanup_is_cleaned",
            "composition::composition_outcome_adapter_tests::runtime_record_uncertainty_is_not_a_conclusive_command_failure",
            "composition::composition_outcome_adapter_tests::finish_notification_does_not_clear_validated_process_custody",
            "composition::composition_outcome_adapter_tests::known_failure_keeps_uncertain_cleanup_in_a_separate_axis",
            "composition::composition_outcome_adapter_tests::only_unmixed_descendant_fallback_can_enter_managed_reconciliation",
        ],
    ),
    (
        OPTIONAL_VERIFICATION_CACHE_GATE,
        &[
            "optional_reuse_cache_held_lock_does_not_wait_or_publish",
            "optional_reuse_cache_contention_preserves_a_single_real_execution",
            "verification_cache_identity_controls::optional_reuse_cache_write_error_keeps_execution_and_existing_reuse",
            "verification_cache_identity_controls::optional_reuse_cache_parent_replacement_keeps_the_open_read_subject",
        ],
    ),
    (
        "ci_hci_verification_restart",
        &[
            "verification_restart_admission_tests::dispatch_without_post_spawn_observation_holds_only_the_exact_node",
            "verification_restart_admission_tests::exact_unresolved_started_node_is_held_after_reentry_but_observation_remains_available",
            "verification_restart_admission_known_exit_with_owned_cleanup_allows_one_new_dispatch",
        ],
    ),
    (
        "ci_hci_batch_authority_inheritance",
        &["withdrawn_parent_cannot_reserve_or_replay_a_batch_member", "registered_publication::registered_publication_batch_uses_actual_distinct_worktrees_and_exact_snapshots", "governance::runtime::qualified_local::capacity_native_tests::fresh_authorized_children_share_a_real_capacity_send_after_real_bootstrap", "governance::runtime::qualified_local::capacity_native_tests::changed_ordinary_contract_at_transport_refuses_without_sending", "rule_runtime_attempt_journal::parent_spend::tests::restart_before_any_receiver_call_still_keeps_the_irreversible_claim", "rule_runtime_attempt_journal::parent_spend::tests::two_legitimate_children_share_one_durable_send_even_if_the_reply_is_lost"],
    ),
    (ARCHIVED_DERIVATIVE_GATE, &[ARCHIVED_DERIVATIVE_NATIVE_TEST]),
    (SCOPE_OLD_GREEN_GATE, &[SCOPE_OLD_GREEN_NATIVE]),
    (
        ORDINARY_FINISH_GATE,
        &[
            "lifecycle::recovery_retry_consumption_tests::ordinary_finish_changed_owned_pending_is_invalidated_without_replaying_or_moving_evidence",
            "lifecycle::recovery_retry_consumption_tests::ordinary_finish_recovers_late_process_exit_and_retires_before_replacement",
            "lifecycle::recovery_retry_consumption_tests::ordinary_finish_refuses_every_changed_inspected_predecessor_without_adoption",
            "lifecycle::recovery_retry_consumption_tests::ordinary_finish_rechecks_real_policy_deadline_before_summary_visibility",
        ],
    ),
    (
        ORDINARY_FINISH_WITHDRAWAL_GATE,
        &[ORDINARY_FINISH_WITHDRAWAL_NATIVE],
    ),
    (ATTEMPT_ADVISORY_GATE, &[ATTEMPT_ADVISORY_NATIVE]),
    (FILE_SIZE_NATIVE_GATE, &[FILE_SIZE_NATIVE]),
    (PUBLISHED_PREDECESSOR_GATE, &[PUBLISHED_PREDECESSOR_NATIVE]),
    (
        CHECKLIST_PREPARATION_GATE,
        &[
            CHECKLIST_PREPARATION_NATIVE,
            "wi_checklist_tracks_effective_scope_amendments_at_same_head_in_cli_and_mcp",
        ],
    ),
];

#[cfg(test)]
mod managed_rule_review_tests {
    use super::MANAGED_RULE_REVIEW_GATES;
    use super::super::{
        RULE_REVIEW_CANDIDATE_PATH, RULE_REVIEW_PROOF_FAMILIES, Route, exact_named_gate,
        named_native_gate_tests, selected_proofs, validate_native_gate_command,
    };

    #[test]
    fn rules_only_selects_exact_rule_proofs_and_release_keeps_full_family_set() {
        fn selected(route: Route, path: &str) -> std::collections::BTreeSet<&'static str> {
            selected_proofs(route, Some(&[path.to_owned()]))
                .into_iter()
                .map(|(key, _)| key)
                .collect()
        }
        let required = RULE_REVIEW_PROOF_FAMILIES.iter().copied().collect();
        assert_eq!(selected(Route::Quality, RULE_REVIEW_CANDIDATE_PATH), required);
        assert!(selected(Route::Quality, "docs/README.md").is_disjoint(&required));
        assert!(selected(Route::Release, "docs/README.md").is_superset(&required));
        assert!(selected(Route::Quality, ".ai/governance/unknown.toml").is_superset(&required));
    }

    #[test]
    fn registered_managed_rule_review_gates_require_every_exact_native_case() {
        let manifest: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../repository_gate_manifest.json"
        ))
        .unwrap();
        for (id, registered) in MANAGED_RULE_REVIEW_GATES.iter().copied() {
            let gate = exact_named_gate(&manifest, id).unwrap();
            let arguments: Vec<String> = serde_json::from_value(gate["command"].clone()).unwrap();
            let tests = named_native_gate_tests(id).unwrap();
            assert_eq!(tests, registered);
            assert!(validate_native_gate_command(id, &arguments, tests).is_ok());
            let mut incomplete = arguments.clone();
            incomplete.pop();
            assert!(validate_native_gate_command(id, &incomplete, tests).is_err());
            let unfiltered = arguments
                .into_iter()
                .take_while(|argument| argument != "--")
                .collect::<Vec<_>>();
            assert!(validate_native_gate_command(id, &unfiltered, tests).is_err());
        }
    }
}

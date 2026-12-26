use cockpit_verification::gate_plan::{GateDefinition, GateManifest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) enum ReleaseHost {
    #[serde(rename = "x86_64-unknown-linux-gnu")]
    LinuxX64,
    #[serde(rename = "aarch64-unknown-linux-gnu")]
    LinuxArm64,
    #[serde(rename = "x86_64-apple-darwin")]
    MacX64,
    #[serde(rename = "aarch64-apple-darwin")]
    MacArm64,
    #[serde(rename = "x86_64-pc-windows-msvc")]
    WindowsX64,
}

impl ReleaseHost {
    pub(crate) const ALL: [Self; 5] = [
        Self::LinuxX64,
        Self::LinuxArm64,
        Self::MacX64,
        Self::MacArm64,
        Self::WindowsX64,
    ];

    pub(crate) fn current() -> Result<Self, String> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Ok(Self::LinuxX64),
            ("linux", "aarch64") => Ok(Self::LinuxArm64),
            ("macos", "x86_64") => Ok(Self::MacX64),
            ("macos", "aarch64") => Ok(Self::MacArm64),
            ("windows", "x86_64") => Ok(Self::WindowsX64),
            (os, arch) => Err(format!("unsupported release native host {os}/{arch}")),
        }
    }

    pub(crate) const fn as_target(self) -> &'static str {
        match self {
            Self::LinuxX64 => "x86_64-unknown-linux-gnu",
            Self::LinuxArm64 => "aarch64-unknown-linux-gnu",
            Self::MacX64 => "x86_64-apple-darwin",
            Self::MacArm64 => "aarch64-apple-darwin",
            Self::WindowsX64 => "x86_64-pc-windows-msvc",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExcludedSelector {
    pub(crate) selector: String,
    pub(crate) eligible_witness_hosts: Vec<ReleaseHost>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ReleaseNativeApplicability {
    pub(crate) actual_command: Option<Vec<String>>,
    pub(crate) excluded_selectors: Vec<ExcludedSelector>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Mode {
    Whole,
    Filter,
    SignedSibling,
    WindowsWorkflowNative,
}

struct Rule {
    hosts: &'static [ReleaseHost],
    mode: Mode,
    selectors: &'static [&'static str],
}

const UNIX: &[ReleaseHost] = &[
    ReleaseHost::LinuxX64,
    ReleaseHost::LinuxArm64,
    ReleaseHost::MacX64,
    ReleaseHost::MacArm64,
];
const MAC: &[ReleaseHost] = &[ReleaseHost::MacX64, ReleaseHost::MacArm64];
const WIN: &[ReleaseHost] = &[ReleaseHost::WindowsX64];
const NON_LINUX: &[ReleaseHost] = &[
    ReleaseHost::MacX64,
    ReleaseHost::MacArm64,
    ReleaseHost::WindowsX64,
];

pub(crate) const WORKFLOW_UNIX_NATIVE_CASES: &[&str] = &[
    "development_dispatcher_uses_the_immutable_revision_without_an_interpreter",
    "fixed_corpus_real_git_checkout_preserves_bytes_and_attribute_scope",
    "local_rust_entry_selects_two_real_cargo_packages_and_reports_failure",
    "mac_runner_routes_use_only_github_hosted_labels",
    "quality_revision_binding_blocks_unbound_route_before_package_launch",
    "reconstructed_repository_without_work_item_history_receives_ordinary_route_receipt",
    "workflow_ci_planning_keeps_scheduling_first_and_legacy_slice_semantics",
    "workflow_ci_scheduling_limits_cancellation_and_excludes_light_routes",
    "workflow_development_dispatcher_tests_only_the_selected_package",
    "workflow_development_phase_keeps_child_output_and_first_failure_order",
    "workflow_mac_workspace_suite_configuration_preserves_failure_order",
    "workflow_ordinary_no_history_phase_uses_the_real_resolver_in_an_isolated_git_repository",
    "workflow_parallel_guidance_checks_every_document_without_writing",
    "workflow_prechecks_precede_build_and_inspect_the_release_source",
    "workflow_quality_source_declarations_preserve_first_failure_and_do_not_write",
    "workflow_revision_diagnostics_check_order_and_are_read_only",
    "workflow_source_facts_keep_head_and_checkout_failures_separate",
    "workflow_validation_fanout_checks_the_complete_declaration_read_only",
    "workflow_warning_and_artifact_policy_keeps_the_original_failure_order",
    "workflow_warning_policy_requires_rustdoc_clippy_and_bounded_release_checks",
    "workflow_windows_aggregate_checks_source_without_running_suites",
    "workflow_windows_aggregate_requires_both_successful_suites",
    "workflow_windows_local_runner_rejects_unchecked_success_or_missing_receipt",
];

pub(crate) fn plan(
    host: ReleaseHost,
    gate: &GateDefinition,
) -> Result<ReleaseNativeApplicability, String> {
    let mut result = ReleaseNativeApplicability {
        actual_command: Some(gate.command.clone()),
        excluded_selectors: Vec::new(),
    };
    let Some((expected_digest, rules)) = policies(&gate.id) else {
        return Ok(result);
    };
    let canonical = serde_json::to_vec(&gate.command).map_err(|error| error.to_string())?;
    if format!("{:x}", Sha256::digest(&canonical)) != expected_digest {
        return Err(format!(
            "release applicability command changed for {}; re-review native selectors",
            gate.id
        ));
    }
    let Some(rule) = rules.iter().find(|rule| rule.hosts.contains(&host)) else {
        return Ok(result);
    };
    result.actual_command = match rule.mode {
        Mode::Whole => None,
        Mode::Filter => Some(exclude_filters(&gate.command, rule.selectors)?),
        Mode::SignedSibling => Some(gate.command.clone()),
        Mode::WindowsWorkflowNative => {
            let mut command = gate.command.clone();
            let last = command
                .last_mut()
                .ok_or("missing workflow convergence phase")?;
            if last != "full-shared-convergence" {
                return Err("unexpected workflow convergence phase".into());
            }
            *last = "full-windows-native-convergence".into();
            Some(command)
        }
    };
    for selector in rule.selectors {
        let eligible_witness_hosts = ReleaseHost::ALL
            .into_iter()
            .filter(|candidate| {
                *candidate != host
                    && !rules.iter().any(|other| {
                        other.hosts.contains(candidate)
                            && (other.mode == Mode::Whole || other.selectors.contains(selector))
                    })
            })
            .collect::<Vec<_>>();
        if eligible_witness_hosts.is_empty() {
            return Err(format!(
                "no native sibling witness for {}: {selector}",
                gate.id
            ));
        }
        result.excluded_selectors.push(ExcludedSelector {
            selector: (*selector).into(),
            eligible_witness_hosts,
        });
    }
    Ok(result)
}

pub(crate) fn validate_all_hosts(manifest: &GateManifest) -> Result<(), String> {
    let mut errors = Vec::new();
    for gate in &manifest.gates {
        for host in ReleaseHost::ALL {
            if let Err(error) = plan(host, gate) {
                errors.push(format!("{}: {error}", host.as_target()));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

fn exclude_filters(command: &[String], selectors: &[&str]) -> Result<Vec<String>, String> {
    let delimiter = command
        .iter()
        .position(|arg| arg == "--")
        .ok_or("release filter command lacks runtime delimiter")?;
    let filters = &command[delimiter + 1..];
    for selector in selectors {
        if filters
            .iter()
            .filter(|arg| arg.as_str() == *selector)
            .count()
            != 1
        {
            return Err(format!("release filter {selector} missing or duplicated"));
        }
    }
    let remaining = filters
        .iter()
        .filter(|arg| !selectors.contains(&arg.as_str()))
        .collect::<Vec<_>>();
    if !remaining.iter().any(|arg| !arg.starts_with('-')) {
        return Err("release filter would execute an unbounded or empty selection".into());
    }
    let mut actual = command[..=delimiter].to_vec();
    actual.extend(remaining.into_iter().cloned());
    Ok(actual)
}

fn policies(id: &str) -> Option<(&'static str, &'static [Rule])> {
    Some(match id {
        "ci_governance_integrity_native_event_metadata_regression" => (
            "bcb291376e7dedce715d10a6795add36237e4f531a9f8b3c3b06a0ee9d14f779",
            &[Rule {
                hosts: MAC,
                mode: Mode::Whole,
                selectors: &["*"],
            }],
        ),
        "ci_governance_integrity_regression" => (
            "919db8d4ae56dcad60da2321d1405902d82cea9234703818b40394069fac2a6d",
            &[
                Rule {
                    hosts: UNIX,
                    mode: Mode::Filter,
                    selectors: &["history_reads_reject_windows_reparse_parent"],
                },
                Rule {
                    hosts: WIN,
                    mode: Mode::Filter,
                    selectors: &["lower_historical_json_read_cannot_follow_replaced_parent"],
                },
            ],
        ),
        "ci_governance_native_git_prepare" => (
            "c9c03bf930f7469dbe7de33bf4589481c9c2dc7e02f1719cdf0dfa47b6120401",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &[
                    "local_candidate::local_material_candidate_lock_tests::configured_local_candidate_accepts_same_physical_checkout_only",
                ],
            }],
        ),
        "ci_hci_backfill_publication_fence" => (
            "073c71a86bc8f2b28270073769d9cb116ea0aed5e6e56a57889b7641aa0fa865",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &[
                    "cleanup_recheck::discovery::backfill_tests::stale_backfill_writer_cannot_publish_after_snapshot_aba",
                    "cleanup_recheck::discovery::backfill_tests::backfill_missing_generation_cannot_cross_first_commit_or_a_replaced_directory",
                    "cleanup_recheck::discovery::backfill_tests::backfill_loses_authority_at_the_real_marker_rename",
                    "cleanup_recheck::discovery::backfill_tests::backfill_process_interruption_keeps_v1_marker_atomic_and_reopens",
                ],
            }],
        ),
        "ci_hci_composition_launch_custody" => (
            "08a1865a6afab566a9e4b71f0b9a6d146084bd529d844d5738c48d755e6d0d45",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &[
                    "persistence_error_after_worktree_creation_cleans_the_temporary_worktree",
                ],
            }],
        ),
        "ci_hci_composition_target_observation_budget" => (
            "17499d551f628bd6770b789be05fac00ffbd3b6edabea3d95880f43f9049afe0",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &[
                    "collaboration::outcome_publication_tests::stalled_composition_target_git_is_bounded_and_releases_shared_phase",
                ],
            }],
        ),
        "ci_hci_coordination_committed_receipt_projection" => (
            "b87f496f66c57220092c6ba4c2c3ee699caa1eba103a0051967fb45d598f3668",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &[
                    "committed_coordination_registration_survives_projection_io_failure_in_cli_and_mcp",
                ],
            }],
        ),
        "ci_hci_dependency_audit_cli" => (
            "7e277dc4dd81b296be9b0d034c482e93abe012c0a5849e07cc3d97597b2eeba7",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["dependency_audit_reports_clean_hit_and_unavailable"],
            }],
        ),
        "ci_hci_first_source_release_public_rerun" => (
            "f9ef0f30408b63891df88e3005830285ed03a390eeb18f07e719b93b97047e64",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &[
                    "same_tag_first_release_rerun_uses_earliest_handoff_when_no_later_handoff_exists",
                    "missing_first_release_install_receipt_allows_fresh_read_only_acceptance",
                    "existing_partial_install_identity_cannot_be_discarded_and_complete_identity_can_resume",
                    "release_workflow_first_source_rerun_orders_staged_install_and_refreshes_public_evidence",
                    "public_pair_keeps_roles_and_results_independent",
                ],
            }],
        ),
        "ci_hci_governance_rule_publication" => (
            "d05cb98da70ec4817e6380b7528e7b0e653b8a910fa32f60b0322daa5e849eca",
            &[Rule {
                hosts: WIN,
                mode: Mode::SignedSibling,
                selectors: &[
                    "local_git_custody::one_state::restart_cases::signed_stale_epoch_after_reopen_is_denied_and_lost_reply_never_republishes",
                ],
            }],
        ),
        "ci_hci_hosted_proof_phase_completion" => (
            "9749d92556fd4b73f4da7ba4e3040913b7d0c250f297b798fa962481ee09b8fc",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &[
                    "bounded_phase_tests::hosted_proof_phase_timeout_reports_failure_without_waiting_for_a_late_green",
                    "bounded_phase_tests::hosted_proof_phase_preserves_real_child_status_and_bounds_inherited_output",
                    "bounded_phase_tests::hosted_proof_phase_refuses_truncated_child_evidence",
                    "bounded_phase_tests::hosted_proof_phase_gate_refuses_another_manifest_id_bin_or_flags",
                    "bounded_phase_tests::hosted_independent_blob_custody_rejects_late_stream",
                    "proof_impact_regressions::native_hci_impact_rebinds_receipt_to_the_actual_tested_pr",
                ],
            }],
        ),
        "ci_hci_hosted_worktree_prepare_identity" => (
            "8a91af0adce8458cd614bdcb0ac6692667cfe926fd0e8624522141404ee24da9",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &[
                    "interrupted_hosted_prepare_has_a_bound_cleanup_exit_after_the_add_side_is_settled",
                    "witnessed_hosted_worktree_refuses_synchronized_head_drift_without_writes",
                ],
            }],
        ),
        "ci_hci_hosted_worktree_removal_resume" => (
            "46f6910bb7a1fb9fc3b8d90e6e3fb9d4a382eccc622af91c6e1328cd927afc8b",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["interrupted_cleanup_reopens_after_the_real_git_removal"],
            }],
        ),
        "ci_hci_managed_verification_prerequisite_deadline" => (
            "004831757385c3645010bf95a379c5dc9b1b58b2177bc8f34b8aa2c4ac0a1ade",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &[
                    "hosted_verification_respects_prepared_hold_in_every_observed_checkout",
                    "hosted_verification_refuses_incomplete_status_in_every_observed_checkout",
                ],
            }],
        ),
        "ci_hci_plain_outcome_observation" => (
            "876bba1eed01fb1064f7a745a1605c699242519fcc4294f05febbd56f35bcd57",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &[
                    "plain_outcome_cli_and_mcp_do_not_wait_for_a_live_writer",
                    "plain_outcome_cli_and_mcp_do_not_recover_a_retained_generation",
                    "plain_legacy_outcome_does_not_create_a_missing_lifecycle_lock",
                ],
            }],
        ),
        "ci_hci_status_publication_observation" => (
            "2edd7942586b73bffd9debc19e0990820e49004f7a7b73afd39133c2bc09f950",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["public_status_preserves_interrupted_verification_in_cli_and_mcp"],
            }],
        ),
        "ci_hci_verified_no_change_development" => (
            "198b8517b7476d58f864bf0ac676d67872c886b39d9b85265e7f6afc7ab220a9",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &[
                    "historical_and_route_parity::exact_clean_no_change_development_does_not_launch_gates",
                    "historical_and_route_parity::development_planning_stall_is_bounded_without_replacing_gate_receipts",
                    "historical_and_route_parity::unconfirmed_development_driver_cancellation_preserves_original_receipt",
                ],
            }],
        ),
        "ci_hci_windows_repository_shard_receipt" => (
            "2b578f53086f3f2126fd9eddb444447020b68bbe8ebc847433a0c2b816244b12",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &[
                    "workflow_windows_local_runner_rejects_unchecked_success_or_missing_receipt",
                ],
            }],
        ),
        "ci_historical_gate_applicability" => (
            "39f22fff89d7118a6444df70d3ed39ebb447444fdd27b82e778c7d418a79d473",
            &[Rule {
                hosts: WIN,
                mode: Mode::Filter,
                selectors: &["historical_applicability_shared_"],
            }],
        ),
        "ci_hosted_runtime_verification_regression" => (
            "14d2fb913df1afc1dc0af80f422be232c1f5a0b6028adecb01c24c8db96cd52a",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["*"],
            }],
        ),
        "ci_manifest_regression" => (
            "582c9a93990bf7896f0ec7ca7deb720c22ded1e26674c33edf2bbb6ad1f0ee09",
            &[
                Rule {
                    hosts: MAC,
                    mode: Mode::Filter,
                    selectors: &[
                        "hosted_pr_and_push_governance_read_archive_timing_per_work_item",
                        "rust_local_entry_reaps_manifest_timeout_child",
                        "legacy_documentation_applicability_executes_only_selected_gates",
                        "legacy_structured_diagnostics_are_persisted_and_failure_roots_are_deduplicated",
                        "hosted_gate_arguments_only_expose_registered_dispatch_inputs",
                        "hosted_gate_route_validation_keeps_existing_bindings_and_diagnostics",
                        "legacy_acceptance_output_",
                        "legacy_portable_dependency_",
                        "registered_hosted_runner_validates_manifest_and_preserves_diagnostics",
                        "legacy_manifest_runner_reruns_gates_and_keeps_promotion_receipt",
                        "legacy_manifest_retry_reruns_all_gates_with_portable_commands",
                        "registered_hosted_workspace_gate_binds_the_configured_current_runtime",
                        "gate_plan_distinguishes_missing_summary_from_failed_lookup",
                    ],
                },
                Rule {
                    hosts: WIN,
                    mode: Mode::Filter,
                    selectors: &[
                        "cargo_gate_refuses_native_zero_tests_and_accepts_the_exact_executed_test",
                        "local_workspace_package_gate_uses_internal_runner_without_shell_or_python",
                        "rust_local_entry_rejects_missing_route_receipt_before_launch",
                        "rust_local_entry_escalates_profile_for_failed_prerequisite",
                        "rust_local_entry_orders_dependencies_before_listed_dependents",
                        "rust_local_entry_reports_missing_executable_and_blocks_its_dependent",
                        "rust_local_entry_bounds_diagnostics_and_deduplicates_shared_failure_roots",
                        "native_local_subsecond_timeout_blocks_dependents_and_cleans_up",
                        "source_only_governance_integrity_uses_native_gate_execution",
                        "hosted_pr_and_push_governance_read_archive_timing_per_work_item",
                        "rust_local_entry_reaps_manifest_timeout_child",
                        "rust_local_entry_reports_sigterm_interruption_without_python",
                        "development_impact_relay_preserves_interruption_and_cleanup",
                        "rust_local_entry_preserves_manifest_structured_diagnostic",
                        "legacy_documentation_applicability_executes_only_selected_gates",
                        "registered_trilingual_parity_gate_runs_on_native_routes",
                        "legacy_structured_diagnostics_are_persisted_and_failure_roots_are_deduplicated",
                        "registered_source_policy_observes_candidate_metadata_without_dispatch",
                        "legacy_acceptance_output_",
                        "legacy_portable_dependency_",
                        "registered_hosted_runner_validates_manifest_and_preserves_diagnostics",
                        "legacy_manifest_runner_reruns_gates_and_keeps_promotion_receipt",
                        "legacy_manifest_retry_reruns_all_gates_with_portable_commands",
                        "registered_source_policy_allows_documentation_and_declarative_files",
                        "registered_source_policy_rejects_ordinary_script_additions_before_launch",
                        "registered_parity_gate_reports_missing_evidence_on_native_routes",
                        "governance_integrity_report_finalizer_sorts_deduplicates_and_writes_consumer_json",
                        "registered_hosted_workspace_gate_binds_the_configured_current_runtime",
                        "gate_plan_distinguishes_missing_summary_from_failed_lookup",
                        "symlink_to_valid_regular_receipt_is_not_accepted",
                    ],
                },
            ],
        ),
        "ci_release_plan_resolution_regression" => (
            "aab05b199399a7ace07ee8a534be8c7f432d3a36e0399b7b0e2a942e626c1d9b",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["release_plan_resolution_"],
            }],
        ),
        "ci_work_item_resolution_regression" => (
            "c0313e98585a9cdecd18beca8d4e20039995fa0054ec30dabff403474545b6bd",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["*"],
            }],
        ),
        "ci_workflow_convergence" => (
            "d770c2002f9720be8f7c3495f3a2ccbc4a3d0c1267d914472f43d305a44caf0b",
            &[Rule {
                hosts: WIN,
                mode: Mode::WindowsWorkflowNative,
                selectors: WORKFLOW_UNIX_NATIVE_CASES,
            }],
        ),
        "ci_workspace_coverage_regression" => (
            "37e49e6ea38d9b8b528a2c4380065732be6db239f3d0c3df88af637bcc80cb19",
            &[Rule {
                hosts: NON_LINUX,
                mode: Mode::Whole,
                selectors: &[
                    "native_hosted_workspace_reuses_two_targeted_packages_without_reexecution",
                ],
            }],
        ),
        "conformance_cross_wi_coordination_processes" => (
            "7ae643385423efebb4aec1d36d31ad9eb452554fd4db3c23314b1f1e32953199",
            &[Rule {
                hosts: NON_LINUX,
                mode: Mode::Whole,
                selectors: &["*"],
            }],
        ),
        "release_adopter" => (
            "5f04712cda6eb202596202f36db00f9867b57e907e812d5652cca29aa47accc0",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["*"],
            }],
        ),
        "release_adopter_upgrade" => (
            "85dc9a1062425e399446de9a8559bed408ef16b5ff468e13042b5d99c0868dba",
            &[Rule {
                hosts: WIN,
                mode: Mode::Whole,
                selectors: &["*"],
            }],
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::{
        REGISTERED_REPOSITORY_GATE_MANIFEST, full_gate_inventory, load_manifest,
    };

    #[test]
    fn reviewed_release_inventory_has_all_five_native_host_dispositions() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        validate_all_hosts(&manifest).unwrap();
        let (ids, order) = full_gate_inventory(&manifest).unwrap();
        assert_eq!(ids.len(), 328);
        assert_eq!(order.len(), 328);
        let mut counts = [0usize; 3];
        for gate in &manifest.gates {
            for host in ReleaseHost::ALL {
                let result = plan(host, gate)
                    .unwrap_or_else(|error| panic!("{} {}: {error}", host.as_target(), gate.id));
                let excluded = &result.excluded_selectors;
                if result.actual_command.is_none() {
                    assert!(!excluded.is_empty());
                    counts[0] += 1;
                } else if !excluded.is_empty() {
                    counts[1] += 1;
                } else {
                    assert_eq!(result.actual_command.as_ref(), Some(&gate.command));
                    counts[2] += 1;
                }
                for witness in excluded {
                    assert!(!witness.eligible_witness_hosts.is_empty());
                    assert!(!witness.eligible_witness_hosts.contains(&host));
                    for eligible in &witness.eligible_witness_hosts {
                        let native = plan(*eligible, gate).unwrap();
                        assert!(native.actual_command.is_some());
                        assert!(
                            !native
                                .excluded_selectors
                                .iter()
                                .any(|other| other.selector == witness.selector)
                        );
                    }
                }
            }
        }
        assert_eq!(counts, [21, 18, 1601]);
    }

    #[test]
    fn changing_reviewed_commands_cannot_keep_an_exclusion() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let mut drift = manifest.clone();
        let changed_ids = drift
            .gates
            .iter_mut()
            .filter(|gate| policies(&gate.id).is_some())
            .take(2)
            .map(|gate| {
                gate.command.push("unexpected_selector".into());
                gate.id.clone()
            })
            .collect::<Vec<_>>();
        assert_eq!(changed_ids.len(), 2);
        let errors = validate_all_hosts(&drift).unwrap_err();
        assert_eq!(errors.lines().count(), 10);
        for id in &changed_ids {
            for host in ReleaseHost::ALL {
                assert!(errors.contains(&format!(
                    "{}: release applicability command changed for {}",
                    host.as_target(),
                    id
                )));
            }
        }
        for gate in &manifest.gates {
            if ReleaseHost::ALL
                .iter()
                .any(|host| !plan(*host, gate).unwrap().excluded_selectors.is_empty())
            {
                let mut changed = gate.clone();
                changed.command.push("unexpected_selector".into());
                for host in ReleaseHost::ALL {
                    assert!(
                        plan(host, &changed).is_err(),
                        "{} {}",
                        host.as_target(),
                        gate.id
                    );
                }
            }
        }
    }

    #[test]
    fn cross_wi_positive_supervision_requires_supported_native_hosts() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let positive = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "conformance_cross_wi_coordination_processes")
            .unwrap();
        let backend = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_hci_mcp_composition_backend_admission")
            .unwrap();
        for host in NON_LINUX {
            let result = plan(*host, positive).unwrap();
            assert!(
                result.actual_command.is_none(),
                "unsupported full cross-WI cache scenario"
            );
            assert_eq!(
                result.excluded_selectors,
                vec![ExcludedSelector {
                    selector: "*".into(),
                    eligible_witness_hosts: vec![ReleaseHost::LinuxX64, ReleaseHost::LinuxArm64,],
                }]
            );
            let observed = plan(*host, backend).unwrap();
            assert_eq!(observed.actual_command.as_ref(), Some(&backend.command));
            assert!(observed.excluded_selectors.is_empty());
        }
        for host in [ReleaseHost::LinuxX64, ReleaseHost::LinuxArm64] {
            let result = plan(host, positive).unwrap();
            assert_eq!(result.actual_command.as_ref(), Some(&positive.command));
            assert!(result.excluded_selectors.is_empty());
        }
        for id in [
            "ci_hci_composition_registered_scope_transition",
            "ci_hci_composition_scope_handoff",
            "ci_hci_coordination_recovery_binding",
            "ci_hci_mcp_coordination_impact_binding",
            "ci_hci_mcp_environment_drift_enrollment",
        ] {
            let gate = manifest.gates.iter().find(|gate| gate.id == id).unwrap();
            let observed = plan(ReleaseHost::WindowsX64, gate).unwrap();
            assert_eq!(observed.actual_command.as_ref(), Some(&gate.command));
            assert!(observed.excluded_selectors.is_empty());
        }
        let mut changed = positive.clone();
        changed.command.push("changed".into());
        for host in ReleaseHost::ALL {
            assert!(plan(host, &changed).is_err());
        }
    }

    #[test]
    fn windows_workflow_convergence_keeps_native_checks_and_requires_every_unix_case() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_workflow_convergence")
            .unwrap();
        let windows = plan(ReleaseHost::WindowsX64, gate).unwrap();
        let mut expected = gate.command.clone();
        assert_eq!(expected.pop().as_deref(), Some("full-shared-convergence"));
        expected.push("full-windows-native-convergence".into());
        assert_eq!(windows.actual_command, Some(expected));
        let source =
            syn::parse_file(include_str!("../tests/workflow_dynamic_convergence.rs")).unwrap();
        let cases = source
            .items
            .iter()
            .filter_map(|item| match item {
                syn::Item::Fn(f)
                    if f.attrs.iter().any(|a| a.path().is_ident("test"))
                        && !f.attrs.iter().any(|a| a.path().is_ident("ignore")) =>
                {
                    Some(f.sig.ident.to_string())
                }
                _ => None,
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert!(!cases.is_empty());
        assert_eq!(
            windows
                .excluded_selectors
                .iter()
                .map(|s| s.selector.clone())
                .collect::<std::collections::BTreeSet<_>>(),
            cases
        );
        for witness in &windows.excluded_selectors {
            assert_eq!(witness.eligible_witness_hosts, UNIX);
        }
        for host in UNIX {
            let positive = plan(*host, gate).unwrap();
            assert_eq!(positive.actual_command.as_ref(), Some(&gate.command));
            assert!(positive.excluded_selectors.is_empty());
        }
        let mut altered = gate.clone();
        altered.command.push("unexpected".into());
        assert!(plan(ReleaseHost::WindowsX64, &altered).is_err());
    }

    #[test]
    fn exact_selector_must_exist_once_and_after_runtime_delimiter() {
        let selectors = ["native_case"];
        for command in [
            vec!["cargo", "test", "--", "different_case"],
            vec!["cargo", "test", "--", "native_case", "native_case"],
            vec!["cargo", "test", "native_case", "--", "different_case"],
        ] {
            let command = command.into_iter().map(String::from).collect::<Vec<_>>();
            assert!(exclude_filters(&command, &selectors).is_err());
        }
    }
}

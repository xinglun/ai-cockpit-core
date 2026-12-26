use super::Binding;

pub(super) const BINDINGS: &[Binding] = &[
    Binding {
        path: "crates/cockpit-repository/src/verification_use_case/ordinary_route_metadata_rule.rs",
        anchors: &["rule"],
        digest: "8b0c5653988245da256f2524dd26bcae4a5559032441c362e9bf05b4d2a6f1ef",
    },
    Binding {
        path: "crates/cockpit-cli/tests/declared_success_fixture.rs",
        anchors: &["fn:frozen_ordinary_execution_permit_rejects_identity_drift_and_unsealed_calls"],
        digest: "d5761a60370b6f68cc3308548ea0597d9dbf06cc781831cef3999682c9915e1e",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
        anchors: &["rule"],
        digest: "33000eb319bab1be9390c7288c68d050d2babf67ef22a245a2c98d2fed010424",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome_rule.rs",
        anchors: &["rule"],
        digest: "c30332adfed5fb0368634967952145cf583780dc56bf8fb14c2c83af3d97bafe",
    },
    Binding {
        path: "crates/cockpit-repository/src/execution_context.rs",
        anchors: &[
            "fn:executable_identity_target",
            "fn:resolved_executable_identity",
            "fn:executable_components_digest",
            "fn:observed_executable_digest",
            "fn:locate_executable",
            "fn:resolve_executable",
            "fn:executable_link_unconfirmed",
            "fn:executable_scope_admitted",
            "fn:installed_outside_repository",
            "struct:LocatedExecutable",
            "struct:ResolvedExecutableIdentity",
            "struct:ExecutableComponent",
        ],
        digest: "442ceee80f6addda00f0a430b785ec52f297eb024ab85aa2b2a9afbfc41b98ef",
    },
    Binding {
        path: "crates/cockpit-verification/src/execution/policy_planning.rs",
        anchors: &["struct:VerificationResult"],
        digest: "aa31073baf3acafd6faf58168fd11c9cf43abd347cd863dc06799bda8c3dee70",
    },
    Binding {
        path: "crates/cockpit-evidence/src/lib.rs",
        anchors: &["struct:ReusableReceipt"],
        digest: "19a3f15308961e705716faf31b22a4461fd2abc5cd02afac7299f362894523eb",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_input_reference_lexical_rule.rs",
        anchors: &["rule"],
        digest: "d903b2a043a5a48701a5d0f8e665d6be39624070b15302b46a329e6b9273c27d",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_input_observation_compare.rs",
        anchors: &["rule"],
        digest: "f7e9dddc1da7f6be2f84473f0d5c7cccd15dc5ca8c435b94cad4784cacf29338",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_input_observation_rule.rs",
        anchors: &["rule"],
        digest: "c922bd0de87ee737d5f02ccdc510401caca64b34de500b072116a730961fffe5",
    },
    Binding {
        path: "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
        anchors: &["fn:current_explicit_input_observation_state"],
        digest: "2064e9971fdccbe212082868fd824e71650bd5eb7a8bc27c2d4540857cd01e22",
    },
    Binding {
        path: "crates/cockpit-verification/src/execution/receipt.rs",
        anchors: &[
            "enum:ReferenceOrigin",
            "enum:FileObservation",
            "struct:ObservedReference",
            "struct:InputObservations",
            "struct:ExplicitEffectObservation",
            "struct:PartialExecutionObservation",
            "struct:VerificationExecutionRecord",
            "struct:VerificationReceipt",
            "struct:VerificationCoverageManifest",
            "struct:VerificationPlanReceipt",
            "method:VerificationCoverageManifest::validate",
            "method:VerificationReceipt::validate_cost_observation",
        ],
        digest: "0fd90bc7b7979bb4ca4351316d07c5fd576d66157b756f0c8f358ed64f5a858d",
    },
    Binding {
        path: "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
        anchors: &["rule"],
        digest: "940129b49340204d811e980501fb40d9f393871a4dd1f8d4ff681f63d59d49e0",
    },
    Binding {
        path: "crates/cockpit-protocol/src/verification_environment_prefix.rs",
        anchors: &["rule"],
        digest: "123b7f7ab501028c292f3a2420a63e04e9885063d07adec0a9a10fe61b215ccb",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_input_observation.rs",
        anchors: &[
            "fn:normalized_relative_reference",
            "fn:direct_script_argument",
            "fn:observe_explicit_regular_file",
            "fn:observe_input_references",
            "fn:observe_declared_request",
            "fn:observe_declared_argv",
            "fn:has_explicit_input_obligation",
            "fn:explicitly_denied_reference",
            "mod:comparison",
            "use:comparison",
            "fn:attach_single_node_partial_observation",
        ],
        digest: "d8ba03c7f6cab0f2bc0e4b4704f907ec5d75dd89ebc515c2084d44603f10da0b",
    },
    Binding {
        path: "crates/cockpit-protocol/src/lib.rs",
        anchors: &["struct:RuntimeContext", "struct:TaskAuthorizationCaller"],
        digest: "12f882185720c08cbcac0bf1f1744ef35dec3ab0f37bb73664eba721607c443d",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_use_case.rs",
        anchors: &[
            "mod:frozen_declared_verification_plan",
            "enum:DeclaredVerificationPurpose",
            "struct:DeclaredVerificationPreflightInput",
            "struct:DeclaredVerificationHandoffInput",
            "struct:ResolvedDeclaredVerificationCommand",
            "struct:LocalVerificationRequestSchedule",
            "struct:DeclaredVerificationCommandSet",
            "enum:VerificationCommandExecutionMode",
            "struct:VerificationCommandExecutionInput",
            "struct:UnboundVerificationPermit",
            "method:UnboundVerificationPermit::mint",
            "struct:UnboundVerificationExecutionInput",
            "fn:schedule_local_verification_request",
            "fn:declared_command_node_id",
            "fn:normalize_explicit_work_item_verification_commands_for_preflight",
            "fn:request_matches_declaration",
            "fn:require_complete_declared_command_inventory",
            "fn:check_declared_verification_preconditions",
            "fn:resolve_declared_verification_commands",
            "fn:execute_verification_command",
            "fn:execute_unbound_verification_command",
            "fn:execute_in_mode",
            "fn:record_declared_verification_handoff",
            "mod:ordinary_execution_outcome",
            "use:ordinary_execution_outcome",
            "mod:ordinary_route_metadata_rule",
        ],
        digest: "13a521ae7925524528d454eda9b354a06779802c4566d2b2e18b19d52698d8b7",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
        anchors: &["rule"],
        digest: "ea3a47d2b920157c878f990444803ad84e56bf18c576cf36988bde36ec81307b",
    },
    Binding {
        path: "crates/cockpit-repository/src/verification_use_case/declared_verification_binding_rule.rs",
        anchors: &["rule"],
        digest: "591650179b5741bcf08524d4e003a430eded3aa07545142710731a9fec37ceab",
    },
    Binding {
        path: "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
        anchors: &[
            "struct:RepositoryVerificationExecutionOptions",
            "fn:prepare_repository_verification_command",
            "fn:repository_task_start_gate",
            "fn:run_repository_verification_inner",
            "fn:attach_ordinary_input_observation",
            "fn:prepare_repository_verification_command_with_frozen",
        ],
        digest: "db2bbd3c57b4f0c7b8c9e3867a58d067b39aa3ce8078ad01c469c55caa19bfff",
    },
    Binding {
        path: "crates/cockpit-cli/src/dispatch/verification.rs",
        anchors: &[
            "fn:run_verification_command",
            "fn:resolve_execution_node_selection",
            "fn:select_declared_nodes",
        ],
        digest: "1324fa19f6c574b71f1886a549eed3eefeae4dcff0688bc926c966335f239377",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle/local_node.rs",
        anchors: &[
            "fn:reuse_local_node_in_run_with_task_authorization",
            "fn:try_plan_local_node_reuse",
            "fn:reuse_frozen_local_node_in_run_with_task_authorization",
            "fn:current_local_node_input",
            "fn:capture_local_node_input",
            "fn:publish_validated_local_node",
        ],
        digest: "dbe84d2e2b111efbfd6a22f07779ce42001467083e6e6bd48d406d9f7459c10a",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        anchors: &["rule"],
        digest: "f705eea0274a8217d30814b6cd072b582072f8807f7925de4fc79f065f969ea0",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/dependency_cycle.rs",
        anchors: &[
            "mod:rule",
            "fn:propagate_to_consumers",
            "mod:witness_walk_rule",
            "use:witness_walk_rule",
            "fn:find_cycles",
            "fn:push_witness_node",
            "fn:witness_parent",
        ],
        digest: "d708492b20203510fa2e034bc609aa6ccdbcfbbaac7d3f3910d90997ed1842b1",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
        anchors: &["rule"],
        digest: "e1b3ecce66d8d65d060464251c6fc4a15216766c7c9e08cd6956982b93fb222f",
    },
    Binding {
        path: "crates/cockpit-repository/src/governance/managed_git_effect.rs",
        anchors: &[
            "mod:boundary_rule",
            "use:boundary_rule",
            "mod:audited_run",
            "struct:GitEffectBoundaryObservation",
            "enum:ManagedGitEffectOutcome",
            "trait:GitEffectBoundary",
            "fn:evaluate_before_effect",
            "fn:apply_managed_git_effect",
        ],
        digest: "0cc39eb3f007faed59cd526382a08d010b3fa20d6c96cdeaa12632db248f59cd",
    },
    Binding {
        path: "crates/cockpit-repository/src/governance/managed_git_effect/audited_run.rs",
        anchors: &[
            "struct:IndependentGitEffectReceipt",
            "trait:TrustedGitEffectBoundary",
            "trait:TrustedGitEffectReceiptObserver",
            "fn:matching_commit",
            "fn:git_effect_receipt_binding",
            "fn:dispatch_trusted_git_effect",
            "fn:inspect_trusted_git_effect",
        ],
        digest: "20761643074870d87a69487482bcae3e447566c0a787505f23e0b0cdc7324e47",
    },
    Binding {
        path: "crates/cockpit-core/src/governance/governance_assurance.rs",
        anchors: &[
            "enum:Effect",
            "enum:HostEvidence",
            "enum:ExecutionPath",
            "enum:RuleAuthority",
            "enum:Assurance",
            "enum:GovernanceAction",
            "method:Effect::assess",
            "method:HostEvidence::assurance",
            "method:Protection::new",
            "method:Protection::action",
        ],
        digest: "cc2377d9b0a66c2b1b0226357189bded8ba32909a2aa767062aab72b4dfd9651",
    },
    Binding {
        path: "crates/cockpit-core/src/lib.rs",
        anchors: &[
            "struct:Digest",
            "method:Digest::is_valid",
            "trait_method:FromStr@Digest::from_str",
            "method:Digest::sha256_bytes",
            "method:Digest::as_str",
        ],
        digest: "2a54e7e128188297b39d5250648d9ad4d66b03bf145f9d7be3e373894c40b070",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/ordinary_prefix_failure_rule.rs",
        anchors: &["rule"],
        digest: "26534f1042c6112b2fcba43ee31ce0b8eb67f46a6146130e04c46dcd00ef118d",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/ordinary_diagnostics.rs",
        anchors: &[
            "mod:ordinary_prefix_failure_rule",
            "struct:GateObservation",
            "enum:FailureSearchMode",
            "enum:GateSelection",
            "fn:gate_observations",
            "fn:ordinary_bytes_equal",
            "fn:safe_gate_id",
            "fn:scan_gate",
            "fn:select_failed_gate",
            "fn:exact_failure_code_matches",
            "fn:prefix_failure_diagnostic",
            "fn:main_gate_failure",
        ],
        digest: "b874e0a01fc3fdf263904aba341dfa81cbf694e566ab32ed755495c6ac635420",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates.rs",
        anchors: &["mod:ordinary_diagnostics"],
        digest: "b06345361e9d16ab2d8f66b5598ddb345c4c304051403f000cb35cd6b9d93cd4",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
        anchors: &["mod:ordinary_owner"],
        digest: "f6d0458c75636d362221e4a72f1fa68927dde524513c30a3e280713d410b4203",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_parent.rs",
        anchors: &["method:LivePrefix::run"],
        digest: "6cf78f63fd209c3587cd247b98bb3ee108c67710e159656f144d7f4ea19d5574",
    },
    Binding {
        path: "crates/cockpit-cli/src/local_repository_gates/hosted/ordinary_owner.rs",
        anchors: &["method:OwnerProcess::main_failure"],
        digest: "26af535256950e5c9a7a209e46a471282a597fa9e4e0b0b6837ff1bb5e88ee24",
    },
    Binding {
        path: "crates/cockpit-repository/src/lib.rs",
        anchors: &[
            "mod:collaboration",
            "mod:status_projection",
            "mod:verification_use_case",
            "mod:verification_input_observation",
            "use:verification_use_case",
            "struct:RepositoryVerificationRequest",
            "enum:RepositoryVerificationPolicy",
            "fn:plan_repository_verification",
            "struct:RepositoryVerificationRun",
            "struct:VerificationRoute",
        ],
        digest: "bd1058791dcec1afbfdae31466afc7180543043868e7ffc439fff57468277f2b",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration.rs",
        anchors: &[
            "mod:composition_target_observation",
            "use:composition_target_observation",
            "mod:composition_supervision",
            "fn:verify_composition_identity",
            "fn:validate_composition_identity_for_process_start",
        ],
        digest: "47593242deef0515e09ec22cd69f32bf58bb179a8c86c170388b0e1776ab6cf2",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
        anchors: &[
            "fn:with_admitted_composition_operation",
            "fn:prepare_admitted_composition",
        ],
        digest: "ced14b6adb8c9b3d64f81f5fcd990df8d9c0d6933789090fcb7eaa337ec0487a",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/composition_target_observation.rs",
        anchors: &[
            "mod:rule",
            "const:COMPOSITION_GIT_BUDGET",
            "fn:local_target",
            "fn:with_composition_git_budget",
        ],
        digest: "28271f612618a4e8162f80812aa5c41343da730983b03fdaba8e8b9b00f189d0",
    },
    Binding {
        path: "crates/cockpit-git/src/lib.rs",
        anchors: &[
            "method:GitRepository::exact_commit_ref_bounded",
            "method:GitRepository::observe_worktree_common_dir",
            "method:GitRepository::require_commit_oid_bounded",
        ],
        digest: "d028146aa4b7dbfed1b079cff9d565e9e23ed65f313b5ab3ed92f54685c72833",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
        anchors: &["fn:read_view"],
        digest: "6031c4c5df514aac9c23368efaeb0b9b3f9e8aa65e4c88551bde15c03fd8ad9b",
    },
    Binding {
        path: "crates/cockpit-repository/src/status_projection.rs",
        anchors: &[
            "fn:work_item_status_snapshot_with_runtime",
            "fn:work_item_status_snapshot_with_snapshot",
        ],
        digest: "7193cdcd7486e5e75a4a9df5063d0345d9377ceb635471016d267c6fe5c1009d",
    },
    Binding {
        path: "crates/cockpit-cli/src/main.rs",
        anchors: &["fn:next_admitted_work_item_action"],
        digest: "bbc08925e5b71fd016397016ade88c52f435eb17166b1ad36738ea671142b3fb",
    },
    Binding {
        path: "crates/cockpit-mcp/src/lib.rs",
        anchors: &["fn:work_item_status", "fn:verify_for_repo"],
        digest: "c2af59fcb3fe5a31065f4a84d1b6c7db8b5bd4626aeb40815b4ddf58834c7f4e",
    },
    Binding {
        path: "crates/cockpit-repository/src/final_dimensions_context_rule.rs",
        anchors: &["rule"],
        digest: "c34065a8c0eb4df615e906fbd368cdbcba72c8839d092c8f5ec7d773eaeebd85",
    },
    Binding {
        path: "crates/cockpit-repository/src/governance_controls.rs",
        anchors: &[
            "mod:final_dimensions_context_rule",
            "use:final_dimensions_context_rule",
            "struct:FinalDimensionsReceipt",
            "fn:validate_final_dimensions_value",
            "fn:validate_final_dimensions_value_with_runtime",
            "fn:validate_work_item_governance_controls_internal",
            "fn:record_work_item_governance_controls_with_destinations",
            "fn:validate_contract_summary_controls_internal",
        ],
        digest: "9597e92fc189b0b4cde8f375441c7cd50644c479805c8fd85cb4a887f657aa36",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle/successor_projection_member_rule.rs",
        anchors: &["rule"],
        digest: "69be6fc3e819c87daaf2f56705347a1bd0e6ac09df65ab0510c45442d8643c3a",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle/successor.rs",
        anchors: &[
            "mod:successor_projection_member_rule",
            "use:successor_projection_member_rule",
            "fn:successor_record",
            "fn:successor_member_state",
            "method:SuccessorPublication::publish_member",
        ],
        digest: "12c6e922c2b82db9da33464d792b29f72b4b8df8659a34d6f1404286db9a640f",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle_lock_guard/verification_recording_resume_rule.rs",
        anchors: &["rule"],
        digest: "bb4fa1ffc065490f421ddfd26db0c1b5f54fac9e50ffdf7912d0d7399550d1b7",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation_retention_rule.rs",
        anchors: &["rule"],
        digest: "9c0e931b98d5b69cc85592316fe05bc6e8131913781a04b9ca8621f10b1a2a72",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle_lock_guard/verification_generation.rs",
        anchors: &[
            "mod:verification_recording_resume_rule",
            "use:verification_recording_resume_rule",
            "mod:verification_generation_retention_rule",
            "use:verification_generation_retention_rule",
            "struct:Binding",
            "method:Binding::of",
            "struct:OriginalVerificationRecording",
            "struct:Generation",
            "method:RecordStore::retention_bytes",
            "method:RecordStore::generation",
            "method:RecordStore::description",
            "method:RecordStore::project",
            "method:RecordStore::check_transition",
            "method:RecordStore::continue_existing_recording",
        ],
        digest: "e50f24e3fd30c18bf657882e1dd4ba12c2b17e56f9257bdf96ba7cc96050de7d",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
        anchors: &["rule"],
        digest: "141f6a2635641ec81af421e5ce6c0d5204e3051fe14f34c3285faf0296fb390d",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle/retry.rs",
        anchors: &[
            "mod:retry_summary_rule",
            "use:retry_summary_rule",
            "fn:prepare_retry_summary",
        ],
        digest: "34da9d04a70e5168e4e781aa40035f0a100903f1ed79fb76ffb6229cafcc23b1",
    },
    Binding {
        path: "crates/cockpit-repository/src/lifecycle.rs",
        anchors: &["mod:retry", "use:cockpit_core"],
        digest: "fb7d89f58b53fe0b03157115b58e7b8692c8735859d3d9dd96167f5b2cc00940",
    },
    Binding {
        path: "crates/cockpit-verification/src/composition/protective_predecessor_rule.rs",
        anchors: &["rule"],
        digest: "01dfe26e55f3d06ebb0b6a6bd21a2d659555f866a7675292acda9eeab3becfa0",
    },
    Binding {
        path: "crates/cockpit-verification/src/composition/recovery_policy.rs",
        anchors: &[
            "mod:protective_predecessor_rule",
            "use:protective_predecessor_rule",
            "fn:predecessor_key_replaces",
            "fn:load_latest_attempt",
        ],
        digest: "15faee7ab889ea122dee6ef4d369a3f1d8ca4037ab590917fdf57b6122bf7899",
    },
    Binding {
        path: "crates/cockpit-verification/src/composition/model.rs",
        anchors: &[
            "use:super",
            "fn:later_catalog_view",
            "method:CompositionParentCatalog::latest_for_work_item",
            "method:CompositionParentCatalog::effective_predecessor",
            "method:CompositionParentCatalog::latest_for_binding",
        ],
        digest: "70a1ab8c39179f68d2df7211604fd5e68a8601646e7c9069f773cac53ad87623",
    },
    Binding {
        path: "crates/cockpit-verification/src/composition.rs",
        anchors: &["mod:model", "mod:recovery_policy", "use:model"],
        digest: "e813436dc0ecb70c18999c70d47e4472da380238e6832c3a7ec14cde97e80f0d",
    },
];

#[cfg(test)]
mod tests {
    use super::super::{Binding, digest, validate, validate_inventory};
    use super::BINDINGS;
    use std::{fs, path::Path};

    #[test]
    fn dependency_index_sources_reject_parse_valid_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let primary = super::super::BINDINGS;
        validate_inventory(&[primary, BINDINGS]).unwrap();
        for (path, before, after) in [
            (
                "collaboration/dependency_cycle_rule.rs",
                "($read)($anchors, $provider)",
                "($read)($anchors, $consumer)",
            ),
            (
                "collaboration/dependency_cycle_rule.rs",
                "Some(($consumer, anchor))",
                "Some(($provider, anchor))",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "cycle_anchor[target] = Some(anchor);",
                "cycle_anchor[provider] = Some(anchor);",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "pending.push_back(target);",
                "pending.push_back(provider);",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "if let Some(anchor) = cycle_anchor[provider] {",
                "if let Some(anchor) = cycle_anchor[consumer] {",
            ),
            (
                "collaboration.rs",
                "affected.direct_provider, affected.cycle_anchor",
                "affected.cycle_anchor, affected.direct_provider",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "parents[previous] = dependency_reverse_parent_slot!(node);",
                "parents[previous] = dependency_reverse_parent_slot!(previous);",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "ids[node].to_owned()",
                "ids[0].to_owned()",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "dependency_reverse_parent_at!(parents, current)",
                "dependency_reverse_parent_at!(parents, 0)",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "target != anchor && owner[target] == Some(anchor)",
                "target != anchor && owner[target].is_none()",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "native_witness,\n                witness,",
                "other_witness,\n                witness,",
            ),
            (
                "collaboration/dependency_cycle.rs",
                "measure_step(),\n                [],\n                [],\n                []",
                "(),\n                [],\n                [],\n                []",
            ),
            (
                "collaboration/dependency_witness_walk_rule.rs",
                "Some($parent)",
                "None::<usize>",
            ),
            (
                "collaboration/dependency_witness_walk_rule.rs",
                "$parents[$index]",
                "$parents[0]",
            ),
            (
                "collaboration/dependency_witness_walk_rule.rs",
                "while $current != $anchor",
                "while $current == $anchor",
            ),
            (
                "collaboration/dependency_witness_walk_rule.rs",
                "witness_parent($parents, $current)",
                "witness_parent($parents, $anchor)",
            ),
            (
                "collaboration/dependency_witness_walk_rule.rs",
                "push_witness_node(&mut $witness, $ids, $current);",
                "push_witness_node(&mut $witness, $ids, $anchor);",
            ),
            (
                "collaboration/dependency_witness_walk_rule.rs",
                "push_witness_node(&mut $witness, $ids, $anchor);",
                "push_witness_node(&mut $witness, $ids, 0);",
            ),
        ] {
            let path = format!("crates/cockpit-repository/src/{path}");
            let binding = primary
                .iter()
                .chain(BINDINGS)
                .find(|binding| {
                    binding.path == path
                        && binding.anchors.contains(&"fn:project_dependency_cycles")
                })
                .or_else(|| BINDINGS.iter().find(|binding| binding.path == path))
                .unwrap();
            let source = fs::read_to_string(repo.join(&path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let altered = source.replacen(before, after, 1);
            assert!(syn::parse_file(&altered).is_ok());
            assert_ne!(digest(&altered, binding.anchors).unwrap(), binding.digest);
        }
    }

    #[test]
    fn frozen_declared_execution_permit_sources_reject_parse_valid_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-repository/src/lifecycle/local_node.rs",
                "Some(observed.clone()),",
                "None,",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/local_node.rs",
                "Some(observed.as_ref()),",
                "None,",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/local_node.rs",
                "    .freeze()?;\n    reuse_frozen_local_node_in_run_with_task_authorization(",
                "    .freeze()?;\n    return Ok(None);\n    reuse_frozen_local_node_in_run_with_task_authorization(",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/local_node.rs",
                "    permit.require_current_node(root, request, runtime, caller)?;\n    let reuse_started",
                "    Ok::<(), ObserverError>(())?;\n    let reuse_started",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/local_node.rs",
                "    permit.require_current_node(root, request, runtime, caller)?;\n    Ok(Some(RepositoryVerificationRun {",
                "    Ok::<(), ObserverError>(())?;\n    Ok(Some(RepositoryVerificationRun {",
            ),
            (
                "crates/cockpit-cli/src/dispatch/verification.rs",
                "Some(permit)=>cockpit_repository::reuse_bound_ordinary(repository_root,request,runtime,caller,candidate,local_run_identity,permit).map(|value| value.map(|bound| (bound.diagnostic_run(), Some(bound)))),",
                "Some(_permit)=>Ok(None),",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "!references($candidate).is_empty()\n            || $candidate.truncated\n            || $candidate.invalid_declared_reference\n            || $candidate.unsupported_cwd",
                "!references($candidate).is_empty()",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
                "&& crate::verification_input_observation::has_explicit_input_obligation(root, request)",
                "&& false",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/local_node.rs",
                "if crate::verification_input_observation::has_explicit_input_obligation(&root, request) {",
                "if false {",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/declared_verification_binding_rule.rs",
                "$eq!(($expected).args, ($observed).args)",
                "$eq!(($expected).scope, ($observed).scope)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/declared_verification_binding_rule.rs",
                "None => false,",
                "None => true,",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/declared_verification_binding_rule.rs",
                "$eq!($expected_raw, $observed_raw)",
                "$eq!($expected_raw, $expected_raw)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
                "self.by_node.get(&request.node_id)",
                "None::<&RepositoryVerificationRequest>",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
                "DeclaredVerificationPurpose::Execute,",
                "DeclaredVerificationPurpose::PlanOnly,",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
                "permit.require_current(&root, request)?;",
                "Ok::<(), ObserverError>(())?;",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
                ".require_current(&root, &request)",
                ".require_current(std::path::Path::new(\".\"), &request)",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
                "retry_checkpoint.clone(),\n            archived.cloned().zip(archived_node.clone()),\n            declared_node.clone(),",
                "retry_checkpoint.clone(),\n            archived.cloned().zip(archived_node.clone()),\n            None,",
            ),
            (
                "crates/cockpit-cli/src/dispatch/verification.rs",
                "frozen_plan.map_or(Ok(()), |permit| permit.require_current_node(repository_root, request, runtime, caller))",
                "Ok(())",
            ),
            (
                "crates/cockpit-mcp/src/lib.rs",
                "if let Some(frozen_plan) = frozen_plan.as_ref() {",
                "if let Some(frozen_plan) = None::<&cockpit_repository::FrozenDeclaredVerificationPlan> {",
            ),
            (
                "crates/cockpit-cli/src/dispatch/verification.rs",
                "match frozen_plan {\n                                                    Some(frozen_plan) => cockpit_repository::execute_bound_ordinary(",
                "match None::<&cockpit_repository::FrozenDeclaredVerificationPlan> {\n                                                    Some(frozen_plan) => cockpit_repository::execute_bound_ordinary(",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case.rs",
                "if request.work_item_id.is_some() {",
                "if false {",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
                "if declared_node.is_none() {",
                "if false {",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case.rs",
                "declared_node: Some(declared_node),",
                "declared_node: None,",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case.rs",
                ".require_current_node(input.root, request, input.runtime, input.caller)",
                ".require_current_node(input.root, request, input.runtime, None)",
            ),
            (
                "crates/cockpit-repository/src/lib.rs",
                "pub struct RepositoryVerificationRequest {\n    pub node_id: String,\n    pub program: String,\n    pub args: Vec<String>,",
                "pub struct RepositoryVerificationRequest {\n    pub node_id: String,\n    pub program: String,\n    pub args: Vec<Vec<u8>>,",
            ),
            (
                "crates/cockpit-protocol/src/lib.rs",
                "pub struct RuntimeContext {\n    pub runtime_version: String,\n    pub protocol_version: u32,",
                "pub struct RuntimeContext {\n    pub runtime_version: String,\n    pub protocol_version: u64,",
            ),
            (
                "crates/cockpit-protocol/src/lib.rs",
                "pub struct TaskAuthorizationCaller {\n    pub schema_version: u32,",
                "pub struct TaskAuthorizationCaller {\n    pub schema_version: u64,",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let altered = source.replacen(before, after, 1);
            assert!(syn::parse_file(&altered).is_ok());
            assert_ne!(digest(&altered, binding.anchors).unwrap(), binding.digest);
        }
    }

    #[test]
    fn ordinary_explicit_observation_sources_reject_parse_valid_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "ReferenceOrigin::DirectScriptArgument => 2u8",
                "ReferenceOrigin::DirectScriptArgument => 1u8",
            ),
            (
                "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
                "return $i + 1 < $bytes.len();",
                "return true;",
            ),
            (
                "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
                "if !is_environment_assignment(&$args[$i]) {",
                "if false {",
            ),
            (
                "crates/cockpit-protocol/src/verification_environment_prefix_rule.rs",
                "$is_env && $count > 0 && $count < $len",
                "$is_env && $count < $len",
            ),
            (
                "crates/cockpit-protocol/src/verification_environment_prefix.rs",
                "let index = environment_target_index!(is_env, count, args.len())?;",
                "let index = 0;",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation.rs",
                "cockpit_protocol::verification_environment_prefixed_target(program, args)",
                "None",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "if args.is_empty() {",
                "if args.len() != 1 {",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_compare.rs",
                "observation_first_argument!(args).map(String::as_str)",
                "None",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation.rs",
                "(comparison::ordinary_reference_lexical_bytes(reference.as_bytes())",
                "(true",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_compare.rs",
                "observation_relative_reference_lexical!(native_expr, bytes, i, [], [], [])",
                "true",
            ),
            (
                "crates/cockpit-repository/src/verification_input_reference_lexical_rule.rs",
                "byte == b':' || byte == 0",
                "byte == 0",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "$mask | $bit",
                "$mask & $bit",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "&& origin_equal($left, $right)",
                "&& true",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation.rs",
                "candidate_obligation(&candidates)",
                "false",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_compare.rs",
                "reference.reference.as_bytes()",
                "b\"\"",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_compare.rs",
                "digest.as_str().as_bytes()",
                "b\"\"",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_compare.rs",
                "origin_mask(&left.origins) == origin_mask(&right.origins)",
                "true",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_compare.rs",
                "effects.get(reference)",
                "None",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "!observation_bytes_equal_fn(digest_bytes(a), digest_bytes(b)) || al != bl",
                "al != bl",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "|| !observation_same_sequence_fn(references($recorded), references($current))",
                "|| false",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "if $effect.current_required {",
                "if false {",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "            EvidenceState::Unknown\n        }}",
                "            EvidenceState::Complete\n        }}",
            ),
            (
                "crates/cockpit-repository/src/verification_input_observation.rs",
                "record.partial_execution_observation = Some(observation);",
                "record.partial_execution_observation = None;",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
                "partial |= candidate_obligation(&current);",
                "partial |= false;",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
                "candidate_obligation(&observation.inputs_before)\n                || candidate_obligation(&observation.inputs_after)",
                "false",
            ),
            (
                "crates/cockpit-verification/src/execution/receipt.rs",
                "pub origins: std::collections::BTreeSet<ReferenceOrigin>,",
                "pub origins: Vec<ReferenceOrigin>,",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let altered = source.replacen(before, after, 1);
            assert!(syn::parse_file(&altered).is_ok());
            assert_ne!(digest(&altered, binding.anchors).unwrap(), binding.digest);
        }
    }

    #[test]
    fn ordinary_execution_outcome_sources_reject_parse_valid_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-repository/src/verification_input_observation_rule.rs",
                "|| known_string_change(executable_before($bound),$executable)",
                "|| false",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
                "crate::execution_context::observed_executable_digest(root, &command.program)",
                "None",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_evidence.rs",
                "|| expected_digest.is_some_and(|digest| record.command_digest != digest)",
                "|| false",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
                "if current != self.binding.route {",
                "if false {",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
                "projected.affected_paths = route.affected_paths.clone();",
                "projected.affected_paths = Vec::new();",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
                ".require_route_current(input.root, input.initial_snapshot)",
                ".require_initial_snapshot(input.root, input.initial_snapshot)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
                "&expected_plan,",
                "finalized.plan_receipt.as_ref().unwrap(),",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
                ".is_none_or(|observation| finalized.validate_cost_observation(observation).is_err())",
                ".is_none_or(|_| false)",
            ),
            (
                "crates/cockpit-cli/tests/declared_success_fixture.rs",
                "for mutation in [\"record\", \"candidate\", \"count\", \"route\"] {",
                "for mutation in [\"record\", \"candidate\", \"count\"] {",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
                "if !ordinary_receipt_core_exact!(exact, finalized, PartialEq::eq) {",
                "if false {",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
                "if !std::ptr::eq(plan, bound.plan)",
                "if false",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
                "|| bound.run.receipt.results[0].node_id != bound.request.node_id",
                "|| false",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome.rs",
                ".require_current_node(root, &bound.request, runtime, caller)?;",
                ".require_current_node(root, &bound.request, runtime, None)?;",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_route_metadata_rule.rs",
                "($eq)(&$request.runner, $local)",
                "($eq)(&$request.runner, &$request.runner)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_route_metadata_rule.rs",
                "$base.is_none() || ($eq)(&$request.base_commit, $base)",
                "true",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_route_metadata_rule.rs",
                "($eq)($plan, &Some($expected_plan))",
                "true",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_route_metadata_rule.rs",
                "($eq)($runtime_digest, &Some($expected_runtime_digest))",
                "true",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome_rule.rs",
                "($eq)(&$exact.results, &$received.results)",
                "($eq)(&$exact.results, &$exact.results)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome_rule.rs",
                "($eq)(&$exact.execution_records, &$received.execution_records)",
                "($eq)(&$exact.execution_records, &$exact.execution_records)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome_rule.rs",
                "($eq)(&$exact.receipt_candidates, &$received.receipt_candidates)",
                "($eq)(&$exact.receipt_candidates, &$exact.receipt_candidates)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/ordinary_execution_outcome_rule.rs",
                "($eq)(&$exact.nodes_reused, &$received.nodes_reused)",
                "($eq)(&$exact.nodes_reused, &$exact.nodes_reused)",
            ),
            (
                "crates/cockpit-repository/src/verification_use_case/frozen_declared_verification_plan.rs",
                "if self.binding.purpose == DeclaredVerificationPurpose::Execute {",
                "if false {",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
                ".map(|permit| Arc::clone(permit.executable_identity()));",
                ".map(|_| unreachable!());",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
                "executable_digest_after: execution_context::observed_executable_digest(\n            root,\n            &request.program,\n        ),",
                "executable_digest_after: None,",
            ),
            (
                "crates/cockpit-repository/src/execution_context.rs",
                "let digest = executable_components_digest(&components)?;",
                "let digest = String::new();",
            ),
            (
                "crates/cockpit-mcp/src/lib.rs",
                "cockpit_repository::record_bound_ordinary_mcp(",
                "cockpit_repository::record_bound_ordinary_mcp_SUBSTITUTED(",
            ),
            (
                "crates/cockpit-verification/src/execution/receipt.rs",
                "pub results: Vec<VerificationResult>,",
                "pub results: Vec<String>,",
            ),
            (
                "crates/cockpit-verification/src/execution/policy_planning.rs",
                "pub output_digest: Option<String>,",
                "pub output_digest: Option<Vec<u8>>,",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let altered = source.replacen(before, after, 1);
            assert!(syn::parse_file(&altered).is_ok());
            assert_ne!(digest(&altered, binding.anchors).unwrap(), binding.digest);
        }
    }

    #[test]
    fn supplemental_sources_reject_exact_producer_and_rule_mutations() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (suffix, before, after) in [
            (
                "governance/managed_git_effect.rs",
                "effect.assess(live.enforcement).action()",
                "GovernanceAction::CheckAtCommit",
            ),
            (
                "governance/managed_git_effect.rs",
                "evaluate_git_effect(request, grant, &live.authority)",
                "evaluate_git_effect(request, None, &live.authority)",
            ),
            (
                "governance/managed_git_effect/audited_run.rs",
                "exact_external_receipt!(operation, observed.operation, binding, &observed.binding)",
                "exact_external_receipt!(operation, operation, binding, &observed.binding)",
            ),
            (
                "governance/managed_git_effect/audited_run.rs",
                "exact_external_receipt!(operation, observed.operation, binding, &observed.binding)",
                "exact_external_receipt!(operation, observed.operation, binding, binding)",
            ),
            (
                "governance/managed_git_effect/audited_run.rs",
                ".then(|| observed.verified_evidence.as_str().parse().ok())",
                ".then(|| Some(observed.verified_evidence.clone()))",
            ),
            (
                "governance/managed_git_effect/audited_run.rs",
                "&grant.authority,",
                "&grant.policy,",
            ),
            (
                "governance/managed_git_effect/audited_run.rs",
                "Ok(RecordOutcome::AlreadyRecorded) => {}",
                "Ok(RecordOutcome::AlreadyRecorded) => return Run::AwaitingIndependentReceipt,",
            ),
            (
                "governance/governance_assurance.rs",
                "effect_protection!(self, evidence.assurance())",
                "effect_protection!(self, Assurance::Enforced)",
            ),
            (
                "cockpit-core/src/lib.rs",
                "if !Self::is_valid(value) {",
                "if false {",
            ),
            (
                "cockpit-core/src/lib.rs",
                "crate::lower_hex::has_width(hex_part, &[64])",
                "crate::lower_hex::has_width(hex_part, &[63])",
            ),
            (
                "ordinary_prefix_failure_rule.rs",
                "$length <= 128",
                "$length <= 129",
            ),
            (
                "ordinary_prefix_failure_rule.rs",
                "b'-' | b'_'",
                "b':' | b'_'",
            ),
            (
                "ordinary_diagnostics.rs",
                "id: gate[\"id\"].as_str().map(str::as_bytes)",
                "id: gate[\"state\"].as_str().map(str::as_bytes)",
            ),
            (
                "ordinary_diagnostics.rs",
                "fn ordinary_bytes_equal(left: &[u8], right: &[u8]) -> bool {\n    left == right",
                "fn ordinary_bytes_equal(left: &[u8], right: &[u8]) -> bool {\n    left.len() == right.len()",
            ),
            (
                "ordinary_diagnostics.rs",
                "terminal[\"nonce\"].as_str().map(str::as_bytes),",
                "Some(nonce.as_bytes()),",
            ),
            (
                "ordinary_diagnostics.rs",
                "terminal[\"challengeDigest\"].as_str().map(str::as_bytes),",
                "Some(challenge_digest.as_bytes()),",
            ),
            (
                "ordinary_diagnostics.rs",
                "terminal[\"phase\"][\"complete\"].as_bool(),",
                "Some(false),",
            ),
            (
                "hosted/ordinary_parent.rs",
                "&plan.prerequisite_order,\n                        &result,",
                "&plan.prerequisite_order,\n                        &serde_json::Value::Null,",
            ),
            (
                "hosted/ordinary_owner.rs",
                "binding.main_nonce,\n                binding.main_challenge_digest,",
                "binding.main_challenge_digest,\n                binding.main_challenge_digest,",
            ),
            (
                "collaboration.rs",
                "target_allows_start!(observed.as_ref() => &input.binding.target_sha)",
                "target_allows_start!(Ok(&input.binding.target_sha) => &input.binding.target_sha)",
            ),
            (
                "collaboration/composition_target_observation.rs",
                "Duration::from_secs(3)",
                "Duration::from_secs(30)",
            ),
            (
                "collaboration/composition_target_observation.rs",
                "&format!(\"refs/heads/{branch}\")",
                "\"HEAD\"",
            ),
            (
                "collaboration/composition_supervision.rs",
                "validate_identity().map_err(CoordinationError::RecoveryRequired)?;",
                "validate_identity().ok();",
            ),
            (
                "cockpit-git/src/lib.rs",
                "\"--verify\",\n                \"--hash\",",
                "\"--head\",\n                \"--hash\",",
            ),
            (
                "lifecycle_lock_guard.rs",
                "let value = read(&root)?;\n    guard.require_subject(&root, work_item_id)?;",
                "let value = read(&root)?;",
            ),
            (
                "status_projection.rs",
                "super::lifecycle_lock_guard::observe_committed_status(root, work_item_id,",
                "super::lifecycle_lock_guard::read_committed(root, work_item_id,",
            ),
            (
                "final_dimensions_context_rule.rs",
                "digest == $runtime_digest",
                "digest == digest",
            ),
            (
                "governance_controls.rs",
                "expected_repository_id,\n        receipt.repository_id.as_str(),",
                "None,\n        receipt.repository_id.as_str(),",
            ),
            (
                "governance_controls.rs",
                "expected_runtime.map(|runtime| (runtime.runtime_version.as_str(), &runtime.runtime_digest)),",
                "None,",
            ),
            (
                "governance_controls.rs",
                "receipt.work_item_id.as_str(),\n        expected_runtime",
                "expected_work_item_id.unwrap_or(\"\"),\n        expected_runtime",
            ),
            (
                "successor_projection_member_rule.rs",
                "current == Some(projected)",
                "current.is_some()",
            ),
            (
                "successor_projection_member_rule.rs",
                "&observed == expected",
                "expected == expected",
            ),
            (
                "lifecycle/successor.rs",
                "current.as_ref().map(|(actual, _)| actual.as_slice()),",
                "current.as_ref().map(|(_, _)| projected),",
            ),
            (
                "lifecycle/successor.rs",
                ".map(|(actual, _)| Digest::sha256_bytes(actual)),",
                ".map(|(_, _)| Digest::sha256_bytes(projected)),",
            ),
            (
                "lifecycle/successor.rs",
                "let ready = successor_member_state(path, member, bytes)?;",
                "let ready = false;",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path.ends_with(suffix))
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{suffix}: {before}");
            syn::parse_file(&changed).unwrap_or_else(|error| panic!("{suffix}: {before}: {error}"));
            assert_ne!(
                digest(&changed, binding.anchors).ok().as_deref(),
                Some(binding.digest),
                "{suffix}: {before}"
            );
        }
    }

    #[test]
    fn typed_advisory_and_process_callback_producer_substitutions_fail_closed() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (suffix, before, after) in [
            (
                "composition/node_dispatch/launch_rule.rs",
                "$requested == $expected",
                "$requested == $requested",
            ),
            (
                "composition/node_dispatch/launch_rule.rs",
                "$recorded == Some($requested)",
                "$recorded.is_some()",
            ),
            (
                "composition/node_dispatch/launch_rule.rs",
                "!process_custody_is_occupied!($recorded, $identity)",
                "!process_custody_is_occupied!($recorded, None::<u32>)",
            ),
            (
                "composition/node_dispatch.rs",
                "process_launch_node_matches!(node_id, gate_expected_node)",
                "process_launch_node_matches!(gate_expected_node, gate_expected_node)",
            ),
            (
                "composition/node_dispatch.rs",
                "process_launch_node_matches!(node_id, expected_node_id)",
                "process_launch_node_matches!(expected_node_id, expected_node_id)",
            ),
            (
                "composition/node_dispatch.rs",
                "attempt.active_process_group_identity.as_ref(),\n        process_group_id",
                "None::<&u32>,\n        process_group_id",
            ),
            (
                "composition/node_dispatch.rs",
                "attempt.active_process_group_identity.as_ref(),\n            process_group_id",
                "attempt.active_process_group_identity.as_ref(),\n            attempt.active_process_group_id.unwrap_or(process_group_id)",
            ),
            (
                "hosted_active_advisory_rule.rs",
                "'0'..='9' | '-' | '_'",
                "'0'..='9' | '-' | '_' | '/'",
            ),
            (
                "hosted_active_advisory_rule.rs",
                "($nonempty)($value) && ($all)($value)",
                "($all)($value)",
            ),
            (
                "hosted_active_advisory_rule.rs",
                "\".ai/work-items/active/\"",
                "\".ai/work-items/archive/\"",
            ),
            (
                "hosted_active_advisory_rule.rs",
                "($equal)(path, $expected)",
                "($equal)(path, path)",
            ),
            (
                "select_route.rs",
                "|left: &str, right: &str| left == right,\n        typed",
                "|_: &str, _: &str| true,\n        typed",
            ),
            (
                "select_route.rs",
                ".all(|character| advisory_id_character!(character))",
                ".all(|_| true)",
            ),
            (
                "select_route.rs",
                "format!(\"{prefix}{value}{suffix}\")",
                "format!(\"{prefix}{suffix}\")",
            ),
            (
                "select_route.rs",
                "shared_lower_hex::has_width(hex, &[64])",
                "shared_lower_hex::has_width(hex, &[63])",
            ),
        ] {
            let binding = super::super::BINDINGS
                .iter()
                .find(|binding| binding.path.ends_with(suffix))
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{suffix}: {before}");
            syn::parse_file(&changed).unwrap_or_else(|error| panic!("{suffix}: {before}: {error}"));
            assert_ne!(
                digest(&changed, binding.anchors).unwrap(),
                binding.digest,
                "{suffix}: {before}"
            );
            eprintln!("rejected exact custody mutation {suffix}: {before}");
        }
    }

    #[test]
    fn recording_and_retention_typed_producer_substitutions_fail_closed() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (suffix, before, after) in [
            (
                "lifecycle_lock_guard/verification_recording_resume_rule.rs",
                "stored == Some(requested)",
                "stored.is_some()",
            ),
            (
                "lifecycle_lock_guard/verification_recording_resume_rule.rs",
                "(false, _) => RecordingResume::Refuse",
                "(false, _) => RecordingResume::ReleaseSelected",
            ),
            (
                "lifecycle_lock_guard/verification_generation_retention_rule.rs",
                "left == right",
                "left.is_some()",
            ),
            (
                "lifecycle_lock_guard/verification_generation_retention_rule.rs",
                "$existing_binding && {",
                "$existing_binding || {",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "record.recording.as_ref() => recording, committed",
                "Some(recording) => recording, committed",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "record.recording.as_ref() => recording, committed",
                "record.recording.as_ref() => recording, true",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "evidence.get(\"retention\") == policy.as_ref()",
                "true",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "&before.retention => &retention.as_deref().map(Binding::of)",
                "&before.retention => &before.retention",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "subject_and_predecessor_match,",
                "true,",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "&before.retention => &current.retention",
                "&before.retention => &before.retention",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "bytes: bytes.len() as u64",
                "bytes: 0",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "digest: Digest::sha256_bytes(bytes)",
                "digest: Digest::sha256_bytes(b\"\")",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "retention: self.retention_bytes()?.as_deref().map(Binding::of),",
                "retention: None,",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "pub(crate) receipt_digest: Digest",
                "pub(crate) receipt_digest: String",
            ),
            (
                "lifecycle_lock_guard/verification_generation.rs",
                "if bytes != read(&self.evidence)?",
                "if false",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path.ends_with(suffix))
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{suffix}: {before}");
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{suffix}: {before}");
            syn::parse_file(&changed).unwrap_or_else(|error| panic!("{suffix}: {before}: {error}"));
            assert_ne!(
                digest(&changed, binding.anchors).unwrap(),
                binding.digest,
                "{suffix}: {before}"
            );
            eprintln!("rejected exact custody mutation {suffix}: {before}");
        }
    }

    #[test]
    fn hosted_hci_module_scope_migration_rejects_source_substitutions() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-verification/src/incremental_impact.rs",
                "incremental_impact/skip_rule.rs",
                "incremental_impact/other_rule.rs",
            ),
            (
                "crates/cockpit-verification/src/incremental_impact.rs",
                "same_tested_scope,\n        |left:",
                "true,\n        |left:",
            ),
            (
                "crates/cockpit-verification/src/incremental_impact.rs",
                "|current: T, expected: &T| &current == expected",
                "|_: T, _: &T| true",
            ),
            (
                "crates/cockpit-verification/src/incremental_impact.rs",
                "pub use hosted_hci::{",
                "use hosted_hci::{",
            ),
            (
                "crates/cockpit-verification/src/incremental_impact/hosted_hci.rs",
                "skip_rule::{",
                "foreign_rule::{",
            ),
            (
                "crates/cockpit-verification/src/incremental_impact/hosted_hci.rs",
                "hosted_impact_quality_stage!(stage, |left: &str, right: &str| left == right)",
                "hosted_impact_quality_stage!(stage, |_: &str, _: &str| true)",
            ),
            (
                "tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs",
                "incremental_impact/skip_rule.rs",
                "incremental_impact/other_rule.rs",
            ),
            (
                "tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs",
                "incremental_impact/hosted_hci.rs",
                "incremental_impact/other_hosted.rs",
            ),
        ] {
            let binding = super::super::BINDINGS
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{path}: {before}");
            syn::parse_file(&changed).unwrap_or_else(|error| panic!("{path}: {before}: {error}"));
            assert_ne!(
                digest(&changed, binding.anchors).unwrap(),
                binding.digest,
                "{path}: {before}"
            );
            eprintln!("rejected exact hosted module mutation {path}: {before}");
        }
    }

    #[test]
    fn retry_summary_typed_lifecycle_and_wire_producer_substitutions_fail_closed() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "gate.len() >= 7",
                "gate.len() >= 8",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "gate[6] == b'.'",
                "gate[6] == b':'",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "value.len() == 5",
                "value.len() >= 5",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "value[0] == b'g'",
                "value[0] == b'G'",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "value[5] == b'w'",
                "value[5] == b'v'",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "$count == Some(1u64)",
                "$count == Some(2u64)",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "Some(ActiveWorkItemSummaryState::Checkpointed)",
                "Some(ActiveWorkItemSummaryState::ImplementationActive)",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry_summary_rule.rs",
                "($checkpointed || reset_finish, reset_finish)",
                "($checkpointed && reset_finish, reset_finish)",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "summary[\"checkpointCount\"].as_u64()",
                "Some(1u64)",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "summary[\"preflightState\"].as_str().map(str::as_bytes)",
                "Some(b\"green\".as_slice())",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "summary[\"failedGate\"].as_str().map(str::as_bytes)",
                "Some(b\"finish.\".as_slice())",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "ActiveWorkItemSummaryState::from_wire(state)",
                "Some(ActiveWorkItemSummaryState::Checkpointed)",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "if reset_finish {",
                "if prepare {",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "!= Some(\"before_finish\")",
                "== Some(\"before_finish\")",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "object.remove(\"failedGate\")",
                "object.remove(\"unrelated\")",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "summary[\"recoveryRetryDecisionDigest\"] = decision_digest.to_string()",
                "summary[\"recoveryRetryDecisionDigest\"] = current_contract.to_string()",
            ),
            (
                "crates/cockpit-repository/src/lifecycle/retry.rs",
                "summary[\"recoveryRetryContractDigest\"] = current_contract.to_string()",
                "summary[\"recoveryRetryContractDigest\"] = decision_digest.to_string()",
            ),
            (
                "crates/cockpit-core/src/lib.rs",
                "Self::Checkpointed => \"checkpointed\"",
                "Self::Checkpointed => \"finish_ready\"",
            ),
            (
                "crates/cockpit-core/src/lib.rs",
                ".find(|state| state.as_str() == value)",
                ".find(|_| true)",
            ),
            (
                "crates/cockpit-repository/src/lifecycle.rs",
                "use cockpit_core::ActiveWorkItemSummaryState;",
                "use cockpit_core::OtherSummaryState;",
            ),
            (
                "crates/cockpit-repository/src/lifecycle.rs",
                "mod retry;",
                "mod other_retry;",
            ),
        ] {
            let inventory = if path == "crates/cockpit-core/src/lib.rs" {
                super::super::BINDINGS
            } else {
                BINDINGS
            };
            let binding = inventory
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{path}: {before}");
            syn::parse_file(&changed).unwrap_or_else(|error| panic!("{path}: {before}: {error}"));
            assert_ne!(
                digest(&changed, binding.anchors).ok().as_deref(),
                Some(binding.digest),
                "{path}: {before}"
            );
            eprintln!("rejected exact retry summary mutation {path}: {before}");
        }
    }

    #[test]
    fn protective_predecessor_key_and_tie_mode_producer_substitutions_fail_closed() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-verification/src/composition/protective_predecessor_rule.rs",
                "$candidate_time > $current_time",
                "$candidate_time >= $current_time",
            ),
            (
                "crates/cockpit-verification/src/composition/protective_predecessor_rule.rs",
                "($id_after)($candidate_id, $current_id)",
                "false",
            ),
            (
                "crates/cockpit-verification/src/composition/protective_predecessor_rule.rs",
                "|| ($last_equal",
                "|| (!$last_equal",
            ),
            (
                "crates/cockpit-verification/src/composition/protective_predecessor_rule.rs",
                "match $current {\n            None => true,",
                "match $current {\n            None => false,",
            ),
            (
                "crates/cockpit-verification/src/composition/protective_predecessor_rule.rs",
                "&& ($id_equal)(($id)(candidate), ($id)(current))",
                "&& true",
            ),
            (
                "crates/cockpit-verification/src/composition/recovery_policy.rs",
                "|left: &str, right: &str| left > right",
                "|left: &str, right: &str| left >= right",
            ),
            (
                "crates/cockpit-verification/src/composition/recovery_policy.rs",
                "|left: &str, right: &str| left == right",
                "|_: &str, _: &str| true",
            ),
            (
                "crates/cockpit-verification/src/composition/recovery_policy.rs",
                "        key.1\n",
                "        \"\"\n",
            ),
            (
                "crates/cockpit-verification/src/composition/recovery_policy.rs",
                "current.attempt_id.as_str())),\n            false,",
                "current.attempt_id.as_str())),\n            true,",
            ),
            (
                "crates/cockpit-verification/src/composition/recovery_policy.rs",
                "other.attempt_id.as_str())),\n            false,",
                "other.attempt_id.as_str())),\n            true,",
            ),
            (
                "crates/cockpit-verification/src/composition/recovery_policy.rs",
                "#[path = \"protective_predecessor_rule.rs\"]",
                "#[path = \"alternate_predecessor_rule.rs\"]",
            ),
            (
                "crates/cockpit-verification/src/composition/model.rs",
                "Some((current.recorded_at_unix_nanos, current.attempt_id.as_str())),\n        true,",
                "Some((current.recorded_at_unix_nanos, current.attempt_id.as_str())),\n        false,",
            ),
            (
                "crates/cockpit-verification/src/composition/model.rs",
                "    ) {\n        candidate\n    } else {\n        current\n    }",
                "    ) {\n        current\n    } else {\n        candidate\n    }",
            ),
            (
                "crates/cockpit-verification/src/composition/model.rs",
                "                    .any(|id| id == work_item_id)\n            })\n            .reduce(later_catalog_view)",
                "                    .any(|id| id == work_item_id)\n            })\n            .reduce(|current, _| current)",
            ),
            (
                "crates/cockpit-verification/src/composition/model.rs",
                "same_composition_lineage(&view.binding, &latest.binding) && !is_refusal(view)\n            })\n            .reduce(later_catalog_view)",
                "same_composition_lineage(&view.binding, &latest.binding) && !is_refusal(view)\n            })\n            .reduce(|current, _| current)",
            ),
            (
                "crates/cockpit-verification/src/composition/model.rs",
                ".filter(|view| same_composition_lineage(&view.binding, binding))\n            .reduce(later_catalog_view)",
                ".filter(|view| same_composition_lineage(&view.binding, binding))\n            .reduce(|current, _| current)",
            ),
            (
                "crates/cockpit-verification/src/composition.rs",
                "#[path = \"composition/model.rs\"]",
                "#[path = \"composition/alternate_model.rs\"]",
            ),
            (
                "crates/cockpit-verification/src/composition.rs",
                "#[path = \"composition/recovery_policy.rs\"]",
                "#[path = \"composition/alternate_recovery_policy.rs\"]",
            ),
            (
                "crates/cockpit-verification/src/composition.rs",
                "pub use model::*;",
                "pub use other_model::*;",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(binding.path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let changed = source.replacen(before, after, 1);
            assert_ne!(source, changed, "{path}: {before}");
            syn::parse_file(&changed).unwrap_or_else(|error| panic!("{path}: {before}: {error}"));
            assert_ne!(
                digest(&changed, binding.anchors).ok().as_deref(),
                Some(binding.digest),
                "{path}: {before}"
            );
            eprintln!("rejected exact protective predecessor mutation {path}: {before}");
        }
    }

    #[test]
    fn trait_and_constant_anchors_require_exact_unique_identity() {
        let source = "const BUDGET: u64 = 3; impl FromStr for Digest { fn from_str() { validate(); } } fn unrelated() {}";
        let anchors = ["const:BUDGET", "trait_method:FromStr@Digest::from_str"];
        let pinned = digest(source, &anchors).unwrap();
        assert_eq!(
            digest(
                &source.replace("unrelated() {}", "unrelated() { other(); }"),
                &anchors
            )
            .unwrap(),
            pinned
        );
        for altered in [
            source.replace("BUDGET", "SMALL"),
            source.replace("= 3", "= 30"),
            format!("{source} const BUDGET: u64 = 3;"),
            source.replace("FromStr", "OtherTrait"),
            source.replace("for Digest", "for OtherDigest"),
            source.replace("FromStr", "foreign::FromStr"),
            source.replace("impl FromStr for Digest", "impl Digest"),
            source.replace("validate();", "accept();"),
            format!("{source} impl FromStr for Digest {{ fn from_str() {{ validate(); }} }}"),
        ] {
            assert_ne!(
                digest(&altered, &anchors).ok().as_deref(),
                Some(pinned.as_str())
            );
        }
    }

    #[test]
    fn supplemental_inventory_cannot_overlap_previous_anchors_or_whole_rules() {
        let old = [Binding {
            path: "same.rs",
            anchors: &["fn:old"],
            digest: "old",
        }];
        let additional = [Binding {
            path: "same.rs",
            anchors: &["fn:new"],
            digest: "new",
        }];
        let duplicate = [Binding {
            path: "same.rs",
            anchors: &["fn:old"],
            digest: "new",
        }];
        let whole_rule = [Binding {
            path: "same.rs",
            anchors: &["rule"],
            digest: "new",
        }];
        assert!(validate_inventory(&[&old, &additional]).is_ok());
        assert!(validate_inventory(&[&old, &duplicate]).is_err());
        assert!(validate_inventory(&[&old, &whole_rule]).is_err());
        assert!(validate_inventory(&[&whole_rule, &old]).is_err());
        assert!(validate_inventory(&[&whole_rule, &whole_rule]).is_err());
    }
}

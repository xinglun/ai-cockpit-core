use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use syn::{Expr, ItemMacro, ItemMod, Lit, MacroDelimiter, Meta};

const REVIEWED_MACROS: &[(&str, &str, &str, &str)] = &[
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle.rs",
        "collaboration::dependency_cycle",
        "native_witness",
        "b882379c18204238f2993a6e20118cd70a1d0ac26fed704cab5bfec79dd70cdc",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
        "collaboration::dependency_cycle::witness_walk_rule",
        "dependency_reverse_parent_slot",
        "816f6c1c66dac4677152099ba5413f95b5ec4b5b2fa995e74a4380dcf458a7f2",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
        "collaboration::dependency_cycle::witness_walk_rule",
        "dependency_reverse_parent_at",
        "508e7b39e8420336c7221bbd32dac625e09b490fe11ffdea598e780e1ac4d10a",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
        "collaboration::dependency_cycle::witness_walk_rule",
        "dependency_witness_walk",
        "800c158a13eabfb1df36ebe30b26b30a761092b23d97320279e93ae7a741c87a",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
        "collaboration::dependency_witness_walk_rule",
        "dependency_reverse_parent_slot",
        "816f6c1c66dac4677152099ba5413f95b5ec4b5b2fa995e74a4380dcf458a7f2",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
        "collaboration::dependency_witness_walk_rule",
        "dependency_reverse_parent_at",
        "508e7b39e8420336c7221bbd32dac625e09b490fe11ffdea598e780e1ac4d10a",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
        "collaboration::dependency_witness_walk_rule",
        "dependency_witness_walk",
        "800c158a13eabfb1df36ebe30b26b30a761092b23d97320279e93ae7a741c87a",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/configured_publication_selector_rule.rs",
        "governance::project_rule_draft::configured_publication_selector_rule",
        "configured_publication_target",
        "438b9f951cb9db4a11e1c89ab026739ebee2525d88d7f79c81feef1853a79a9b",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/configured_publication_selector_rule.rs",
        "governance::project_rule_draft::configured_publication_selector_rule",
        "configured_publication_destination",
        "9548ad57821a05e760d6458d8c0262064f18676e0cf54d0ea68ede7a884d0c74",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "acceptance_case_has_scope",
        "51a27b9ffaddc4cf48789aae1243184e67fac4f62ece201509317799d864659c",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "accepted_case_count",
        "f672bc38435ac56906390fabc0aa4c748c20cf943dc91db31dabe61528a633fb",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "configured_publication_identity",
        "9a3f575eae053cd7c639d06617e4ae2021d7916ebec20f0488ded04813b5a5e8",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "duplicate_acceptance_case",
        "ed64aada1bff1a9a2e3e7effec5c45d1d696ab9e0bbf85b3c9cfc808a14e11b5",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "required_acceptance_scenarios",
        "8aa65444e94ab86930d396c96a8e0951c156d880e5bdfca9dae51297d6e1b471",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "acceptance_case_has_scope",
        "51a27b9ffaddc4cf48789aae1243184e67fac4f62ece201509317799d864659c",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "accepted_case_count",
        "f672bc38435ac56906390fabc0aa4c748c20cf943dc91db31dabe61528a633fb",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "configured_publication_identity",
        "9a3f575eae053cd7c639d06617e4ae2021d7916ebec20f0488ded04813b5a5e8",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "duplicate_acceptance_case",
        "ed64aada1bff1a9a2e3e7effec5c45d1d696ab9e0bbf85b3c9cfc808a14e11b5",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "required_acceptance_scenarios",
        "8aa65444e94ab86930d396c96a8e0951c156d880e5bdfca9dae51297d6e1b471",
    ),
    (
        "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
        "version_consistency::candidate_version_rule",
        "candidate_manifest_version",
        "f3ad1ee7a07cca99debd71205af6e37c7a4730e05d300a57de87ad168f5d14a5",
    ),
    (
        "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
        "version_consistency::candidate_version_rule",
        "candidate_lock_package_stale",
        "1133342c36864c34d545f5517db1202f1e810d43071d84979295cc10a4f32073",
    ),
    (
        "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
        "version_consistency::candidate_version_rule",
        "candidate_lock_scan",
        "e5d47048a3e6dc313ad6a156786d0abdd9802f2be7b42e7628eda79bac34ef52",
    ),
    (
        "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
        "version_consistency::candidate_version_rule",
        "candidate_lock_nonempty_field",
        "29e3561e9c2fa438d3103843b36f71378ed8c5c9e8f9fb1f36a9be2a3a3a692e",
    ),
    (
        "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
        "version_consistency::candidate_version_rule",
        "candidate_lock_fields",
        "62745b7e83b9b3772aeb5c456712e96a98c7ff0bc9fcb8e3379d3d3f452b0bc4",
    ),
    (
        "crates/cockpit-release/src/version_consistency/candidate_policy.rs",
        "version_consistency::candidate_policy",
        "rust_expr",
        "891e8d71dd68929003862319a4155e5eeda18411aeddd7292d0776062d586858",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle_rule",
        "dependency_discover_consumer_anchor",
        "9f66697056e552894314a6a48aab3a4da4852a91eba59ae530349b2d00cd6c5f",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle::rule",
        "dependency_discover_consumer_anchor",
        "9f66697056e552894314a6a48aab3a4da4852a91eba59ae530349b2d00cd6c5f",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle_rule",
        "dependency_index_discovery",
        "b92af6af7c835d4c4771e2f79d048696b08f4f4dab7152e82996356b6b3139fc",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle::rule",
        "dependency_index_discovery",
        "b92af6af7c835d4c4771e2f79d048696b08f4f4dab7152e82996356b6b3139fc",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "filename_glob_execute",
        "48181ce32e97092f68d92bb0f0e60a185cdc9a421e89ec6508500df6973dd599",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "filename_glob_native",
        "7bd8a507a4fb1c35b8cd5dffe407ebadca633d8ef2dfd606a7ad245ff3308377",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "filename_glob_trailing_star",
        "611ed4ec00fae0f6cd4588506cf259899ae0933b342bbd0e9348286b9bd23fc8",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "filename_glob_step",
        "df3f38abfe6b62423243be9e7f71218eec159011b70b6d5e6b919ca1461f2a5a",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "normalized_scope_membership",
        "9b9699b3e014d0e30ee07da11361fdb1f90b4fd7c93b90188b61ac3cac002829",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "scope_prefix_boundary",
        "d8447e10d844948870aa1c45a73243849a31a87e865513598a44f93864024ec4",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "scope_glob_marker",
        "a1d08630c7e46b10af7687b3c8aae8a2fa76949a71734e5a12315dd5d2429e7e",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "scope_path_blockers_typed",
        "51c6714a395a5cffac4fd7633e04010619435f950e31cd34dbbb7024e28da0e1",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "scope_exclusion_step",
        "a60dea661b6f91d6d056063b9f525ebedbb72aee0be1ef6467c73fafe79af001",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "scope_inclusion_step",
        "e4e12e6b2aa0c47eb1a6e44cd1021db311340e3521f776c9361f16fc49e82adf",
    ),
    (
        "crates/cockpit-core/src/scope_path_classification.rs",
        "scope_path_classification",
        "scope_path_blockers",
        "56da1f673c062105b6d0e06a4cf844a4b1ef9474697f1abf6d120f4a195fb195",
    ),
    (
        "crates/cockpit-release/src/resume/receipt_replacement.rs",
        "resume::receipt_replacement",
        "completed_receipt_replay",
        "f6044c65567c21d0f0de370de63292d01085057ed742b4501fa1711faac3b35d",
    ),
    (
        "crates/cockpit-release/src/resume/receipt_replacement.rs",
        "resume::receipt_replacement",
        "history_receipt_step",
        "429fdc096a5abb4d747e044e15d86850d57ed6c0145c1a1abb59eaa305033edd",
    ),
    (
        "crates/cockpit-release/src/resume/receipt_replacement.rs",
        "resume::receipt_replacement",
        "stage_receipt_replacement",
        "5f03208d720aacd2486e578c023ff5d84455edddd47de43997c54bdf4bf841f9",
    ),
    (
        "crates/cockpit-release/src/resume/receipt_replacement.rs",
        "resume::receipt_replacement",
        "commit_validated_receipt",
        "93462c599d3a9bd4e0114f7f1482ff99ccd3db29aeb3da284b70ffec8198e55b",
    ),
    (
        "crates/cockpit-release/src/resume/receipt_replacement.rs",
        "resume::receipt_replacement",
        "receipt_replacement",
        "11a54f4b6b4b92c033b2b3759f4aa582bb4bc0f612fd9d9b4f9274b7025fbe14",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/version_parser.rs",
        "published_predecessor::version_parser",
        "native_expr",
        "9f5b620735658d67cc99acf7aeac5223810d8ec98b2ba474b8c7b2a134019288",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/version_rule.rs",
        "published_predecessor::version_rule",
        "predecessor_decimal_digit",
        "15fe5aec47bf2b2d0480caf3246b5140a628a212471b1968bb58322aaadd52fd",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/version_rule.rs",
        "published_predecessor::version_rule",
        "predecessor_decimal_component",
        "2732bea86184f548b66e3fa2f9a5a5ac6e1bd3116d919dfb0183c25d96884958",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/version_rule.rs",
        "published_predecessor::version_rule",
        "predecessor_tag_version",
        "f33f964b6f83a96b2ce053bf50f2f856784b292f6d3e949f6c02626879d14dfd",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/version_rule.rs",
        "published_predecessor::version_rule",
        "predecessor_version_array",
        "5ee4e5f177ac44f18d9aa2f63e9cf5234ed745ba6b68d592faba0ae1a67f3a36",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/rule.rs",
        "published_predecessor::rule",
        "predecessor_exact_exit",
        "bb3f3da29cd4f41e01d10a3f52a12d007c0c5d65e5c8ae3a87a8fe080d4a0563",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/rule.rs",
        "published_predecessor::rule",
        "retain_latest_eligible_version",
        "471cb0263d12d9ecc1c9da91f9792f150f367e4e761d440a94780f77513d8a44",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/rule.rs",
        "published_predecessor::rule",
        "version_precedes",
        "0fc1e91e89e0d5cda0bd12e289dfe0e2ce37d6b84e7eccbfe86fe3a318167d90",
    ),
    (
        "crates/cockpit-release/src/published_predecessor/rule.rs",
        "published_predecessor::rule",
        "predecessor_exit",
        "42ff86372af5054e34bedd2a2131a9a8a83e9ba313cc68df71dd047c3d47b1ad",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "reconcile_trusted_remote_rule_state",
        "2bcd845ef8d057f897164a67d7b8f902da9ca62c099a1de8e85d322e8a618488",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "governance::runtime::managed_project_effect::configured_policy_session::selection_rule",
        "synchronized_refresh_admission",
        "37581cf0c7ec14ae9691140923ef49eba1c76e114148076c17c0acb9494b9046",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "governance::runtime::managed_project_effect::configured_policy_session::selection_rule",
        "same_session_rule_refresh_may_adopt",
        "c8cef70aecf8e00b61fc738a34a2fc831beed91b2ae77a6dfce7e2a5943b587b",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "governance::runtime::managed_project_effect::configured_policy_session::selection_rule",
        "route_synced_policy_version_diagnostic",
        "9b2e92d75c9479cf2bcf1257d050da832e6151bb89e0f03338fc165ecb9c4de8",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "governance::runtime::managed_project_effect::configured_policy_session::selection_rule",
        "exact_project_rule_enrollment",
        "29a4a2b29838521a803a5aa4652d34c508b5f0e5ac35fc8213b5e1af776691e0",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "governance::runtime::managed_project_effect::configured_policy_session::selection_rule",
        "available_synced_policy",
        "20adde89552fa210db0c6edda03d18fb3362426c98b22d8eca57d0cabc269c14",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "evidence_scalar_whitespace",
        "3ee2d0de88d3071442c344ef61c25d0ede173cccfa5c9be2689042c8b2ac50c1",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "evidence_scalar_control",
        "5c994c4081cb0103c0a4daf2022851e6fc83247f958eb8e5072529dd9549c996",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "evidence_reference_namespace_matches",
        "9f4da4474ece41d6a0ccd9547af1efc59df2d4c7a699515534b5386b396aee61",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "evidence_reference_kind",
        "a989ca8d69b0269450e5e81f712ee4ff1ad56785cb854f32cdb413a84f038901",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "evidence_component_is_safe",
        "221ef117334c1eced4fce63d82e63a48856996e389b830f03165b4ff829806c7",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "evidence_component_fold",
        "145cac94aabe610b16b655faa6250472e1c943d73e1fa60da4c12826248002c9",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "evidence_scalar_whitespace",
        "3ee2d0de88d3071442c344ef61c25d0ede173cccfa5c9be2689042c8b2ac50c1",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "evidence_scalar_control",
        "5c994c4081cb0103c0a4daf2022851e6fc83247f958eb8e5072529dd9549c996",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "evidence_reference_namespace_matches",
        "9f4da4474ece41d6a0ccd9547af1efc59df2d4c7a699515534b5386b396aee61",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "evidence_reference_kind",
        "a989ca8d69b0269450e5e81f712ee4ff1ad56785cb854f32cdb413a84f038901",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "evidence_component_is_safe",
        "221ef117334c1eced4fce63d82e63a48856996e389b830f03165b4ff829806c7",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "evidence_component_fold",
        "145cac94aabe610b16b655faa6250472e1c943d73e1fa60da4c12826248002c9",
    ),
    (
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        "coordination_store::environment_drift_record_rule",
        "environment_drift_native_eq",
        "1f48c9fd0743017362cbae7a3f39a5d2de2d14eba135114d225cf0540db88a37",
    ),
    (
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        "coordination_store::environment_drift_record_rule",
        "environment_drift_latest_history",
        "9d7bc06642af5e1c99e5b48e9b22251878a089451c1a3f9bfd2df5fd0614a94c",
    ),
    (
        "crates/cockpit-repository/src/coordination_registration_route_rule.rs",
        "coordination_store::coordination_registration_route_rule",
        "registration_reader_matches_requested_identity",
        "d083033f84e6c7ba79328fd98c1d18227d8f7b8e68170b961e17257d7841d3c0",
    ),
    (
        "crates/cockpit-repository/src/collaboration/coordination_tracking_rule.rs",
        "collaboration::coordination_tracking_rule",
        "tracking_supervisor_receipt_matches",
        "273b5b400215093ac57f04f3e7c2e16ddd9f3a530a9a53a834dcb503caa8eec0",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "reviewed_rule_record",
        "e89e6363460c0e2e84bb1af533a6c2fcb9d44fe7c6a91076b515922250313f30",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "checked_selector_effect_matches",
        "ec27715fed22d40833055833e82217f9203d9b064274266bd664621f0a884c3b",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "checked_selector_observation",
        "55c38049f78e6a3317de6cf79de4c9950645b8856fe89599f948ad6cc0bb56a2",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
        "governance::object_execution::selector_lookup_rule",
        "exact_project_selector_matches",
        "36400330f8eb726d06818f9b332fdce4e0c737f965af3782f8a520a88d8fc660",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
        "governance::object_execution::selector_lookup_rule",
        "exact_project_rule_match",
        "10a3f92ab48c1ab9875b014ad2922001dc5bb303346ea2535f661b77e7bf5b48",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "checked_rule_selection",
        "91074e8306f9778d8009c18c23c548bb0d83204b886dafe9c0e64496add668fd",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "checked_product_authority_matches",
        "9714e4bd86abdbbca31328894ea323b91c540c4e46934841c1e7b3c239ee25dc",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "rule_maintenance_underscore_bytes",
        "1dc66ad223f8e0828a34a01b95b8e22796d5e0e3ad1a58db00163340732122a7",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "reserved_rule_token",
        "5746e4ddfd03cc7c77451dff8078d207f79030b4c1bbc6ae4484fc89762eac45",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "required_case_inputs",
        "c758df94cf9e12739e0a676b146379c8707ade96be5a29af666fe0030fab04f7",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "rule_maintenance_underscore_bytes",
        "1dc66ad223f8e0828a34a01b95b8e22796d5e0e3ad1a58db00163340732122a7",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "reserved_rule_token",
        "5746e4ddfd03cc7c77451dff8078d207f79030b4c1bbc6ae4484fc89762eac45",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "required_case_inputs",
        "c758df94cf9e12739e0a676b146379c8707ade96be5a29af666fe0030fab04f7",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured/push_target_rule.rs",
        "governance::runtime::effective_project_rule::configured::push_target_rule",
        "local_rule_push_target_matches",
        "6e8d425cfe9f9a90bdda28188c51666890fc79443595fbba442afeccac26ddad",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/scope_rule.rs",
        "governance::object_execution::scope_rule",
        "registered_scope_typed",
        "3fa6f784af7914a3de69e601b7e2e678ee0bb34c0cbcc473ccac2fd5d61a3978",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_target_matches",
        "48ba199f3b94988a4a4d676667aaa89ea2cd1463ab62d7ebeb145a6efaefc2ef",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_successor_available",
        "309887b7fef88ada253d4aadfbc0994d94a01f9630d5e269b4e1457fffe7d5d8",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_replacement_scope_matches",
        "71407fd258a6c6133e23b1fa3e6c6aa4aff58557aa8988c3dcc3f20f1990c7ee",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_rechecked_open_head_matches",
        "1415ef5d0152e007f12d24cbc3f2c80c2878c53d5407fd4dd8e4fe7b8da463de",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_head_width",
        "5ce026837e0bf5358cd9a8c223a9fc94d16d637ab68138f90db69ed575193e88",
    ),
    (
        "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
        "superseded_review::superseded_review_identity_rule",
        "hosted_review_ascii_fold",
        "654bb2fa055dd15223693c34419c08962f76e5e103073675ce0b3aef860eff1a",
    ),
    (
        "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
        "superseded_review::superseded_review_identity_rule",
        "hosted_review_same_project",
        "66ceabae32f2556e53d61aa4a6b2387b3c3aad4f0f5814147d6f08e073a271ba",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_head_ascii_hex",
        "6e08f814536142ad116b967c73c990661b9746b61befbbbe1004c9a634747240",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_close_permit_after_claim",
        "00894a4d067bfb967b04186654a9b0781fdaaf2ae9dbb4860404929b4a0d914c",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_approved_head_changed",
        "873536e6449c3a5c1189d5a0b8f33037e1b5f362d9c0925be7a8316ffc49cbce",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "typed_project_rule_readback",
        "c4bcdc2d1592a04e937d1d4dff6cef7e618a34b986a75428b39c7718a5356419",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "object_execution_early_typed",
        "48933430e1ec51db187186f06a83ed9f130d8c019d8c04830588477ead13c9fa",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "object_execution_authority_decision",
        "52f14c0a0d9c8c0394978d6b66f3c4fb70c5ac43664c8981c93bc9b257136e80",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "exact_object_execution_rule_binding",
        "66bb2b9e3d97ef8812dbc3b4513abea4136c5c8a197b3775bf7fce95e70863b5",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "exact_object_execution_binding",
        "1961eac21902e365b136c2dd713aeadaf7837d32dce6a541aa5cc6ac753a063b",
    ),
    (
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "governance::governance_rule_change::rule",
        "exact_rule_authority_lineage",
        "aa680a21dadad3d14f4df84fc2772738e2b10c9543d28d9f1583baf23c604547",
    ),
    (
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "governance::governance_rule_change::rule",
        "current_rule_write_block",
        "3f1b9925476e1a8837001ebb6d00c81cbf837e376dbd66b3be69869613693d75",
    ),
    (
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "governance::governance_rule_change::rule",
        "rule_change_permit",
        "d0cfbf92f8c30d8116adf58296e3a2839c35a61e6d7800e1cc9d072b5f4d9d7d",
    ),
    (
        "crates/cockpit-core/src/governance/branch_publication/rule.rs",
        "governance::branch_publication::rule",
        "branch_publication_admission",
        "db93c4cba7ae71253e818ce7fedb8b7d7b95903a50bc5cc73065a1c2bc90be36",
    ),
    (
        "crates/cockpit-core/src/governance/protected_host_write/rule.rs",
        "governance::protected_host_write::rule",
        "protected_host_write_exact_inputs",
        "063604e06c22ff9a733a78993db888475a8dbb763007d365db9231536b20ed39",
    ),
    (
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "governance::governance_assurance::rule",
        "host_project_rules_enabled",
        "071e5956a17d9103f2d6bc5c07cbaf57db3a4c1c5e5442704137bf4c608eb4f4",
    ),
    (
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "governance::governance_assurance::rule",
        "host_assurance",
        "b930f6f0ca7a6668e481671e0743b385b905741a8a5bfde105c40a571254396c",
    ),
    (
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "governance::governance_assurance::rule",
        "effect_protection",
        "91190e3b768005b1d84e13b36e196cf5d0b2421da03ae5ce6a7e4f648e8ab06f",
    ),
    (
        "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
        "governance::git_effect_authority::rule",
        "git_effect_reviewed_verdict",
        "9bee681a375111428e59769d7d2bb7574ee5e2892413c46b1d4a666b01489008",
    ),
    (
        "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
        "governance::git_effect_authority::rule",
        "exact_git_effect_scope",
        "bb8304fa4fabe89e59f88fdf39929444e700a77192e6fefc8776c3ab309a1256",
    ),
    (
        "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
        "governance::git_effect_authority::rule",
        "configured_publication_floor",
        "d94f4d0b41b05e6a2f2ef3d38c8900cde86b67b59da610b38306d6874ce3f181",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "review_head_matches",
        "ac91540853f0f68495bf854e3d32a488f49fbde0e7efd484294e49fbd87fe160",
    ),
    (
        "crates/cockpit-repository/src/collaboration/registration_head_scope/registration_head_scope_rule.rs",
        "collaboration::registration_head_scope::registration_head_scope_rule",
        "head_drift_blocks_current_action",
        "34e2962d8e0fa9a847547e126ade0219b4fb036722a60ed5386ab552885066d9",
    ),
    (
        "crates/cockpit-repository/src/collaboration/registration_head_scope/registration_head_scope_rule.rs",
        "collaboration::registration_head_scope::registration_head_scope_rule",
        "registration_scope_allows_action",
        "6119543865fc2e759eddd4c9de59c45126ea13e0d688cdf7fc7e629a21bfe5c5",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
        "collaboration::composition_scope_rule",
        "may_reconcile_composition_scope",
        "bd9ef347d5ae1ed61dc986046c08f7a1a13fa602a876f93193ee43d0f97f528c",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
        "collaboration::composition_scope_rule",
        "scopes_require_isolation",
        "1dd3762ae99a233c91772189d641c384a8d248ccf0e7fd0123d442016a16bb4a",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
        "collaboration::composition_scope_rule",
        "scope_custody_needs_review",
        "721fb1e26001ca1aa02c16c0e5f167d367033f78fdfe99eb77a7262cfa354fea",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
        "collaboration::composition_scope_rule",
        "may_prepare_deferred_scope_successor",
        "0d58ba7cd93b1bcce5a9a7c852da6493a1f2339d07a1506b8677c79ea4d36a94",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
        "collaboration::composition_scope_rule",
        "may_retire_deferred_scope_predecessor",
        "c65403d873fa30804539b4c308c2354fe8318ab09c862012969785db2321d43b",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_scope_rule.rs",
        "collaboration::composition_scope_rule",
        "can_project_deferred_scope_conflict",
        "1b386bc33ab88cb411786b480da20aceadf9dde2ff515c9675458a19d643bda1",
    ),
    (
        "crates/cockpit-repository/src/collaboration/coordination_confirmed_pause_rule.rs",
        "collaboration::coordination_confirmed_pause_rule",
        "pause_after_exact_stop_receipt",
        "bda63aee630651fe9a533bc7799cf80e45ac92ed9f159fb56cb353505bae922d",
    ),
    (
        "crates/cockpit-repository/src/collaboration/coordination_confirmed_pause_rule.rs",
        "collaboration::coordination_confirmed_pause_rule",
        "may_record_pause_for_current_owner",
        "4092f56a5a789a4b3e35adacbbfa7f24b3e255736260b88424ac7acddd78554e",
    ),
    (
        "crates/cockpit-repository/src/collaboration/coordination_resume_rule.rs",
        "collaboration::coordination_resume_rule",
        "selected_for_resume",
        "f3c9d33e034b222f624f20e9a10028b15f9cb32d4f7b0347c0bbe37eeaa76b7b",
    ),
    (
        "crates/cockpit-repository/src/collaboration/coordination_tracking_rule.rs",
        "collaboration::coordination_tracking_rule",
        "may_track_bound_composition",
        "675a47b60d9e35b59c689bd9ee8bd31918a74250cc2892b7162a72b1c30eb184",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle_rule",
        "dependency_graph_claim",
        "e480097ef8e4dff9f9f7650e81977bafe31b9ebbfd05323d8fc9ad13b21e9230",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle_rule",
        "dependency_component_blocks",
        "f020fef25035a3f602659021610d6f6e840855e50f64f36ad630ada6c14fcbe3",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle::rule",
        "dependency_graph_claim",
        "e480097ef8e4dff9f9f7650e81977bafe31b9ebbfd05323d8fc9ad13b21e9230",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle::rule",
        "dependency_component_blocks",
        "f020fef25035a3f602659021610d6f6e840855e50f64f36ad630ada6c14fcbe3",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle_rule",
        "dependency_cycle_reaches_consumer",
        "8554e702551b30d9e6fe9f827a511729bf8892bc479429f2919d6a1df0f6d3a5",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle::rule",
        "dependency_cycle_reaches_consumer",
        "8554e702551b30d9e6fe9f827a511729bf8892bc479429f2919d6a1df0f6d3a5",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_registered_scope/rule.rs",
        "collaboration::composition_registered_scope::rule",
        "registered_composition_scope_is_current",
        "dac99ea9c19dbde0e91134aca445867bbf2f7bdd93ead35e900878cb04d7632a",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_supervision/backend_rule.rs",
        "collaboration::composition_supervision::backend_rule",
        "supports_full_composition_supervision",
        "56ad2ec3a32d95fa8288a1b5d1131b4d0860413b329bab03b4039d30ef68eb0a",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs",
        "collaboration::composition_supervision::supervisor_registration_name_rule",
        "portable_supervisor_digest_byte",
        "b0ca555ecc50387fb7a077eb972c7fd4adc34e11f8494a634e4d0c91c10ee0e4",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs",
        "collaboration::composition_supervision::supervisor_registration_name_rule",
        "portable_supervisor_digest_loop",
        "d4c796f2c8c1b240525c5364b572ff032e5a4695a553084292ea158c199bf1dc",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs",
        "collaboration::composition_supervision::supervisor_registration_name_rule",
        "portable_supervisor_native_expr",
        "b882379c18204238f2993a6e20118cd70a1d0ac26fed704cab5bfec79dd70cdc",
    ),
    (
        "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
        "coordination_store::logical_retirement_commit_rule",
        "logical_retirement_commit_route",
        "955f2aacd7d506d73382dee4fdf4b48f4b8f5d6e55c5f85a4a09bb3166b16f46",
    ),
    (
        "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
        "coordination_store::logical_retirement_commit_rule",
        "may_assign_unmarked_logical_identity",
        "9cba69f313b67b5edf431ed3c634b86d4e50cd08cbb34182fbaeb3507f2a6bac",
    ),
    (
        "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
        "coordination_store::logical_resource_retirement::commit_rule",
        "logical_retirement_commit_route",
        "955f2aacd7d506d73382dee4fdf4b48f4b8f5d6e55c5f85a4a09bb3166b16f46",
    ),
    (
        "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
        "coordination_store::logical_resource_retirement::commit_rule",
        "may_assign_unmarked_logical_identity",
        "9cba69f313b67b5edf431ed3c634b86d4e50cd08cbb34182fbaeb3507f2a6bac",
    ),
    (
        "crates/cockpit-repository/src/coordination_pause_request_rule.rs",
        "coordination_store::coordination_pause_request_rule",
        "pause_request_entry",
        "a20840b85f176bc318e5726a0adb97a7fc7b769aee70fb6327506a1fb637683d",
    ),
    (
        "crates/cockpit-repository/src/coordination_pause_request_rule.rs",
        "coordination_store::coordination_pause_request_rule",
        "pause_request_intent_matches",
        "2fa5becb7d6d8d343097dc25f865d3cac07707a9a9708b42b17784632f23bb08",
    ),
    (
        "crates/cockpit-repository/src/coordination_acknowledge_rule.rs",
        "coordination_store::coordination_acknowledge_rule",
        "may_acknowledge_current_request",
        "95aff8c6fa5139b5f49c51fece1196e8f4cb88d7b2406406fec593332a3f72d8",
    ),
    (
        "crates/cockpit-repository/src/coordination_impact_binding_rule.rs",
        "coordination_store::coordination_impact_binding_rule",
        "may_record_bound_impact",
        "754da2e3ceaa532721d6c2d8c58e5908ff036170764e01e83a19ab7a30ce413b",
    ),
    (
        "crates/cockpit-repository/src/outcome_publication_binding_rule.rs",
        "coordination_store::outcome_publication_binding_rule",
        "outcome_provider_binding",
        "1d0b1730333091cffdba85bc37ce3fb52859e84852aa9a7eeb84705f09ddf6ac",
    ),
    (
        "crates/cockpit-repository/src/coordination_registration_route_rule.rs",
        "coordination_store::coordination_registration_route_rule",
        "registration_update_route",
        "873939b15dc12b5857613666f73aa67878fb451e068b326af42bae978e300f74",
    ),
    (
        "crates/cockpit-repository/src/coordination_recovery_binding_rule.rs",
        "coordination_store::coordination_recovery_binding_rule",
        "exact_impact_recovery_binding",
        "52d3aafdb4aa7343934821c741fdf803b4f4f60f13e6294c7d63989a7066a221",
    ),
    (
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        "coordination_store::environment_drift_record_rule",
        "environment_drift_history_matches",
        "c9dd2ec0561ac2993166d5f022b6e5adab10a890b8814824f9d9dea9ceb34604",
    ),
    (
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        "coordination_store::environment_drift_record_rule",
        "environment_drift_record_route",
        "76b10acbea0d9173aefff474a2a6851c1b399a2ad9be537086fc65141bf06184",
    ),
    (
        "crates/cockpit-repository/src/reservation_lifetime_rule.rs",
        "coordination_store::reservation_lifetime_rule",
        "reservation_claim_route",
        "49a7b4c80f5960b06af7cabfae2eeccd7dbc075d132573674f55077ba5c00fd1",
    ),
    (
        "crates/cockpit-repository/src/reservation_lifetime_rule.rs",
        "coordination_store::reservation_lifetime_rule",
        "reservation_release_writes",
        "3b90bf0a49112c169241ec0760fd8122649af6709b8240e93bcc55d56602d795",
    ),
    (
        "crates/cockpit-repository/src/resource_quarantine_projection_rule.rs",
        "coordination_store::resource_quarantine_projection_rule",
        "resource_reservation_quarantine_projection",
        "866eb0cc45d85736f2c56728e501afc482af7b349e485790acc90be57969ac76",
    ),
    (
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
        "superseded_review::exact_close_rule",
        "exact_review_close_admission",
        "40a95f2c3de57dd534906e20c1fe6f749c85199b945d1fbf032f649bea490d98",
    ),
    (
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "governance::governance_rule_change::rule",
        "first_rule_write_block",
        "6e881b023a0ada52d764918d221f74d6889767e25733e691815c1b82dacb5add",
    ),
    (
        "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
        "governance::git_effect_authority::rule",
        "select_git_effect_verdict",
        "d882ac27e975a19308a4b2cf2b2f2527617007508478e471b8db9eabe30448bf",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/selector_rule.rs",
        "governance::project_rule_draft::selector_rule",
        "project_rule_effect_uses_destination",
        "40a697999034c451db02096085b18b6b4d205699c820f474db9152c425c95d97",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/selector_rule.rs",
        "governance::project_rule_draft::selector_rule",
        "has_exact_destination_shape",
        "60a0cd9bb41028f43043fb96ebeeda5b240562e5d18862a2fe68ce07802857ab",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/selector_rule.rs",
        "governance::project_rule_draft::selector_rule",
        "project_rule_retained",
        "cba2d7eb0d76ecc5325a8d2ae8e5111ef9dde013816012017feb25a3de540102",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft.rs",
        "governance::project_rule_draft",
        "impl_identifier",
        "c39eaa5dc03bc867fb2915cf732604252d9f2ca7d67728e25a8f94ccbe581913",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/object_effect_lifecycle_rule.rs",
        "governance::runtime::managed_project_effect::object_effect_lifecycle_rule",
        "object_effect_step",
        "8435f676e1ee70822493a75fd8f2ceaeaca4e6077e5dd433a5464b59aff48f41",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs",
        "governance::runtime::managed_project_effect::configured_policy_session::selection_rule",
        "select_synced_object_policy",
        "b22b3a30d834867264f618fc0efd67ba8e3549e505e8c2cf5b87294c2153e737",
    ),
    (
        "crates/cockpit-repository/src/repository_facade/repository_attachment/hosted_attachment_rule.rs",
        "repository_facade::repository_attachment::hosted_attachment_rule",
        "hosted_attachment_matches",
        "35987bf58623ac08b052997ed3bbe3a5ac55898e9a01d8d5dfd30ef01599d303",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "object_execution_early_decision",
        "7569db6795fa6ca35d05740090436dfe21dfa1f93babbbc21ee9490cd75a3dfe",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "object_execution_exact_decision",
        "930e97020644fb8c8660b8b5fe22d365da500e8668501239759fb0f0ffa6508a",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/rule.rs",
        "governance::object_execution::rule",
        "project_rule_readback",
        "50f9d7918e22074f18428e3b4c1e10b856ede06eae90fea0ea64f875a7d1f1c5",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/scope_rule.rs",
        "governance::object_execution::scope_rule",
        "propose_scope_rule",
        "6e4777dd293731a0f8decc42e0fa885a6f12b7575794255a68a04cc7abf34954",
    ),
    (
        "crates/cockpit-core/src/governance/object_execution/scope_rule.rs",
        "governance::object_execution::scope_rule",
        "may_publish_draft_activation",
        "f6976d2f9c035a717c85c47bc64aae3b964fe1cffec36232434b4e8a68a2d691",
    ),
    (
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "governance::governance_assurance::rule",
        "strong_path",
        "d4b5e7a572dccc03e44b4b975cc7c958f109464fcb51d796a3963fd168001436",
    ),
    (
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "governance::governance_assurance::rule",
        "protected_commit_check",
        "fafe1607b0a41df3b845ebc4033d1ab781eb9bef1456b60931e4605caecb566f",
    ),
    (
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
        "governance::governance_assurance::rule",
        "project_rule_enablement",
        "163355d8d2fee8a644056d6250a6ff8915de418ea692fcd75e0176acfc7d0bf4",
    ),
    (
        "crates/cockpit-repository/src/governance/managed_git_effect/boundary_rule.rs",
        "governance::managed_git_effect::boundary_rule",
        "require_enforced_boundary",
        "bca7acd19640e0e28ef6a225effa96ba42a49fa0f531dc287b8a45d2ad2d53ca",
    ),
    (
        "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
        "governance::rule_publication::rule",
        "attempt_route",
        "50931b96cbbe8ceee3e1952006c7340dcf415eac0ef08563c899db5b3b027ad2",
    ),
    (
        "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
        "governance::rule_publication::rule",
        "same_review_receipt",
        "b58f596c0f97f5b49fa6ac3313f044ea0c3d103da207ab355a5585ca8194980b",
    ),
    (
        "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
        "governance::rule_publication::rule",
        "bind_candidate",
        "4577fd781d2d0ac7d23b47dc0a70402c8e41d4af50388c968a58ce873f96b0fe",
    ),
    (
        "crates/cockpit-core/src/governance/governance_rule_change/rule.rs",
        "governance::governance_rule_change::rule",
        "same_rule_authority",
        "f9e191ead0d5c7ac633e107ad348ab4ed6d7bfb9b5f89ee1d62e01981384c876",
    ),
    (
        "crates/cockpit-repository/src/governance/managed_git_effect/boundary_rule.rs",
        "governance::managed_git_effect::boundary_rule",
        "exact_external_receipt",
        "e22200ff8eaba7bf483a6754762ed231a730381a9781cece01923645514e7299",
    ),
    (
        "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
        "governance::rule_publication::rule",
        "exact_rule_runtime_record",
        "dc5ba3fcb0ef5576f86086616019559f0f45a3f72c029930aa6d33f2c24c2e91",
    ),
    (
        "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
        "governance::git_effect_authority::rule",
        "configured_publication_matches",
        "84fc7de0b56eaced6d24eae6f8018f9a7c4ee74d1277a2400fe13d5302d51531",
    ),
    (
        "crates/cockpit-core/src/governance/governance_rule_change/publication_budget.rs",
        "governance::governance_rule_change::publication_budget",
        "configured_budget_transition",
        "d064355d898f2673ce08430aeaba106eacfe29eed1007d2ecf5d41e9c39da767",
    ),
    (
        "crates/cockpit-core/src/governance/parent_effect_budget/rule.rs",
        "governance::parent_effect_budget::rule",
        "parent_spend_decision",
        "abab8e69336cbd2dd51563841b7f7b016ae2b03d670fd3e571780f7dd2126266",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "configured_publication_case",
        "4f45725881de2368f0f9dab503b9e5555134f7a89a6b977074f16e717490ae51",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "configured_publication_case",
        "4f45725881de2368f0f9dab503b9e5555134f7a89a6b977074f16e717490ae51",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "required_case_agrees",
        "a13086f7b632ea3470b6a4c771b71803cae5e0a52231e64e8f42c83c825db8bd",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "required_case_agrees",
        "a13086f7b632ea3470b6a4c771b71803cae5e0a52231e64e8f42c83c825db8bd",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
        "targets_reserved_rule_maintenance",
        "cd1d871f741cd16a1d0cb01a6d619ce209af7d171995b809631b2cb8069a53ac",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "targets_reserved_rule_maintenance",
        "cd1d871f741cd16a1d0cb01a6d619ce209af7d171995b809631b2cb8069a53ac",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "checked_effect_decision",
        "cc33faa00018ad16315c094e0212d37328af564b70a1d7b8df63858d949e431c",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "protected_rule_effect",
        "2b18f0c347741a11fcdb785196ece3e325fdc07011ad71e60720ec0a84c87bd6",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "restriction_floor",
        "b7d0fff56797b15e29343f4bfa92121d54f5c80df349b8c4e8cd16079a9b844a",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
        "governance::project_rule_draft::candidate_certificate_rule",
        "review_project_selector",
        "cb2bfd9c782f1029bd548c804ed14bae702fd06c65d8cd44526e320234c343bb",
    ),
    (
        "crates/cockpit-core/src/governance/protected_host_write/rule.rs",
        "governance::protected_host_write::rule",
        "protected_host_write_matches",
        "5b238a28b7de1cdf01462f0f83ae5da36aed4701f06cf509caf7d6899a5be0ae",
    ),
    (
        "crates/cockpit-core/src/governance/work_item_intake_rule.rs",
        "governance::work_item_intake_rule",
        "work_item_intake_admission",
        "f6359087e6ba2912f2cde737e16bb945983e84c9ae0770319d018b43f6814786",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_target_observation/rule.rs",
        "collaboration::composition_target_observation::rule",
        "target_allows_start",
        "ca6f24f8a74debf17d69a41161e9e855a7900281b6fec3cfd745bce265d24901",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs",
        "governance::runtime::declared_rule_review::prepared_subject::prepared_rule",
        "same_configured_review_gate",
        "d4f5709a5549b55edd967d2d43c6db2460a3061b4f64471d6216aecae94c80de",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs",
        "governance::runtime::declared_rule_review::prepared_subject::prepared_rule",
        "same_prepared_subject",
        "ae7abf9b6d003f2abcabe34c6d64839807f4bfa2eaddda9ef9790daf23df2490",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/declared_rule_review/selection_rule.rs",
        "governance::runtime::declared_rule_review::selection_rule",
        "prepare_project_rule_review",
        "7d44628e458444b61ec6555503016fe86d48905b9a82365f249a425d3b7e5e5a",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured/push_target_rule.rs",
        "governance::runtime::effective_project_rule::configured::push_target_rule",
        "same_push_target",
        "82ad337b36e7c92f8919bf2ecdb9ff6c1b5cc9878eb896f7f117a7d3e8375455",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/effective_project_rule/configured/target_rule.rs",
        "governance::runtime::effective_project_rule::configured::target_rule",
        "same_configured_target",
        "240bfbdcb740869e1acc54fa24d8fcbdb9181fada0f7b56fa040e98de71a8432",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "observe_evidence_record",
        "efb5296e108d44ec2d68aacb9cd6b2b54eff8c0f7f1e56535b73a2293697fc75",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "observe_evidence_record",
        "efb5296e108d44ec2d68aacb9cd6b2b54eff8c0f7f1e56535b73a2293697fc75",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "confirmed_rule_push",
        "6fd9a44c5359ce62c63174c90eb1b3ea19b23c8c5084891ad12b64fc949367de",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "exact_reviewed_git_commit",
        "21a54e9bd8358d1df1737c3c42053a1e3f20408dc12a4d2c8b4303b87dcbcf06",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "final_rule_send_is_authorized",
        "00c8092cb5875bf33e98f8b6096c87230c814c4c1e2d49646f151c5f433067d7",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "same_reviewed_remote_base",
        "1d1e4d00ae76c2fc49e1b16ed1e91ade9e56e82f620a869517a286d0b068c715",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "same_rule_push_target",
        "76b62802e6843f6a023a38742999ca17fcb4f760e4f8213947e6a47f7e7dc9de",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/readback_rule.rs",
        "governance::runtime::ordinary_git::readback_rule",
        "managed_rule_confirmed_readback",
        "125f1d3682e608cde06b59290953f7d1788adf6625e90b480388e1ace6262fa8",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/readback_rule.rs",
        "governance::runtime::ordinary_git::readback_rule",
        "retain_confirmed_rule_readback",
        "ebf854b7d688f4cdc32043a01fd188a79d829e154b0f8638dd77fcc690a442b2",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/qualified_local/ordinary_scope_rule.rs",
        "governance::runtime::qualified_local::ordinary_scope_rule",
        "ordinary_submission_scope",
        "2ba6d6032745ca566029bd8726e84c375f546f6ed3e6deb18cf0896a8fbe9b49",
    ),
];

fn add_canonical_tokens(hash: &mut Sha256, tokens: TokenStream) {
    fn value(hash: &mut Sha256, kind: u8, value: &str) {
        hash.update([kind]);
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }

    for token in tokens {
        match token {
            TokenTree::Group(group) => {
                hash.update([
                    0,
                    match group.delimiter() {
                        Delimiter::Parenthesis => 0,
                        Delimiter::Brace => 1,
                        Delimiter::Bracket => 2,
                        Delimiter::None => 3,
                    },
                ]);
                add_canonical_tokens(hash, group.stream());
                hash.update([1]);
            }
            TokenTree::Ident(ident) => value(hash, 2, &ident.to_string()),
            TokenTree::Literal(literal) => value(hash, 3, &literal.to_string()),
            TokenTree::Punct(punct) => {
                hash.update([
                    4,
                    match punct.spacing() {
                        Spacing::Alone => 0,
                        Spacing::Joint => 1,
                    },
                ]);
                hash.update(u32::from(punct.as_char()).to_le_bytes());
            }
        }
    }
}

pub(super) fn canonical_source_digest(tokens: TokenStream) -> String {
    let mut hash = Sha256::new();
    add_canonical_tokens(&mut hash, tokens);
    format!("{:x}", hash.finalize())
}

fn canonical_macro_digest(item: &ItemMacro) -> String {
    let mut hash = Sha256::new();
    hash.update([match &item.mac.delimiter {
        MacroDelimiter::Paren(_) => 0,
        MacroDelimiter::Brace(_) => 1,
        MacroDelimiter::Bracket(_) => 2,
    }]);
    add_canonical_tokens(&mut hash, item.mac.tokens.clone());
    format!("{:x}", hash.finalize())
}

pub(super) fn reviewed_macro_drift(repo: &Path) -> Result<serde_json::Value, String> {
    let paths: std::collections::BTreeSet<_> = REVIEWED_MACROS
        .iter()
        .map(|entry| (entry.0, entry.1))
        .collect();
    let mut findings = Vec::new();
    for (path, scope) in paths {
        let source =
            fs::read_to_string(repo.join(path)).map_err(|error| format!("{path}: {error}"))?;
        let parsed = syn::parse_file(&source).map_err(|error| format!("{path}: {error}"))?;
        let mut observed = std::collections::BTreeMap::new();
        for item in &parsed.items {
            if let syn::Item::Macro(item) = item
                && item.mac.path.is_ident("macro_rules")
                && let Some(name) = &item.ident
                && observed
                    .insert(name.to_string(), canonical_macro_digest(item))
                    .is_some()
            {
                return Err(format!("{path}: duplicate observed macro {name}"));
            }
        }
        for (_, _, name, expected) in REVIEWED_MACROS
            .iter()
            .filter(|entry| entry.0 == path && entry.1 == scope)
        {
            let actual = observed.remove(*name);
            if actual.as_deref() != Some(*expected) {
                findings.push(serde_json::json!({"path":path,"scope":scope,"name":name,"previous":expected,"current":actual}));
            }
        }
        for (name, current) in observed {
            findings.push(serde_json::json!({"path":path,"scope":scope,"name":name,"previous":null,"current":current}));
        }
    }
    Ok(serde_json::Value::Array(findings))
}

pub(super) fn reviewed_macro_names(
    path: &str,
    scope: &[String],
) -> std::collections::BTreeSet<String> {
    let scope = scope.join("::");
    REVIEWED_MACROS
        .iter()
        .filter(|(registered_path, registered_scope, _, _)| {
            *registered_path == path && *registered_scope == scope
        })
        .map(|(_, _, name, _)| (*name).to_owned())
        .collect()
}

pub(super) fn reviewed_macro(path: &str, scope: &[String], item: &ItemMacro) -> bool {
    let exact_intake_export = path == "crates/cockpit-core/src/governance/work_item_intake_rule.rs"
        && item
            .ident
            .as_ref()
            .is_some_and(|name| name == "work_item_intake_admission")
        && matches!(item.attrs.as_slice(), [attribute]
            if matches!(&attribute.meta, Meta::Path(name) if name.is_ident("macro_export")));
    if (!item.attrs.is_empty() && !exact_intake_export) || !item.mac.path.is_ident("macro_rules") {
        return false;
    }
    let Some(name) = &item.ident else {
        return false;
    };
    let scope = scope.join("::");
    REVIEWED_MACROS
        .iter()
        .any(|&(file, module, macro_name, digest)| {
            path == file
                && scope == module
                && name == macro_name
                && canonical_macro_digest(item) == digest
        })
}

pub(super) fn relative_path(root: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(root)
        .ok()
        .and_then(|relative| {
            relative
                .iter()
                .map(|part| part.to_str())
                .collect::<Option<Vec<_>>>()
        })
        .map(|parts| parts.join("/"))
        .ok_or_else(|| format!("module is outside repository root: {}", path.display()))
}

pub(super) fn require_regular_module(root: &Path, relative: &str) -> Result<(), String> {
    let mut path = root.to_path_buf();
    let mut components = relative.split('/').peekable();
    while let Some(part) = components.next() {
        if part.is_empty() || matches!(part, "." | "..") || part.contains('\\') {
            return Err(format!("invalid reviewed module path {relative}"));
        }
        path.push(part);
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| format!("{relative}: {error}"))?;
        if if components.peek().is_some() {
            !metadata.is_dir()
        } else {
            !metadata.is_file()
        } {
            return Err(format!(
                "{relative}: expected a regular local module without links"
            ));
        }
    }
    Ok(())
}

const STORE: &str = "crates/cockpit-repository/src/coordination_store.rs";
const SAME_DIRECTORY_STORE_CHILDREN: &[(&str, &str, &str, bool)] = &[
    (
        "coordination_pause_request_rule",
        "coordination_pause_request_rule.rs",
        "crates/cockpit-repository/src/coordination_pause_request_rule.rs",
        false,
    ),
    (
        "coordination_acknowledge_rule",
        "coordination_acknowledge_rule.rs",
        "crates/cockpit-repository/src/coordination_acknowledge_rule.rs",
        false,
    ),
    (
        "coordination_impact_binding_rule",
        "coordination_impact_binding_rule.rs",
        "crates/cockpit-repository/src/coordination_impact_binding_rule.rs",
        false,
    ),
    (
        "outcome_publication_binding_rule",
        "outcome_publication_binding_rule.rs",
        "crates/cockpit-repository/src/outcome_publication_binding_rule.rs",
        false,
    ),
    (
        "coordination_registration_route_rule",
        "coordination_registration_route_rule.rs",
        "crates/cockpit-repository/src/coordination_registration_route_rule.rs",
        false,
    ),
    (
        "coordination_recovery_binding_rule",
        "coordination_recovery_binding_rule.rs",
        "crates/cockpit-repository/src/coordination_recovery_binding_rule.rs",
        false,
    ),
    (
        "environment_drift_record_rule",
        "environment_drift_record_rule.rs",
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        false,
    ),
    (
        "reservation_lifetime_rule",
        "reservation_lifetime_rule.rs",
        "crates/cockpit-repository/src/reservation_lifetime_rule.rs",
        false,
    ),
    (
        "resource_quarantine_projection_rule",
        "resource_quarantine_projection_rule.rs",
        "crates/cockpit-repository/src/resource_quarantine_projection_rule.rs",
        false,
    ),
    (
        "lock_recovery_tests",
        "coordination_store_lock_tests.rs",
        "crates/cockpit-repository/src/coordination_store_lock_tests.rs",
        true,
    ),
];
const OTHER_CHILDREN: &[(&str, &str, &str, &str)] = &[
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle.rs",
        "witness_walk_rule",
        "dependency_witness_walk_rule.rs",
        "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle.rs",
        "rule",
        "dependency_cycle_rule.rs",
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
    ),
    (
        "crates/cockpit-repository/src/coordination_store/logical_resource_retirement.rs",
        "commit_rule",
        "logical_retirement_commit_rule.rs",
        "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
    ),
    (
        "crates/cockpit-agent/src/superseded_review.rs",
        "exact_close_rule",
        "superseded_review/exact_close_rule.rs",
        "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
    ),
    (
        "crates/cockpit-protocol/src/superseded_review.rs",
        "superseded_review_identity_rule",
        "superseded_review_identity_rule.rs",
        "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation.rs",
        "rule",
        "evidence_observation_rule.rs",
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_cases.rs",
        "acceptance_case_rule",
        "acceptance_case_rule.rs",
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
    ),
];

pub(super) fn explicit_child(parent: &str, item: &ItemMod) -> Option<(&'static str, &'static str)> {
    if item.content.is_some() {
        return None;
    }
    let mut path = None;
    let mut test = false;
    for attr in &item.attrs {
        if attr.path().is_ident("path") && path.is_none() {
            let Meta::NameValue(meta) = &attr.meta else {
                return None;
            };
            let Expr::Lit(expr) = &meta.value else {
                return None;
            };
            let Lit::Str(literal) = &expr.lit else {
                return None;
            };
            path = Some(literal.value());
        } else if attr.path().is_ident("cfg")
            && !test
            && attr
                .parse_args::<syn::Ident>()
                .is_ok_and(|name| name == "test")
        {
            test = true;
        } else {
            return None;
        }
    }
    let path = path?;
    if parent == STORE {
        SAME_DIRECTORY_STORE_CHILDREN
            .iter()
            .find_map(|&(name, exact, file, needs_test)| {
                (item.ident == name && path == exact && test == needs_test).then_some((file, name))
            })
    } else {
        OTHER_CHILDREN
            .iter()
            .find_map(|&(source, name, exact, file)| {
                (!test && parent == source && item.ident == name && path == exact)
                    .then_some((file, name))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_rule_readback_macro_requires_exact_scope_and_tokens() {
        let relative = "crates/cockpit-core/src/governance/object_execution/rule.rs";
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scope = [
            "governance".into(),
            "object_execution".into(),
            "rule".into(),
        ];
        let source = fs::read_to_string(repo.join(relative)).unwrap();
        let parse = |text: &str| {
            syn::parse_file(text)
                .unwrap()
                .items
                .into_iter()
                .find_map(|item| match item {
                    syn::Item::Macro(item)
                        if item
                            .ident
                            .as_ref()
                            .is_some_and(|name| name == "project_rule_readback") =>
                    {
                        Some(item)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let exact = parse(&source);
        assert!(
            reviewed_macro(relative, &scope, &exact),
            "audited macro enrollment requires canonical digest {}",
            canonical_macro_digest(&exact)
        );
        let substituted = source.replace("$host && $digest && $effect", "$host && $effect");
        assert_ne!(source, substituted);
        assert!(!reviewed_macro(relative, &scope, &parse(&substituted)));
        assert!(!reviewed_macro(relative, &scope[..2], &exact));
    }

    #[test]
    fn dependency_witness_walk_has_exact_physical_and_nested_source_scopes() {
        let relative =
            "crates/cockpit-repository/src/collaboration/dependency_witness_walk_rule.rs";
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = fs::read_to_string(repo.join(relative)).unwrap();
        let scopes = [
            vec![
                "collaboration".into(),
                "dependency_cycle".into(),
                "witness_walk_rule".into(),
            ],
            vec![
                "collaboration".into(),
                "dependency_witness_walk_rule".into(),
            ],
        ];
        let items = syn::parse_file(&source).unwrap().items;
        let mut seen = 0;
        for item in items {
            if let syn::Item::Macro(item) = item {
                assert!(
                    scopes
                        .iter()
                        .all(|scope| reviewed_macro(relative, scope, &item))
                );
                assert!(!reviewed_macro(relative, &["collaboration".into()], &item));
                let mut changed = item;
                changed.mac.tokens = "($x:expr) => { $x }".parse().unwrap();
                assert!(
                    scopes
                        .iter()
                        .all(|scope| !reviewed_macro(relative, scope, &changed))
                );
                seen += 1;
            }
        }
        assert_eq!(seen, 3);
    }

    #[test]
    fn dependency_cycle_consumer_macro_requires_exact_scope_and_tokens() {
        let relative = "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs";
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scope = [
            "collaboration".into(),
            "dependency_cycle".into(),
            "rule".into(),
        ];
        let source = fs::read_to_string(repo.join(relative)).unwrap();
        let parse = |text: &str| {
            syn::parse_file(text)
                .unwrap()
                .items
                .into_iter()
                .find_map(|item| match item {
                    syn::Item::Macro(item)
                        if item
                            .ident
                            .as_ref()
                            .is_some_and(|name| name == "dependency_cycle_reaches_consumer") =>
                    {
                        Some(item)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let exact = parse(&source);
        assert!(
            reviewed_macro(relative, &scope, &exact),
            "audited macro enrollment requires canonical digest {}",
            canonical_macro_digest(&exact)
        );
        let substituted = source.replacen("None => false", "None => true", 1);
        assert_ne!(source, substituted);
        assert!(!reviewed_macro(relative, &scope, &parse(&substituted)));
        let directory_scope = ["collaboration".into(), "dependency_cycle_rule".into()];
        assert!(reviewed_macro(relative, &directory_scope, &exact));
        assert!(!reviewed_macro(
            relative,
            &directory_scope,
            &parse(&substituted)
        ));
        assert!(!reviewed_macro(relative, &scope[..2], &exact));
    }

    #[test]
    fn registration_name_macro_has_only_its_reviewed_source_and_tokens() {
        let relative = "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs";
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scope = [
            "collaboration".into(),
            "composition_supervision".into(),
            "supervisor_registration_name_rule".into(),
        ];
        let source = fs::read_to_string(repo.join(relative)).unwrap();
        let registered = |text: &str| {
            let parsed = syn::parse_file(text).unwrap();
            let syn::Item::Macro(item) = &parsed.items[0] else {
                panic!("fixture is not an item macro");
            };
            (
                reviewed_macro(relative, &scope, item),
                canonical_macro_digest(item),
            )
        };
        let (allowed, digest) = registered(&source);
        assert!(
            allowed,
            "audited macro enrollment requires canonical digest {digest}"
        );
        let altered = source.replace("b'-'", "b'_'");
        assert_ne!(altered, source);
        assert!(
            !registered(&altered).0,
            "altered macro must not gain the registration"
        );
    }
    #[test]
    fn typed_reviewed_macros_reject_equality_or_scope_weakening() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (path, module, name, before, after) in [
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
                "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
                "acceptance_case_has_scope",
                "! matches !",
                "matches !",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
                "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
                "configured_publication_case",
                "Effect :: Publish",
                "Effect :: Write",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
                "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
                "configured_publication_identity",
                "configured_publication_destination",
                "configured_publication_target",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
                "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
                "accepted_case_count",
                "$ count + 1",
                "$ count + 2",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
                "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
                "required_case_inputs",
                "CaseOutcome :: Denied",
                "CaseOutcome :: ReviewRequired",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
                "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
                "required_acceptance_scenarios",
                "CaseScenario :: MissingAuthority",
                "CaseScenario :: ExactSelector",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
                "governance::project_rule_draft::candidate_certificate::acceptance_case_rule",
                "duplicate_acceptance_case",
                "is_some",
                "is_none",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/configured_publication_selector_rule.rs",
                "governance::project_rule_draft::configured_publication_selector_rule",
                "configured_publication_target",
                "repository-revision",
                "repository-branch",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/configured_publication_selector_rule.rs",
                "governance::project_rule_draft::configured_publication_selector_rule",
                "configured_publication_destination",
                "configured-branch",
                "other-branch",
            ),
            (
                "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
                "collaboration::dependency_cycle_rule",
                "dependency_component_blocks",
                "$ members > 1",
                "$ members >= 1",
            ),
            (
                "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
                "collaboration::dependency_cycle_rule",
                "dependency_cycle_reaches_consumer",
                "None => false",
                "None => true",
            ),
            (
                "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
                "collaboration::dependency_cycle::rule",
                "dependency_component_blocks",
                "$ members > 1",
                "$ members >= 1",
            ),
            (
                "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
                "collaboration::dependency_cycle::rule",
                "dependency_cycle_reaches_consumer",
                "None => false",
                "None => true",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/rule.rs",
                "governance::object_execution::rule",
                "typed_project_rule_readback",
                "can_enable_project_rules",
                "is_current",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/rule.rs",
                "governance::object_execution::rule",
                "typed_project_rule_readback",
                "$ configured == Some (digest)",
                "$ configured != Some (digest)",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/rule.rs",
                "governance::object_execution::rule",
                "object_execution_early_typed",
                "is_some",
                "is_none",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/rule.rs",
                "governance::object_execution::rule",
                "object_execution_authority_decision",
                "project_restriction ($ host , current , $ effect , project_rules)",
                "Ok (None)",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/scope_rule.rs",
                "governance::object_execution::scope_rule",
                "registered_scope_typed",
                "ProjectRuleRestriction :: Deny) => Some (true)",
                "ProjectRuleRestriction :: Deny) => Some (false)",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
                "governance::object_execution::selector_lookup_rule",
                "exact_project_selector_matches",
                "selector . target () == expected . target ()",
                "selector . target () == selector . target ()",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
                "governance::object_execution::selector_lookup_rule",
                "exact_project_selector_matches",
                "selector . destination () == expected . destination ()",
                "selector . destination () == selector . destination ()",
            ),
            (
                "crates/cockpit-core/src/governance/object_execution/selector_lookup_rule.rs",
                "governance::object_execution::selector_lookup_rule",
                "exact_project_rule_match",
                "Some (rule . restriction ())",
                "None",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
                "governance::project_rule_draft::candidate_certificate_rule",
                "checked_rule_selection",
                "RuleFloor :: Deny , RuleFloor :: Deny",
                "RuleFloor :: Deny , RuleFloor :: Allow",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
                "governance::project_rule_draft::candidate_certificate_rule",
                "checked_product_authority_matches",
                "epoch != 0",
                "epoch == 0",
            ),
            (
                "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs",
                "governance::project_rule_draft::candidate_certificate_rule",
                "checked_selector_observation",
                "exact_project_selector_matches ! (actual , expected)",
                "true",
            ),
            (
                "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
                "version_consistency::candidate_version_rule",
                "candidate_manifest_version",
                "! ($ equal) (version , $ empty)",
                "($ equal) (version , $ empty)",
            ),
            (
                "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
                "version_consistency::candidate_version_rule",
                "candidate_lock_package_stale",
                "b'-'",
                "b'_'",
            ),
            (
                "crates/cockpit-release/src/version_consistency/candidate_version_rule.rs",
                "version_consistency::candidate_version_rule",
                "candidate_lock_package_stale",
                "! ($ equal) ($ version , $ wanted)",
                "($ equal) ($ version , $ wanted)",
            ),
            (
                "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
                "superseded_review::exact_close_rule",
                "review_head_matches",
                "None => false",
                "None => true",
            ),
            (
                "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
                "superseded_review::exact_close_rule",
                "review_target_matches",
                "observed . url",
                "observed . project",
            ),
            (
                "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
                "superseded_review::exact_close_rule",
                "review_rechecked_open_head_matches",
                "ReviewState :: Open",
                "ReviewState :: Merged",
            ),
            (
                "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
                "superseded_review::exact_close_rule",
                "review_close_permit_after_claim",
                "expected_head : $ approved_head",
                "expected_head : \"\"",
            ),
            (
                "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
                "superseded_review::exact_close_rule",
                "exact_review_close_admission",
                "is_some",
                "is_none",
            ),
            (
                "crates/cockpit-agent/src/superseded_review/exact_close_rule.rs",
                "superseded_review::exact_close_rule",
                "review_head_width",
                "40 | 64",
                "40 | 63",
            ),
            (
                "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
                "superseded_review::superseded_review_identity_rule",
                "hosted_review_ascii_fold",
                "b'A'",
                "b'B'",
            ),
            (
                "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
                "superseded_review::superseded_review_identity_rule",
                "hosted_review_ascii_fold",
                "32u8",
                "31u8",
            ),
            (
                "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
                "superseded_review::superseded_review_identity_rule",
                "hosted_review_same_project",
                "&& $ ascii_equal",
                "&& $ exact_equal",
            ),
            (
                "crates/cockpit-protocol/src/superseded_review_identity_rule.rs",
                "superseded_review::superseded_review_identity_rule",
                "hosted_review_same_project",
                "&& $ exact_equal",
                "&& $ ascii_equal",
            ),
            (
                "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
                "governance::git_effect_authority::rule",
                "configured_publication_floor",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
                "governance::git_effect_authority::rule",
                "exact_git_effect_scope",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-core/src/governance/git_effect_authority/rule.rs",
                "governance::git_effect_authority::rule",
                "git_effect_reviewed_verdict",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
                "governance::governance_assurance::rule",
                "effect_protection",
                "Unsupported",
                "Enforced",
            ),
            (
                "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
                "governance::governance_assurance::rule",
                "host_assurance",
                "Unsupported",
                "Enforced",
            ),
            (
                "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
                "governance::governance_assurance::rule",
                "host_project_rules_enabled",
                "false",
                "true",
            ),
            (
                "crates/cockpit-core/src/governance/protected_host_write/rule.rs",
                "governance::protected_host_write::rule",
                "protected_host_write_exact_inputs",
                "!=",
                "==",
            ),
            (
                "crates/cockpit-repository/src/collaboration/composition_registered_scope/rule.rs",
                "collaboration::composition_registered_scope::rule",
                "registered_composition_scope_is_current",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/coordination_acknowledge_rule.rs",
                "coordination_store::coordination_acknowledge_rule",
                "may_acknowledge_current_request",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/coordination_recovery_binding_rule.rs",
                "coordination_store::coordination_recovery_binding_rule",
                "exact_impact_recovery_binding",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/coordination_registration_route_rule.rs",
                "coordination_store::coordination_registration_route_rule",
                "registration_update_route",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
                "coordination_store::logical_resource_retirement::commit_rule",
                "logical_retirement_commit_route",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
                "coordination_store::logical_retirement_commit_rule",
                "logical_retirement_commit_route",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/managed_git_effect/boundary_rule.rs",
                "governance::managed_git_effect::boundary_rule",
                "exact_external_receipt",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
                "governance::rule_publication::rule",
                "exact_rule_runtime_record",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs",
                "governance::runtime::declared_rule_review::prepared_subject::prepared_rule",
                "same_configured_review_gate",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs",
                "governance::runtime::declared_rule_review::prepared_subject::prepared_rule",
                "same_prepared_subject",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
                "governance::runtime::ordinary_git::commit_rule",
                "confirmed_rule_push",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
                "governance::runtime::ordinary_git::commit_rule",
                "exact_reviewed_git_commit",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
                "governance::runtime::ordinary_git::commit_rule",
                "same_reviewed_remote_base",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/runtime/ordinary_git/readback_rule.rs",
                "governance::runtime::ordinary_git::readback_rule",
                "managed_rule_confirmed_readback",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/governance/runtime/qualified_local/ordinary_scope_rule.rs",
                "governance::runtime::qualified_local::ordinary_scope_rule",
                "ordinary_submission_scope",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/outcome_publication_binding_rule.rs",
                "coordination_store::outcome_publication_binding_rule",
                "outcome_provider_binding",
                "==",
                "!=",
            ),
            (
                "crates/cockpit-repository/src/repository_facade/repository_attachment/hosted_attachment_rule.rs",
                "repository_facade::repository_attachment::hosted_attachment_rule",
                "hosted_attachment_matches",
                "==",
                "!=",
            ),
        ] {
            let source = fs::read_to_string(repo.join(path)).unwrap();
            let parsed = syn::parse_file(&source).unwrap();
            let mut item = parsed
                .items
                .into_iter()
                .find_map(|item| match item {
                    syn::Item::Macro(item)
                        if item.ident.as_ref().is_some_and(|ident| ident == name) =>
                    {
                        Some(item)
                    }
                    _ => None,
                })
                .expect("exact reviewed typed macro");
            let scope: Vec<_> = module.split("::").map(str::to_owned).collect();
            assert!(reviewed_macro(path, &scope, &item), "{path}::{name}");
            assert!(!reviewed_macro(path, &scope[..scope.len() - 1], &item));
            let tokens = item.mac.tokens.to_string();
            let changed = tokens.replacen(before, after, 1);
            assert_ne!(tokens, changed, "mutation must change {name}");
            item.mac.tokens = changed.parse().unwrap();
            assert!(
                !reviewed_macro(path, &scope, &item),
                "mutation accepted: {name}"
            );
        }
    }

    #[test]
    fn project_rule_selector_macro_requires_exact_destination_effects() {
        let relative = "crates/cockpit-core/src/governance/project_rule_draft/selector_rule.rs";
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = fs::read_to_string(repo.join(relative)).unwrap();
        let scope = [
            "governance".into(),
            "project_rule_draft".into(),
            "selector_rule".into(),
        ];
        let parsed = syn::parse_file(&source).unwrap();
        let syn::Item::Macro(item) = &parsed.items[0] else {
            panic!("expected reviewed selector rule");
        };
        assert_eq!(
            canonical_macro_digest(item),
            "40a697999034c451db02096085b18b6b4d205699c820f474db9152c425c95d97"
        );
        assert!(reviewed_macro(relative, &scope, item));
        assert!(!reviewed_macro(relative, &scope[..2], item));
        let altered = source.replacen(
            "ProjectRuleEffect::Export",
            "ProjectRuleEffect::ReadProtected",
            1,
        );
        assert_ne!(altered, source);
        let parsed = syn::parse_file(&altered).unwrap();
        let syn::Item::Macro(item) = &parsed.items[0] else {
            panic!("expected altered selector rule");
        };
        assert!(!reviewed_macro(relative, &scope, item));
    }

    #[test]
    fn composition_generation_macro_only_allows_the_reviewed_exact_facts() {
        let relative =
            "crates/cockpit-repository/src/collaboration/composition_registered_scope/rule.rs";
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = fs::read_to_string(repo.join(relative)).unwrap();
        let scope = [
            "collaboration".into(),
            "composition_registered_scope".into(),
            "rule".into(),
        ];
        let allowed = |text: &str, module: &[String]| {
            let parsed = syn::parse_file(text).unwrap();
            let syn::Item::Macro(item) = &parsed.items[0] else {
                panic!("expected production rule");
            };
            assert_eq!(
                canonical_macro_digest(item),
                "dac99ea9c19dbde0e91134aca445867bbf2f7bdd93ead35e900878cb04d7632a"
            );
            reviewed_macro(relative, module, item)
        };
        assert!(allowed(&source, &scope));
        assert!(!allowed(&source, &scope[..2]));
        for altered in [
            source.replacen("recorded == observed", "true", 1),
            source.replacen("_ => false", "_ => true", 1),
        ] {
            assert_ne!(altered, source);
            let parsed = syn::parse_file(&altered).unwrap();
            let syn::Item::Macro(item) = &parsed.items[0] else {
                panic!("expected altered rule");
            };
            assert!(!reviewed_macro(relative, &scope, item));
        }
        let target =
            "crates/cockpit-repository/src/collaboration/composition_target_observation/rule.rs";
        let target_scope = [
            "collaboration".into(),
            "composition_target_observation".into(),
            "rule".into(),
        ];
        let target_source = fs::read_to_string(repo.join(target)).unwrap();
        let parsed = syn::parse_file(&target_source).unwrap();
        let syn::Item::Macro(item) = &parsed.items[0] else {
            panic!("expected production target rule");
        };
        assert_eq!(
            canonical_macro_digest(item),
            "ca6f24f8a74debf17d69a41161e9e855a7900281b6fec3cfd745bce265d24901"
        );
        assert!(reviewed_macro(target, &target_scope, item));
        assert!(!reviewed_macro(target, &target_scope[..2], item));
        for altered in [
            target_source.replacen("actual == $expected", "true", 1),
            target_source.replacen("Err(_) => false", "Err(_) => true", 1),
        ] {
            assert_ne!(altered, target_source);
            let parsed = syn::parse_file(&altered).unwrap();
            let syn::Item::Macro(item) = &parsed.items[0] else {
                panic!("expected altered target rule");
            };
            assert!(!reviewed_macro(target, &target_scope, item));
        }
    }
}

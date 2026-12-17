use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
use syn::{Expr, ItemMacro, ItemMod, Lit, MacroDelimiter, Meta};

const REVIEWED_MACROS: &[(&str, &str, &str, &str)] = &[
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
        "5df3ad03757acb1a1cc1cf21f0f29289996f694b92e92c3622c0eefe0f7a4e5c",
    ),
    (
        "crates/cockpit-repository/src/collaboration/coordination_resume_rule.rs",
        "collaboration::coordination_resume_rule",
        "selected_for_resume",
        "a6e479bf9862ebf088c4035a95c285b9ef59c9b42916747b3c57cfebc82d7ac0",
    ),
    (
        "crates/cockpit-repository/src/collaboration/coordination_tracking_rule.rs",
        "collaboration::coordination_tracking_rule",
        "may_track_bound_composition",
        "45fbfb6db17563d394cca2e7a08ee4db3128fda22682f38df3350586e204bc1c",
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
        "1db60bdb51111f5b20b2ac53e2dc4ec5e6f7d8c981ddb4577ed6cb3168be4646",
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
        "1db60bdb51111f5b20b2ac53e2dc4ec5e6f7d8c981ddb4577ed6cb3168be4646",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle_rule",
        "dependency_cycle_reaches_consumer",
        "4a9c2dc6c32ba76ece9a2884b1187a9f42c7b73fd8cfb519af556d4708a677a2",
    ),
    (
        "crates/cockpit-repository/src/collaboration/dependency_cycle_rule.rs",
        "collaboration::dependency_cycle::rule",
        "dependency_cycle_reaches_consumer",
        "4a9c2dc6c32ba76ece9a2884b1187a9f42c7b73fd8cfb519af556d4708a677a2",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_registered_scope/rule.rs",
        "collaboration::composition_registered_scope::rule",
        "registered_composition_scope_is_current",
        "e702746acd81cf621ded61aee72011ac9083db21e51bbee9abbbf2b69c611b99",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_registered_scope/rule.rs",
        "collaboration::composition_registered_scope::rule",
        "composition_admission_snapshot_is_current",
        "6e9db83d7629b00d9cd868952ad1ed3dc3040980316270aa805e61600e832a27",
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
        "crates/cockpit-repository/src/coordination_store/logical_retirement_commit_rule.rs",
        "coordination_store::logical_retirement_commit_rule",
        "logical_retirement_commit_route",
        "e06fd23670d8a4fdace284c7d2b217dce8fa693426e57bf7940f147e4bab59bc",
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
        "e06fd23670d8a4fdace284c7d2b217dce8fa693426e57bf7940f147e4bab59bc",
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
        "455356501e5adc5c5c896ec622af8de7c8cd46a0e732aad412b3d66045437024",
    ),
    (
        "crates/cockpit-repository/src/coordination_impact_binding_rule.rs",
        "coordination_store::coordination_impact_binding_rule",
        "may_record_bound_impact",
        "9f8af2f8e26b6ba293a94b6f3ad5e41b2870a14a091e84d426029d623873ff10",
    ),
    (
        "crates/cockpit-repository/src/outcome_publication_binding_rule.rs",
        "coordination_store::outcome_publication_binding_rule",
        "outcome_provider_binding",
        "808bec1431db9e5929c47ab1fd40a413c6f437c4e2ec42f57bc643f635fef23a",
    ),
    (
        "crates/cockpit-repository/src/coordination_registration_route_rule.rs",
        "coordination_store::coordination_registration_route_rule",
        "registration_update_route",
        "305f758c56bc5e45c1d4f9535910bef166c12d4af05d461ca4341fd39f80bce9",
    ),
    (
        "crates/cockpit-repository/src/coordination_recovery_binding_rule.rs",
        "coordination_store::coordination_recovery_binding_rule",
        "exact_impact_recovery_binding",
        "49d55595884593cfef70e02fa7f5b51b7668af22a736511aca3af9609bf6221a",
    ),
    (
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        "coordination_store::environment_drift_record_rule",
        "environment_drift_history_matches",
        "5f5862c8359d8c5d0abe7692caf08584f75ed6f1cb9f62d96b41d95039806849",
    ),
    (
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        "coordination_store::environment_drift_record_rule",
        "environment_drift_record_route",
        "97d12e58e92195c138b53cd9800aec93e99bce6bbd888c721a64872db58494ca",
    ),
    (
        "crates/cockpit-repository/src/environment_drift_record_rule.rs",
        "coordination_store::environment_drift_record_rule",
        "environment_drift_scope_allows_record",
        "d167c6f25b2e4b0c2c5f79f4b9952e2019de99f5dace55d2fb32095a4f21cd61",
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
        "f5c168787e255db50716c0103e0f0e540f678d7ee549e487e0b6ecf1cfc65d12",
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
        "has_exact_destination_shape",
        "60a0cd9bb41028f43043fb96ebeeda5b240562e5d18862a2fe68ce07802857ab",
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
        "230ebf94860a3211fdbb66c77694f03393edffb289e474dfdb25c3002668a1ca",
    ),
    (
        "crates/cockpit-repository/src/repository_facade/repository_attachment/hosted_attachment_rule.rs",
        "repository_facade::repository_attachment::hosted_attachment_rule",
        "hosted_attachment_matches",
        "74e136be1818d134b3e399eef602d3197fb60ee5bb5aee0e450bcd4b9a05bfc5",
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
        "0d0e38ff0554c4da97f89a62fc6f531fa65b2821d1c17c7cfc38318459ea9c26",
    ),
    (
        "crates/cockpit-repository/src/governance/rule_publication/rule.rs",
        "governance::rule_publication::rule",
        "exact_rule_runtime_record",
        "c08b5d684f385b098ffbbbd2aeea4a60efa71655789845b5340281bc1a125658",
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
        "e5607f577a7fd7c6f0160c45f98c1bc15fcf1c614b525e7512170280570dc5c4",
    ),
    (
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate/acceptance_case_rule.rs",
        "governance::project_rule_draft::candidate_certificate::acceptance_cases::acceptance_case_rule",
        "configured_publication_case",
        "e5607f577a7fd7c6f0160c45f98c1bc15fcf1c614b525e7512170280570dc5c4",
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
        "b4c58c50b80c611e422e54b7730a4fc4f6c8eade0bfd3fde2e10d7c9854ed9e0",
    ),
    (
        "crates/cockpit-repository/src/collaboration/composition_target_observation/rule.rs",
        "collaboration::composition_target_observation::rule",
        "target_allows_start",
        "0f9abc3c8d538798a1daa96255421dcf8391e3676a8f79f64c207e52fa615f5b",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs",
        "governance::runtime::declared_rule_review::prepared_subject::prepared_rule",
        "same_configured_review_gate",
        "0eea7ec95064aad45aa255fd9bb93ae8d58046a36b4ea9e01b61b00d02581546",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/declared_rule_review/prepared_subject/prepared_rule.rs",
        "governance::runtime::declared_rule_review::prepared_subject::prepared_rule",
        "same_prepared_subject",
        "8673f9e78599a10d3549b2b4a827076de9ee6b6b6d29e4e6085292d328792402",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/declared_rule_review/selection_rule.rs",
        "governance::runtime::declared_rule_review::selection_rule",
        "prepare_project_rule_review",
        "e39b158525d4457916fe19b32a76bad0601f8bee4158ca11326cdde27744bccd",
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
        "d0c6a608c54c533625ac8a6bb544f9402d551577bb97cef2453f50b253b25f2a",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation_rule",
        "observe_evidence_record",
        "7159a0d5c8f7455572a9d5689893b327f8dc8729aa415fd523cef027e8bdaec5",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/evidence_observation_rule.rs",
        "governance::runtime::evidence_observation::rule",
        "observe_evidence_record",
        "7159a0d5c8f7455572a9d5689893b327f8dc8729aa415fd523cef027e8bdaec5",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "confirmed_rule_push",
        "ee980087a60fe9673810c916d5808a50a523ffcaf24dea0219361f7931c54f00",
    ),
    (
        "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
        "governance::runtime::ordinary_git::commit_rule",
        "exact_reviewed_git_commit",
        "493f9ea4cb296325497e6f9defedcaa8c3a95a9e45ce3941d92ca6bc413677e4",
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
        "a448d8896b04bfac3e82a9af13c9b6a3d15dbdf79cadf4fe613f5cad69abfbf5",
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
        "048a82360fd7db6a859432ab46ef77dca787412158d4b0cfd5b39c419b8801b8",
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
        "ea483d1ef3947c3aa76dde1da59c61f1b82b676e9bc68ba8f3a3e644bf42bac7",
    ),
];

fn canonical_macro_digest(item: &ItemMacro) -> String {
    fn value(hash: &mut Sha256, kind: u8, value: &str) {
        hash.update([kind]);
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }

    fn add_tokens(hash: &mut Sha256, tokens: TokenStream) {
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
                    add_tokens(hash, group.stream());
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

    let mut hash = Sha256::new();
    hash.update([match &item.mac.delimiter {
        MacroDelimiter::Paren(_) => 0,
        MacroDelimiter::Brace(_) => 1,
        MacroDelimiter::Bracket(_) => 2,
    }]);
    add_tokens(&mut hash, item.mac.tokens.clone());
    format!("{:x}", hash.finalize())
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
        let substituted = source.replace(
            "$is_consumed_edge && $provider_reaches_cycle",
            "$is_consumed_edge || $provider_reaches_cycle",
        );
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
                "e702746acd81cf621ded61aee72011ac9083db21e51bbee9abbbf2b69c611b99"
            );
            reviewed_macro(relative, module, item)
        };
        assert!(allowed(&source, &scope));
        assert!(!allowed(&source, &scope[..2]));
        let altered = source.replacen("$recorded && $observed", "$recorded || $observed", 1);
        let parsed = syn::parse_file(&altered).unwrap();
        let syn::Item::Macro(item) = &parsed.items[0] else {
            panic!("expected altered rule");
        };
        assert!(!reviewed_macro(relative, &scope, item));

        use super::super::{COLLABORATION_APPLICATION, COORDINATION_STORAGE, check_source_at};
        for (path, boundary, module, tokens) in [
            (
                relative,
                COLLABORATION_APPLICATION,
                &["collaboration", "composition_registered_scope", "rule"][..],
                "&& $same_snapshot",
            ),
            (
                "crates/cockpit-repository/src/environment_drift_record_rule.rs",
                COORDINATION_STORAGE,
                &["coordination_store", "environment_drift_record_rule"][..],
                "|| $observed_matches_current",
            ),
        ] {
            let checked = fs::read_to_string(repo.join(path)).unwrap();
            let validate = |source: &str, scope: &[&str], relative: &str| {
                check_source_at(source, boundary, scope, Some(relative))
            };
            assert!(validate(&checked, module, path).is_ok(), "{path}");
            let changed = checked.replacen(tokens, "&& false", 1);
            let nested = checked.replacen(tokens, "&& include!(outside_path)", 1);
            for mutant in [&changed, &nested] {
                assert_ne!(*mutant, checked);
                assert!(
                    validate(mutant, module, path)
                        .unwrap_err()
                        .contains("generated module source")
                );
            }
            assert!(validate(&checked, &module[..1], path).is_err());
            assert!(validate(&checked, module, "foreign.rs").is_err());
        }
    }
}

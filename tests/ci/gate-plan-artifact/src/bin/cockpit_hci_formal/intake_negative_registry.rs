const COMPOSITION_RUNTIME_TERMINAL_NEGATIVE: ProofRegistration = ProofRegistration {
    path: COMPOSITION_TERMINAL.path,
    positive: "composition_terminal_observation::runtime_record_preserves_exact_terminal_observations",
    negative: "composition_terminal_observation::observed_start_without_terminal_status_cannot_be_conclusive",
    assertion: "assert(!unresolved)",
};
const FULL_BUDGET_RESERVATION_BALANCE_NEGATIVE: ProofRegistration = ProofRegistration {
    path: FULL_BUDGET_ADMISSION.path,
    positive: "full_budget_admission::scheduler_reservation_balance_preserves_budget",
    negative: "full_budget_admission::admitted_weight_cannot_exceed_total_resource_budget",
    assertion: "assert(answer.1 || answer.3 > 3)",
};
use super::*;

pub(in super::super) const ADDITIONAL_NEGATIVES: &[(&str, &str, &ProofRegistration)] = &[
    (
        "cockpit_verus_negative_ordinary_draft_digit",
        "negativeOrdinaryDraftDigit",
        &ProofRegistration {
            path: ORDINARY_CLEANUP_APPLY_BINDING.path,
            positive: "ordinary_cleanup_apply_binding::only_exact_unpublished_names_can_be_skipped",
            negative: "ordinary_cleanup_apply_binding::a_later_nondigit_can_hide_a_receipt",
            assertion: "assert(hidden)",
        },
    ),
    (
        "cockpit_verus_negative_archived_result_field",
        "negativeArchivedResultField",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/archived_derivative.rs",
            positive: "archived_derivative::typed_archive_derivative_requires_exact_ordered_observation_and_count",
            negative: "archived_derivative::a_changed_result_field_can_publish",
            assertion: "assert(publish)",
        },
    ),
    (
        "cockpit_verus_negative_archived_execution_order",
        "negativeArchivedExecutionOrder",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/archived_derivative.rs",
            positive: "archived_derivative::typed_archive_derivative_requires_exact_ordered_observation_and_count",
            negative: "archived_derivative::reordered_executions_can_publish",
            assertion: "assert(publish)",
        },
    ),
    (
        "cockpit_verus_negative_archived_result_missing",
        "negativeArchivedResultMissing",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/archived_derivative.rs",
            positive: "archived_derivative::typed_archive_derivative_requires_exact_ordered_observation_and_count",
            negative: "archived_derivative::a_missing_result_row_can_publish",
            assertion: "assert(publish)",
        },
    ),
    (
        "cockpit_verus_negative_evidence_component_control",
        "negativeEvidenceComponentControl",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/evidence_observation.rs",
            positive: "evidence_observation::admitted_component_has_only_permitted_characters",
            negative: "evidence_observation::an_interior_control_character_can_be_admitted",
            assertion: "assert(component_safe(Component { value: changed }))",
        },
    ),
    (
        "cockpit_verus_negative_environment_complete_history",
        "negativeEnvironmentCompleteHistory",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/environment_drift_record.rs",
            positive: "environment_drift_record::complete_history_fold_selects_the_last_highest_sequence",
            negative: "environment_drift_record::a_later_lower_sequence_can_be_selected",
            assertion: "assert(latest_history(history) == Some(history[2]))",
        },
    ),
    (
        "cockpit_verus_negative_parallel_later_reason",
        "negativeParallelLaterReason",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/parallel_scope_observation.rs",
            positive: "parallel_scope_observation::every_observed_reason_is_checked_against_the_native_vocabulary",
            negative: "parallel_scope_observation::a_later_unproved_reason_can_be_ignored",
            assertion: "assert(every_reason_admitted(reasons))",
        },
    ),
    (
        "cockpit_verus_negative_native_advisory_head",
        "negativeNativeAdvisoryHead",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_active_advisory.rs",
            positive: "hosted_active_advisory::exact_advisory_identity_and_availability",
            negative: "hosted_active_advisory::native_notice_can_use_a_stale_head",
            assertion: "assert(notice == Some(8u8))",
        },
    ),
    (
        "cockpit_verus_negative_complete_case_list_refused",
        "negativeCompleteCaseListRefused",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/project_rule_acceptance_cases.rs",
            positive: "project_rule_acceptance_cases::complete_declared_case_list_matches_receipt",
            negative: "project_rule_acceptance_cases::a_complete_case_list_can_be_refused",
            assertion: "assert(receipt.is_none())",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_repository_id",
        "negativeTestFindingPlanIdentityRepositoryId",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::repository_id_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_repository_id()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_work_item_id",
        "negativeTestFindingPlanIdentityWorkItemId",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::work_item_id_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_work_item_id()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_contract_digest",
        "negativeTestFindingPlanIdentityContractDigest",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::contract_digest_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_contract_digest()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_base_revision",
        "negativeTestFindingPlanIdentityBaseRevision",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::base_revision_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_base_revision()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_candidate_head",
        "negativeTestFindingPlanIdentityCandidateHead",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::candidate_head_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_candidate_head()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_source_digest",
        "negativeTestFindingPlanIdentitySourceDigest",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::source_digest_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_source_digest()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_diff_digest",
        "negativeTestFindingPlanIdentityDiffDigest",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::diff_digest_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_diff_digest()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_scanner_digest",
        "negativeTestFindingPlanIdentityScannerDigest",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::scanner_digest_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_scanner_digest()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_findings",
        "negativeTestFindingPlanIdentityFindings",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::findings_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_findings()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_ineligible_paths",
        "negativeTestFindingPlanIdentityIneligiblePaths",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::ineligible_paths_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_ineligible_paths()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_finding_length",
        "negativeTestFindingPlanIdentityFindingLength",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::finding_length_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_finding_length()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_finding_path",
        "negativeTestFindingPlanIdentityFindingPath",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::finding_path_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_finding_path()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_finding_code",
        "negativeTestFindingPlanIdentityFindingCode",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::finding_code_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_finding_code()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_finding_digest",
        "negativeTestFindingPlanIdentityFindingDigest",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::finding_digest_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_finding_digest()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_ineligible_length",
        "negativeTestFindingPlanIdentityIneligibleLength",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::ineligible_length_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_ineligible_length()))",
        },
    ),
    (
        "cockpit_verus_negative_test_finding_plan_identity_ineligible_content",
        "negativeTestFindingPlanIdentityIneligibleContent",
        &ProofRegistration {
            path: test_finding_plan_identity_proof::TEST_FINDING_PLAN_IDENTITY.path,
            positive: "test_finding_plan_identity::plan_field_equality_iff_structural_identity",
            negative: "test_finding_plan_identity::ineligible_content_substitution_cannot_equal",
            assertion: "assert(exact_plan(base(),changed_ineligible_content()))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_empty_evidence",
        "negativeIntentRawEmptyEvidence",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_empty_evidence",
            assertion: "assert(matches!(result,IntentAlignmentControl::StructurallyComplete))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_nonstring_evidence",
        "negativeIntentRawNonstringEvidence",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_nonstring_evidence",
            assertion: "assert(matches!(result,IntentAlignmentControl::StructurallyComplete))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_unicode_blank_evidence",
        "negativeIntentRawUnicodeBlankEvidence",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_unicode_blank_evidence",
            assertion: "assert(matches!(result,IntentAlignmentControl::StructurallyComplete))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_missing_reason",
        "negativeIntentRawMissingReason",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_missing_reason",
            assertion: "assert(matches!(result,IntentAlignmentControl::StructurallyComplete))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_unicode_blank_reason",
        "negativeIntentRawUnicodeBlankReason",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_unicode_blank_reason",
            assertion: "assert(matches!(result,IntentAlignmentControl::StructurallyComplete))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_valid_resolved",
        "negativeIntentRawValidResolved",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_valid_resolved",
            assertion: "assert(matches!(result,IntentAlignmentControl::MissingEvidence))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_valid_unresolved",
        "negativeIntentRawValidUnresolved",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_valid_unresolved",
            assertion: "assert(matches!(result,IntentAlignmentControl::MissingReason))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_unknown_no_data",
        "negativeIntentRawUnknownNoData",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_unknown_no_data",
            assertion: "assert(matches!(result,IntentAlignmentControl::MissingReason))",
        },
    ),
    (
        "cockpit_verus_negative_intent_raw_zero_width_space_is_nonblank",
        "negativeIntentRawZeroWidthSpaceIsNonblank",
        &ProofRegistration {
            path: intent_alignment_raw_proof::INTENT_ALIGNMENT_RAW.path,
            positive: "intent_alignment_raw_record::actual_intent_alignment_raw_control",
            negative: "intent_alignment_raw_record::intent_raw_counterexample_zero_width_space_is_nonblank",
            assertion: "assert(matches!(result,IntentAlignmentControl::MissingReason))",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_grammar_leading_zero",
        "negativePredecessorGrammarLeadingZero",
        &ProofRegistration {
            path: published_predecessor_version_grammar_proof::PUBLISHED_PREDECESSOR_VERSION_GRAMMAR.path,
            positive: "published_predecessor_version_grammar::version",
            negative: "published_predecessor_version_grammar::multiple_digit_leading_zero_cannot_be_a_version",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_grammar_separator",
        "negativePredecessorGrammarSeparator",
        &ProofRegistration {
            path: published_predecessor_version_grammar_proof::PUBLISHED_PREDECESSOR_VERSION_GRAMMAR.path,
            positive: "published_predecessor_version_grammar::version",
            negative: "published_predecessor_version_grammar::non_dot_separator_cannot_be_a_version",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_grammar_fourth",
        "negativePredecessorGrammarFourth",
        &ProofRegistration {
            path: published_predecessor_version_grammar_proof::PUBLISHED_PREDECESSOR_VERSION_GRAMMAR.path,
            positive: "published_predecessor_version_grammar::version",
            negative: "published_predecessor_version_grammar::fourth_component_cannot_be_a_version",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_grammar_value",
        "negativePredecessorGrammarValue",
        &ProofRegistration {
            path: published_predecessor_version_grammar_proof::PUBLISHED_PREDECESSOR_VERSION_GRAMMAR.path,
            positive: "published_predecessor_version_grammar::version",
            negative: "published_predecessor_version_grammar::canonical_tag_cannot_return_wrong_value",
            assertion: "assert(result==Some([1u64,2,4]))",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_grammar_overflow",
        "negativePredecessorGrammarOverflow",
        &ProofRegistration {
            path: published_predecessor_version_grammar_proof::PUBLISHED_PREDECESSOR_VERSION_GRAMMAR.path,
            positive: "published_predecessor_version_grammar::version",
            negative: "published_predecessor_version_grammar::u64_overflow_component_cannot_be_accepted",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_all_assignment",
        "negativeEnvironmentPrefixAllAssignment",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_rejects_all_assignment",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_empty_args",
        "negativeEnvironmentPrefixEmptyArgs",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_rejects_empty_args",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_not_literal",
        "negativeEnvironmentPrefixNotLiteral",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_rejects_not_literal",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_empty_value",
        "negativeEnvironmentPrefixEmptyValue",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_rejects_empty_value",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_digit_first",
        "negativeEnvironmentPrefixDigitFirst",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_rejects_digit_first",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_non_ascii_name",
        "negativeEnvironmentPrefixNonAsciiName",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_rejects_non_ascii_name",
            assertion: "assert(result.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_ordered_tail",
        "negativeEnvironmentPrefixOrderedTail",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_rejects_ordered_tail",
            assertion: "assert(result == Some(2usize))",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_empty_name",
        "negativeEnvironmentPrefixEmptyName",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_cannot_reject_empty_name",
            assertion: "assert(result.is_none())",
        },
    ),
    (
        "cockpit_verus_negative_env_prefix_second_equal",
        "negativeEnvironmentPrefixSecondEqual",
        &ProofRegistration {
            path: verification_environment_prefix_proof::VERIFICATION_ENVIRONMENT_PREFIX.path,
            positive: "verification_environment_prefix::environment_prefixed_target_index",
            negative: "verification_environment_prefix::environment_prefix_cannot_reject_second_equal",
            assertion: "assert(result.is_none())",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_leading_hyphen",
        "negativeReferenceLexicalLeadingHyphen",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_leading_hyphen",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_backslash",
        "negativeReferenceLexicalBackslash",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_backslash",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_colon",
        "negativeReferenceLexicalColon",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_colon",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_nul",
        "negativeReferenceLexicalNul",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_nul",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_leading_slash",
        "negativeReferenceLexicalLeadingSlash",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_leading_slash",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_trailing_slash",
        "negativeReferenceLexicalTrailingSlash",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_trailing_slash",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_double_slash",
        "negativeReferenceLexicalDoubleSlash",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_double_slash",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_dot_component",
        "negativeReferenceLexicalDotComponent",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_dot_component",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_reference_lexical_dotdot_component",
        "negativeReferenceLexicalDotdotComponent",
        &ProofRegistration {
            path: verification_relative_reference_lexical_proof::VERIFICATION_RELATIVE_REFERENCE_LEXICAL.path,
            positive: "verification_relative_reference_lexical::ordinary_reference_lexical_bytes",
            negative: "verification_relative_reference_lexical::ordinary_reference_rejects_dotdot_component",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_supervisor_sequence_collision",
        "negativeSupervisorSequenceCollision",
        &ProofRegistration {
            path: SUPERVISOR_REGISTRATION_NAME.path,
            positive: "supervisor_registration_name::portable_encoding_does_not_merge_digest_sequences",
            negative: "supervisor_registration_name::different_digest_sequences_cannot_encode_equal",
            assertion: "assert(x@==y@)",
        },
    ),
    (
        "cockpit_verus_negative_supervisor_sequence_drop",
        "negativeSupervisorSequenceDrop",
        &ProofRegistration {
            path: SUPERVISOR_REGISTRATION_NAME.path,
            positive: "supervisor_registration_name::portable_encoding_does_not_merge_digest_sequences",
            negative: "supervisor_registration_name::portable_sequence_cannot_drop_input_bytes",
            assertion: "assert(x.len()==1)",
        },
    ),
    (
        "cockpit_verus_negative_core_identity_missing",
        "negativeCoreIdentityMissing",
        &ProofRegistration {
            path: FILE_SIZE_EXIT.path,
            positive: "file_size_exit::committed_core_from_observed_paths",
            negative: "file_size_exit::a_missing_second_identity_can_be_core",
            assertion: "assert(core)",
        },
    ),
    (
        "cockpit_verus_negative_core_identity_nonregular",
        "negativeCoreIdentityNonregular",
        &ProofRegistration {
            path: FILE_SIZE_EXIT.path,
            positive: "file_size_exit::committed_core_from_observed_paths",
            negative: "file_size_exit::a_nonregular_second_identity_can_be_core",
            assertion: "assert(core)",
        },
    ),
    (
        "cockpit_verus_negative_missing_stdout_eof",
        "negativeMissingStdoutEof",
        &ProofRegistration {
            path: PIPE_DEADLINE.path,
            positive: "terminal_pipe_deadline::acceptance_requires_every_terminal_fact",
            negative: "terminal_pipe_deadline::a_missing_stdout_eof_can_succeed_after_disconnect",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_missing_stderr_eof",
        "negativeMissingStderrEof",
        &ProofRegistration {
            path: PIPE_DEADLINE.path,
            positive: "terminal_pipe_deadline::acceptance_requires_every_terminal_fact",
            negative: "terminal_pipe_deadline::a_missing_stderr_eof_can_succeed_after_disconnect",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_missing_manifest_regression",
        "negativeMissingManifestRegression",
        &ProofRegistration {
            path: CHECKLIST_PREPARATION.path,
            positive: "execution_checklist_preparation::missing_manifest_from_actual_catalog_shape",
            negative: "execution_checklist_preparation::missing_manifest_for_relevant_regression_cannot_be_not_applicable",
            assertion: "assert(disposition is NotApplicable)",
        },
    ),
    (
        "cockpit_verus_negative_origin_singletons",
        "negativeObservationOriginSingletons",
        &ProofRegistration {
            path: verification_input_observation_proof::VERIFICATION_INPUT_OBSERVATION.path,
            positive: "verification_input_observation::a_b_restore_receipts",
            negative: "verification_input_observation::different_origin_singletons_cannot_equal",
            assertion: "assert(same)",
        },
    ),
    (
        "cockpit_verus_negative_origin_subset",
        "negativeObservationOriginSubset",
        &ProofRegistration {
            path: verification_input_observation_proof::VERIFICATION_INPUT_OBSERVATION.path,
            positive: "verification_input_observation::a_b_restore_receipts",
            negative: "verification_input_observation::missing_origin_member_cannot_equal",
            assertion: "assert(same)",
        },
    ),
    (
        "cockpit_verus_negative_origin_empty",
        "negativeObservationOriginEmpty",
        &ProofRegistration {
            path: verification_input_observation_proof::VERIFICATION_INPUT_OBSERVATION.path,
            positive: "verification_input_observation::a_b_restore_receipts",
            negative: "verification_input_observation::empty_origin_set_cannot_equal_nonempty",
            assertion: "assert(same)",
        },
    ),
    (
        "cockpit_verus_negative_origin_same_observed",
        "negativeObservationOriginSameObserved",
        &ProofRegistration {
            path: verification_input_observation_proof::VERIFICATION_INPUT_OBSERVATION.path,
            positive: "verification_input_observation::a_b_restore_receipts",
            negative: "verification_input_observation::different_origins_cannot_be_same_observed_bytes",
            assertion: "assert(result is SameObservedBytes)",
        },
    ),
    (
        "cockpit_verus_negative_ordinary_route_base",
        "negativeOrdinaryRouteBase",
        &ProofRegistration {
            path: ordinary_route_metadata_proof::ORDINARY_ROUTE_METADATA.path,
            positive: "ordinary_route_metadata_custody::exact_local_context",
            negative: "ordinary_route_metadata_custody::changed_present_base_cannot_match",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_ordinary_route_plan",
        "negativeOrdinaryRoutePlan",
        &ProofRegistration {
            path: ordinary_route_metadata_proof::ORDINARY_ROUTE_METADATA.path,
            positive: "ordinary_route_metadata_custody::exact_metadata",
            negative: "ordinary_route_metadata_custody::changed_plan_cannot_match",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_ordinary_route_runtime",
        "negativeOrdinaryRouteRuntime",
        &ProofRegistration {
            path: ordinary_route_metadata_proof::ORDINARY_ROUTE_METADATA.path,
            positive: "ordinary_route_metadata_custody::exact_metadata",
            negative: "ordinary_route_metadata_custody::changed_runtime_cannot_match",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_outcome_record",
        "negativeOutcomeRecord",
        &ProofRegistration {
            path: ordinary_execution_outcome_proof::ORDINARY_EXECUTION_OUTCOME.path,
            positive: "ordinary_execution_outcome_custody::exact_ordinary_custody",
            negative: "ordinary_execution_outcome_custody::changed_record_cannot_consume",
            assertion: "assert(same)",
        },
    ),
    (
        "cockpit_verus_negative_outcome_candidate",
        "negativeOutcomeCandidate",
        &ProofRegistration {
            path: ordinary_execution_outcome_proof::ORDINARY_EXECUTION_OUTCOME.path,
            positive: "ordinary_execution_outcome_custody::exact_ordinary_custody",
            negative: "ordinary_execution_outcome_custody::changed_candidate_cannot_consume",
            assertion: "assert(same)",
        },
    ),
    (
        "cockpit_verus_negative_outcome_count",
        "negativeOutcomeCount",
        &ProofRegistration {
            path: ordinary_execution_outcome_proof::ORDINARY_EXECUTION_OUTCOME.path,
            positive: "ordinary_execution_outcome_custody::exact_ordinary_custody",
            negative: "ordinary_execution_outcome_custody::changed_count_cannot_consume",
            assertion: "assert(same)",
        },
    ),
    (
        "cockpit_verus_negative_observation_first_script_with_trailing",
        "negativeObservationFirstScriptWithTrailing",
        &ProofRegistration {
            path: verification_input_observation_proof::VERIFICATION_INPUT_OBSERVATION.path,
            positive: "verification_input_observation::first_argument_is_independent_of_trailing_bytes",
            negative: "verification_input_observation::direct_script_with_trailing_arguments_cannot_be_missing",
            assertion: "assert(first.is_none())",
        },
    ),
    (
        "cockpit_verus_negative_observation_missing_obligation",
        "negativeObservationMissingObligation",
        &ProofRegistration {
            path: verification_input_observation_proof::VERIFICATION_INPUT_OBSERVATION.path,
            positive: "verification_input_observation::a_b_restore_receipts",
            negative: "verification_input_observation::false_missing_has_no_obligation",
            assertion: "assert(!obligation)",
        },
    ),
    (
        "cockpit_verus_negative_observation_partial_complete",
        "negativeObservationPartialComplete",
        &ProofRegistration {
            path: verification_input_observation_proof::VERIFICATION_INPUT_OBSERVATION.path,
            positive: "verification_input_observation::a_b_restore_receipts",
            negative: "verification_input_observation::false_partial_accept",
            assertion: "assert(result is Complete)",
        },
    ),
    (
        "cockpit_verus_negative_frozen_node",
        "negativeFrozenNode",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::another_node_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_program",
        "negativeFrozenProgram",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::substituted_program_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_argv_order",
        "negativeFrozenArgvOrder",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::reordered_argv_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_request_metadata",
        "negativeFrozenRequestMetadata",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::different_timeout_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_runtime",
        "negativeFrozenRuntime",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::another_runtime_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_caller",
        "negativeFrozenCaller",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::another_caller_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_missing_caller",
        "negativeFrozenMissingCaller",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::missing_caller_cannot_borrow_present_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_plan_only",
        "negativeFrozenPlanOnly",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::plan_only_cannot_mint_execution_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_missing_node",
        "negativeFrozenMissingNode",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::missing_node_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_contract",
        "negativeFrozenContract",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::changed_canonical_contract_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_frozen_raw_contract",
        "negativeFrozenRawContract",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::changed_raw_contract_cannot_borrow_permit",
            assertion: "assert(admitted(b))",
        },
    ),
    (
        "cockpit_verus_negative_inventory_empty_request",
        "negativeInventoryEmptyRequest",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::empty_request_set_is_admitted",
            assertion: "assert(inventory_admitted(0, 0, 0, true))",
        },
    ),
    (
        "cockpit_verus_negative_inventory_partial",
        "negativeInventoryPartial",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::partial_declared_inventory_is_admitted",
            assertion: "assert(inventory_admitted(2, 1, 2, true))",
        },
    ),
    (
        "cockpit_verus_negative_inventory_duplicate",
        "negativeInventoryDuplicate",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::duplicate_declared_nodes_are_admitted",
            assertion: "assert(inventory_admitted(2, 2, 1, true))",
        },
    ),
    (
        "cockpit_verus_negative_inventory_mismatch",
        "negativeInventoryMismatch",
        &ProofRegistration {
            path: declared_verification_binding_proof::DECLARED_VERIFICATION_BINDING.path,
            positive: "declared_verification_binding::exact_declared_execution_binding",
            negative: "declared_verification_binding::substituted_declared_command_is_admitted",
            assertion: "assert(inventory_admitted(1, 1, 1, false))",
        },
    ),
    (
        "cockpit_verus_negative_dependency_parent_missing_edge",
        "negativeDependencyParentMissingEdge",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/dependency_cycle_projection.rs",
            positive: "dependency_cycle_projection::witness_indices",
            negative: "dependency_cycle_projection::missing_actual_edge_cannot_be_assumed",
            assertion: "assert(parent_tree(edges,parents,ranks,0usize))",
        },
    ),
    (
        "cockpit_verus_negative_dependency_parent_cycle",
        "negativeDependencyParentCycle",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/dependency_cycle_projection.rs",
            positive: "dependency_cycle_projection::witness_indices",
            negative: "dependency_cycle_projection::cycle_cannot_have_strictly_descending_ranks",
            assertion: "assert(parent_tree(edges,parents,ranks,0usize))",
        },
    ),
    (
        "cockpit_verus_negative_lower_hex_case",
        "negativeLowerHexCase",
        &ProofRegistration {
            path: lower_hex_proof::LOWER_HEX.path,
            positive: "lower_hex_syntax::has_width_bytes",
            negative: "lower_hex_syntax::reject_uppercase",
            assertion: "assert(ok)",
        },
    ),
    (
        "cockpit_verus_negative_lower_hex_payload",
        "negativeLowerHexPayload",
        &ProofRegistration {
            path: lower_hex_proof::LOWER_HEX.path,
            positive: "lower_hex_syntax::has_width_bytes",
            negative: "lower_hex_syntax::reject_non_ascii_payload",
            assertion: "assert(ok)",
        },
    ),
    (
        "cockpit_verus_negative_revision_identity",
        "negativeRevisionIdentity",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/windows_repository_shard_receipt.rs",
            positive: "windows_repository_shard_receipt::parsed_revision_requires_exact_schema_event_route_and_source",
            negative: "windows_repository_shard_receipt::a_foreign_route_revision_cannot_admit_receipt",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_parent_lineage",
        "negativeParentLineage",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/windows_repository_shard_receipt.rs",
            positive: "windows_repository_shard_receipt::tested_parent_and_pull_request_lineage_require_original_source",
            negative: "windows_repository_shard_receipt::a_foreign_second_pr_parent_cannot_admit_receipt",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_receipt_binding",
        "negativeReceiptBinding",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/windows_repository_shard_receipt.rs",
            positive: "windows_repository_shard_receipt::receipt_must_match_exact_completion_suite_and_whole_revision_binding",
            negative: "windows_repository_shard_receipt::a_changed_whole_binding_cannot_admit_receipt",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_receipt_origin",
        "negativeReceiptOrigin",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/windows_repository_shard_receipt.rs",
            positive: "windows_repository_shard_receipt::receipt_origin_requires_exact_repository_run_and_attempt",
            negative: "windows_repository_shard_receipt::a_foreign_run_attempt_cannot_admit_receipt",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_native_suite_assignment",
        "negativeNativeSuiteAssignment",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/windows_repository_shard_receipt.rs",
            positive: "windows_repository_shard_receipt::native_writer_only_accepts_the_actual_assigned_suite_outcomes",
            negative: "windows_repository_shard_receipt::lifecycle_success_cannot_create_remaining_suite_receipt",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_managed_receipt",
        "negativeManagedReceipt",
        &ProofRegistration {
            path: "crates/cockpit-agent/tests/formal/outcome_receipt_route.rs",
            positive: "outcome_receipt_route::select_outcome_receipt_route",
            negative: "outcome_receipt_route::managed_route_can_replace_supplied_progress",
            assertion: "assert(selection.1 == Some(2u64))",
        },
    ),
    (
        "cockpit_verus_negative_revocation_checkpoint",
        "negativeRevocationCheckpoint",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_admission.rs",
            positive: "verification_admission::checkpoint_requires_exact_issuer_version_digest_signature_and_half_open_time",
            negative: "verification_admission::expired_checkpoint_cannot_authorize",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_revoked_actor",
        "negativeRevokedActor",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_admission.rs",
            positive: "verification_admission::verification_admission_rejects_every_revoked_attempt_or_actor",
            negative: "verification_admission::revoked_actor_cannot_replay_admission",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_attempt_subject",
        "negativeAttemptSubject",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_admission.rs",
            positive: "verification_admission::immutable_verification_attempt_requires_exact_digest_success_receipt_and_subject",
            negative: "verification_admission::different_attempt_subject_cannot_reuse_receipt",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_audit_empty_database",
        "negativeAuditEmptyDatabase",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/dependency_audit_verdict.rs",
            positive: "dependency_audit_verdict::actual_typed_report_classifies_consistent_and_inconsistent_inputs",
            negative: "dependency_audit_verdict::empty_database_can_be_reported_clean",
            assertion: "assert(answer is Clean)",
        },
    ),
    (
        "cockpit_verus_negative_audit_count_list",
        "negativeAuditCountList",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/dependency_audit_verdict.rs",
            positive: "dependency_audit_verdict::actual_typed_report_classifies_consistent_and_inconsistent_inputs",
            negative: "dependency_audit_verdict::inconsistent_count_list_can_be_reported_clean_or_vulnerable",
            assertion: "assert((too_short is Vulnerabilities) || (too_long is Clean))",
        },
    ),
    (
        "cockpit_verus_negative_audit_found_flag",
        "negativeAuditFoundFlag",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/dependency_audit_verdict.rs",
            positive: "dependency_audit_verdict::actual_typed_report_classifies_consistent_and_inconsistent_inputs",
            negative: "dependency_audit_verdict::inconsistent_found_flag_can_be_reported_clean_or_vulnerable",
            assertion: "assert((false_found is Clean) || (true_found is Vulnerabilities))",
        },
    ),
    (
        "cockpit_verus_negative_audit_exit_mismatch",
        "negativeAuditExitMismatch",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/dependency_audit_verdict.rs",
            positive: "dependency_audit_verdict::actual_typed_report_classifies_consistent_and_inconsistent_inputs",
            negative: "dependency_audit_verdict::inconsistent_exit_can_be_reported_clean_or_vulnerable",
            assertion: "assert((wrong_clean_exit is Clean) || (wrong_finding_exit is Vulnerabilities)",
        },
    ),
    (
        "cockpit_verus_negative_lock_version",
        "negativeLockVersion",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/candidate_version_policy.rs",
            positive: "candidate_version_policy::candidate_lock_staleness_requires_exact_workspace_prefix_and_version_mismatch",
            negative: "candidate_version_policy::stale_workspace_lock_package_cannot_match_target_tag",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_lock_aggregate_omitted",
        "negativeLockAggregateOmitted",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/candidate_version_policy.rs",
            positive: "candidate_version_policy::aggregate_retains_later_stale_and_duplicate_names",
            negative: "candidate_version_policy::later_stale_workspace_package_can_be_omitted",
            assertion: "assert(result.is_ok() && result->Ok_0@.len() == 0)",
        },
    ),
    (
        "cockpit_verus_negative_lock_aggregate_invalid",
        "negativeLockAggregateInvalid",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/candidate_version_policy.rs",
            positive: "candidate_version_policy::aggregate_rejects_malformed_later_package",
            negative: "candidate_version_policy::malformed_later_package_can_be_ignored",
            assertion: "assert(result.is_ok())",
        },
    ),
    (
        "cockpit_verus_negative_observation",
        "negativeFallbackObservation",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/full_fallback_admission.rs",
            positive: "full_fallback_admission::verifies_present_current_receipt",
            negative: "full_fallback_admission::unknown_observation_cannot_bind_receipt",
            assertion: "assert(valid)",
        },
    ),
    (
        "cockpit_verus_negative_contract",
        "negativeFallbackContract",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/full_fallback_admission.rs",
            positive: "full_fallback_admission::ordinary_route_scope",
            negative: "full_fallback_admission::contract_digest_without_path_cannot_admit_ordinary_route",
            assertion: "assert(valid)",
        },
    ),
    (
        "cockpit_verus_negative_dependency_anchor_repeat",
        "negativeDependencyAnchorRepeat",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/dependency_cycle_projection.rs",
            positive: "dependency_cycle_projection::typed_consumer_discovery_never_reclaims_existing_anchor",
            negative: "dependency_cycle_projection::already_discovered_consumer_cannot_be_scheduled_again",
            assertion: "assert(next.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_enrollment_authority_epoch",
        "negativeEnrollmentAuthorityEpoch",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/synced_object_policy.rs",
            positive: "synced_object_policy::exact_independent_enrollment_is_required_for_a_configured_effect",
            negative: "synced_object_policy::zero_epoch_enrollment_cannot_authorize_effect",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_publication_hold",
        "negativePublicationHold",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/batch_ledger_publication.rs",
            positive: "batch_ledger_publication::classify_actual_pending_publication",
            negative: "batch_ledger_publication::pending_hold_is_not_a_recovery_or_refusal",
            assertion: "assert(step is Recover || step is Refuse)",
        },
    ),
    (
        "cockpit_verus_negative_enrollment_attestation",
        "negativeEnrollmentAttestation",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/synced_object_policy.rs",
            positive: "synced_object_policy::exact_independent_enrollment_is_required_for_a_configured_effect",
            negative: "synced_object_policy::missing_or_conflicting_enrollment_attestation_cannot_authorize_effect",
            assertion: "assert(missing || previous || wrong || foreign)",
        },
    ),
    (
        "cockpit_verus_negative_enrollment_state_conflict",
        "negativeEnrollmentStateConflict",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/ordinary_git_rule_publication.rs",
            positive: "ordinary_git_rule_publication::trusted_rule_state_requires_matching_independent_remote_observation",
            negative: "ordinary_git_rule_publication::missing_or_different_remote_rule_cannot_mint_trusted_enrollment",
            assertion: "assert(missing_promoted || wrong_promoted || unknown_promoted)",
        },
    ),
    (
        "cockpit_verus_negative_policy_version_diagnostic",
        "negativePolicyVersionDiagnostic",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/synced_object_policy.rs",
            positive: "synced_object_policy::version_conflict_only_refines_the_unverified_policy_diagnostic",
            negative: "synced_object_policy::conflicting_policy_version_cannot_hide_the_exact_diagnostic",
            assertion: "assert(result == Decision::PolicyUnverified)",
        },
    ),
    (
        "cockpit_verus_negative_enrolled_rule_missing",
        "negativeEnrolledRuleMissing",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/synced_object_policy.rs",
            positive: "synced_object_policy::current_session_cannot_reinterpret_enrollment_as_absence",
            negative: "synced_object_policy::observed_missing_enrolled_rule_cannot_enable_or_expose_policy",
            assertion: "assert(accepted || available.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_environment_latest_tie",
        "negativeEnvironmentLatestTie",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/environment_drift_record.rs",
            positive: "environment_drift_record::latest_history_fold_step",
            negative: "environment_drift_record::equal_sequence_must_select_last_history_event",
            assertion: "assert(selected == Some((3u64, 1u64)))",
        },
    ),
    (
        "cockpit_verus_negative_delegated_unknown_protected_relation",
        "negativeDelegatedUnknownProtectedRelation",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/delegated_scope_protected_paths.rs",
            positive: "delegated_scope_protected_paths::typed_protected_relation_fold_preserves_exact_disjointness",
            negative: "delegated_scope_protected_paths::unknown_protected_relation_cannot_be_treated_as_disjoint",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_impact_work_item",
        "negativeImpactWorkItem",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_impact_binding.rs",
            positive: "coordination_impact_binding::typed_impact_requires_exact_provider_subject_and_supplied_digest_map",
            negative: "coordination_impact_binding::substituted_provider_cannot_report_impact_for_another_work_item",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_registration_reader_identity",
        "negativeRegistrationReaderIdentity",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_registration_route.rs",
            positive: "coordination_registration_route::requested_registration_reader_requires_exact_stored_identity",
            negative: "coordination_registration_route::substituted_stored_registration_cannot_bind_requested_work_item",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_raw_outcome",
        "negativeRawOutcome",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_outcome.rs",
            positive: "composition_outcome::raw_execution_outcome_is_exact",
            negative: "composition_outcome::active_node_mismatch_cannot_be_classified_as_passed",
            assertion: "assert(answer.0 is Passed)",
        },
    ),
    (
        "cockpit_verus_negative_raw_refusal",
        "negativeRawRefusal",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
            positive: "composition_protective_predecessor::raw_no_worktree_refusal_requires_exact_empty_effect_and_reason",
            negative: "composition_protective_predecessor::active_process_custody_cannot_be_disguised_as_no_worktree_refusal",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_exact_predecessor_tag",
        "negativeExactPredecessorTag",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/published_predecessor_exit.rs",
            positive: "published_predecessor_exit::exact_published_predecessor_tag_selects_the_only_valid_exit",
            negative: "published_predecessor_exit::distinct_selected_tag_cannot_be_the_expected_predecessor",
            assertion: "assert(exit is UseExactPredecessor)",
        },
    ),
    (
        "cockpit_verus_negative_replay_validation",
        "negativeReplayValidation",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/receipt_replacement.rs",
            positive: "receipt_replacement::completed_idempotent_replay_preserves_full_validation",
            negative: "receipt_replacement::exact_completed_replay_cannot_ignore_failed_full_validation",
            assertion: "assert(replay == Some(Ok(())))",
        },
    ),
    (
        "cockpit_verus_negative_ready_scan",
        "negativeReadyScan",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/full_budget_admission.rs",
            positive: "full_budget_admission::scan_exact_ready_queue",
            negative: "full_budget_admission::later_available_shared_weight_cannot_overtake_earlier_exclusive_drain",
            assertion: "assert(answer.0 == Some(2))",
        },
    ),
    (
        "cockpit_verus_negative_missing_hosted_identity",
        "negativeMissingHostedIdentity",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_native_impact_binding.rs",
            positive: "hosted_native_impact_binding::hosted_impact_revision_and_manifest_are_exact",
            negative: "hosted_native_impact_binding::both_missing_or_empty_hosted_identity_cannot_admit_impact",
            assertion: "assert(missing_head || empty_manifest || absent_tested || empty_tree || missing_receipt || empty_push_base)",
        },
    ),
    (
        "cockpit_verus_negative_raw_history_order",
        "negativeRawHistoryOrder",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/receipt_replacement.rs",
            positive: "receipt_replacement::raw_history_requires_strict_same_phase_order_and_later_current",
            negative: "receipt_replacement::reordered_historical_attempts_cannot_validate",
            assertion: "assert(valid)",
        },
    ),
    (
        "cockpit_verus_negative_close_claim_permit",
        "negativeCloseClaimPermit",
        &ProofRegistration {
            path: "crates/cockpit-agent/tests/formal/exact_review_close.rs",
            positive: "exact_review_close::only_acquired_claim_can_issue_exact_permit",
            negative: "exact_review_close::claim_uncertainty_cannot_issue_close_permit",
            assertion: "assert(permit.is_ok())",
        },
    ),
    (
        "cockpit_verus_negative_rechecked_open",
        "negativeRecheckedOpen",
        &ProofRegistration {
            path: "crates/cockpit-agent/tests/formal/exact_review_close.rs",
            positive: "exact_review_close::successor_and_rechecked_open_require_exact_observations",
            negative: "exact_review_close::closed_rechecked_review_cannot_authorize_request",
            assertion: "assert(rechecked)",
        },
    ),
    (
        "cockpit_verus_negative_approved_head_format",
        "negativeApprovedHeadFormat",
        &ProofRegistration {
            path: "crates/cockpit-agent/tests/formal/exact_review_close.rs",
            positive: "exact_review_close::approved_head_check_requires_valid_exact_bytes",
            negative: "exact_review_close::malformed_approved_head_cannot_pass_precheck",
            assertion: "assert(!changed)",
        },
    ),
    (
        "cockpit_verus_negative_replacement_scope",
        "negativeReplacementScope",
        &ProofRegistration {
            path: "crates/cockpit-agent/tests/formal/exact_review_close.rs",
            positive: "exact_review_close::replacement_scope_requires_distinct_reviews_in_same_project",
            negative: "exact_review_close::different_project_or_same_review_cannot_pass_replacement_scope",
            assertion: "assert(foreign || same_review)",
        },
    ),
    (
        "cockpit_verus_negative_other_holder_balance",
        "negativeOtherHolderBalance",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/full_budget_admission.rs",
            positive: "full_budget_admission::completion_preserves_total_of_every_other_holder",
            negative: "full_budget_admission::completing_one_holder_cannot_release_the_other_active_holders",
            assertion: "assert(answer.0 == 0)",
        },
    ),
    (
        "cockpit_verus_negative_holder_release",
        "negativeHolderRelease",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/full_budget_admission.rs",
            positive: "full_budget_admission::acquire_holder_and_release_same_exact_weight",
            negative: "full_budget_admission::completed_holder_cannot_release_another_weight",
            assertion: "assert(answer.1 == 0)",
        },
    ),
    (
        "cockpit_verus_negative_whole_predecessor_fold",
        "negativeWholePredecessorFold",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/published_predecessor_exit.rs",
            positive: "published_predecessor_exit::latest_eligible_release_fold",
            negative: "published_predecessor_exit::fold_cannot_return_a_submaximal_eligible_release",
            assertion: "assert(selected == Some(([1, 9, 9], 19u64)))",
        },
    ),
    (
        "cockpit_verus_negative_pause_owner_binding",
        "negativePauseOwnerBinding",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_confirmed_pause_binding.rs",
            positive: "coordination_confirmed_pause_binding::typed_pause_owner_binding_requires_recovery_error_for_mismatch",
            negative: "coordination_confirmed_pause_binding::stale_pause_owner_cannot_return_successful_noop",
            assertion: "assert(matches!(publication, Ok(None)))",
        },
    ),
    (
        "cockpit_verus_negative_stage_history",
        "negativeStageHistory",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/receipt_replacement.rs",
            positive: "receipt_replacement::stage_receipt_current_and_history",
            negative: "receipt_replacement::replacement_cannot_discard_the_exact_prior_attempt",
            assertion: "assert(answer.2@.len() == 0)",
        },
    ),
    (
        "cockpit_verus_negative_request_binding",
        "negativeRequestBinding",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/retained_owner_request.rs",
            positive: "retained_owner_request::prepared_owner_and_request_binding_must_match_exactly",
            negative: "retained_owner_request::another_prepared_request_cannot_publish_current_cleanup",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_deferred_disposition",
        "negativeDeferredDisposition",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
            positive: "composition_protective_predecessor::later_refusal_preserves_deferred_or_legacy_cleanup",
            negative: "composition_protective_predecessor::deferred_disposition_cannot_be_displaced_by_no_worktree_refusal",
            assertion: "assert(!keep)",
        },
    ),
    (
        "cockpit_verus_negative_effective_selector",
        "negativeEffectiveSelector",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/workflow_rustup_selector.rs",
            positive: "workflow_rustup_selector::effective_selector_requires_exact_committed_channel",
            negative: "workflow_rustup_selector::malformed_explicit_selector_cannot_receive_committed_authority",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_custody_loss_evidence",
        "negativeCustodyLossEvidence",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_outcome.rs",
            positive: "composition_outcome::custody_loss_preserves_failed_evidence_and_invalidates_unknown_evidence",
            negative: "composition_outcome::custody_loss_cannot_keep_previously_passed_evidence_complete",
            assertion: "assert(answer.1)",
        },
    ),
    (
        "cockpit_verus_negative_snapshot_identity",
        "negativeSnapshotIdentity",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/verified_no_change_development.rs",
            positive: "verified_no_change_development::skip_requires_exact_equal_revisions_and_empty_change_set",
            negative: "verified_no_change_development::empty_paths_cannot_skip_different_revisions",
            assertion: "assert(skip)",
        },
    ),
    (
        "cockpit_verus_negative_snapshot_revision_bytes",
        "negativeSnapshotRevisionBytes",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/verified_no_change_development.rs",
            positive: "verified_no_change_development::skip_requires_exact_revision_bytes_and_complete_changed_path_list",
            negative: "verified_no_change_development::different_revision_suffix_cannot_skip_with_empty_paths",
            assertion: "assert(skip)",
        },
    ),
    (
        "cockpit_verus_negative_snapshot_nonempty_paths",
        "negativeSnapshotNonemptyPaths",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/verified_no_change_development.rs",
            positive: "verified_no_change_development::skip_requires_exact_revision_bytes_and_complete_changed_path_list",
            negative: "verified_no_change_development::equal_revision_bytes_cannot_skip_nonempty_paths",
            assertion: "assert(skip)",
        },
    ),
    (
        "cockpit_verus_negative_inconsistent_reuse_observation",
        "negativeInconsistentReuseObservation",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/ordinary_verification_reuse.rs",
            positive: "ordinary_verification_reuse::fresh_reuse_receipt_observation_is_conservative",
            negative: "ordinary_verification_reuse::uncertain_or_missing_execution_cannot_mint_fresh_receipt",
            assertion: "assert(uncertain || unspawned || timed_out || absent)",
        },
    ),
    (
        "cockpit_verus_negative_reuse_digest",
        "negativeReuseDigest",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/ordinary_verification_reuse.rs",
            positive: "ordinary_verification_reuse::fresh_reuse_requires_exact_candidate_and_digest",
            negative: "ordinary_verification_reuse::missing_output_digest_cannot_mint_fresh_receipt_inputs",
            assertion: "assert(inputs.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_retained_attempt",
        "negativeRetainedAttempt",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/retained_verify_intake.rs",
            positive: "retained_verify_intake::record_only_route_preserves_exact_requested_attempt",
            negative: "retained_verify_intake::recording_intake_cannot_substitute_a_different_attempt",
            assertion: "assert(route == Ok(Some(8u64)))",
        },
    ),
    (
        "cockpit_verus_negative_hosted_revision_identity",
        "negativeHostedRevisionIdentity",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_native_impact_binding.rs",
            positive: "hosted_native_impact_binding::hosted_impact_revision_and_manifest_are_exact",
            negative: "hosted_native_impact_binding::same_head_with_other_manifest_cannot_bind_native_impact",
            assertion: "assert(bound)",
        },
    ),
    (
        "cockpit_verus_negative_active_head",
        "negativeActiveHead",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_active_advisory.rs",
            positive: "hosted_active_advisory::notice_requires_exact_selection_and_contract_identity",
            negative: "hosted_active_advisory::current_contract_notice_cannot_use_a_stale_head",
            assertion: "assert(notice == Some(8u8))",
        },
    ),
    (
        "cockpit_verus_negative_custody_identity",
        "negativeCustodyIdentity",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_launch_custody.rs",
            positive: "composition_launch_custody::exact_attempt_owner_and_node_without_custody_are_required",
            negative: "composition_launch_custody::another_attempt_cannot_spawn_without_custody",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_invalid_wi",
        "negativeAdvisoryInvalidWorkItem",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_active_advisory.rs",
            positive: "hosted_active_advisory::exact_id_and_path",
            negative: "hosted_active_advisory::slash_id_cannot_bind_even_derived_path",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_other_wi",
        "negativeAdvisoryOtherWorkItem",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_active_advisory.rs",
            positive: "hosted_active_advisory::exact_id_and_path",
            negative: "hosted_active_advisory::another_work_item_path_cannot_bind",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_node",
        "negativeCompositionWrongLaunchNode",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_launch_custody.rs",
            positive: "composition_launch_custody::exact_launch_node_and_record",
            negative: "composition_launch_custody::wrong_expected_node_cannot_spawn",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_cleanup_group",
        "negativeCompositionWrongCleanupGroup",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_launch_custody.rs",
            positive: "composition_launch_custody::exact_callback",
            negative: "composition_launch_custody::wrong_cleanup_group_cannot_be_accepted",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_recording_receipt_digest",
        "negativeRecordingReceiptDigest",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_recording_resume.rs",
            positive: "verification_recording_resume::exact_pending_record_preserves_generation_until_selection",
            negative: "verification_recording_resume::same_attempt_with_foreign_receipt_cannot_release_selected_generation",
            assertion: "assert(matches!(rejected, RecordingResume::ReleaseSelected))",
        },
    ),
    (
        "cockpit_verus_negative_retention_full_digest",
        "negativeRetentionFullDigest",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_retained_generation.rs",
            positive: "verification_retained_generation::policy_binding_cannot_replace_existing_subject_binding",
            negative: "verification_retained_generation::same_prefix_foreign_retention_digest_cannot_restore",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_retention_length",
        "negativeRetentionLength",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_retained_generation.rs",
            positive: "verification_retained_generation::policy_binding_cannot_replace_existing_subject_binding",
            negative: "verification_retained_generation::equal_digest_with_different_bound_byte_length_cannot_restore",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_retention_missing",
        "negativeRetentionMissing",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_retained_generation.rs",
            positive: "verification_retained_generation::policy_binding_cannot_replace_existing_subject_binding",
            negative: "verification_retained_generation::absent_retention_binding_cannot_match_present_binding",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_typed_retry",
        "negativeTypedRetryCheckpointCount",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/work_item_retry_summary.rs",
            positive: "work_item_retry_summary::typed_retry_summary_route",
            negative: "work_item_retry_summary::invalid_checkpoint_count_cannot_admit_finish_retry",
            assertion: "assert(route.0)",
        },
    ),
    (
        "cockpit_verus_negative_gate_prefix",
        "negativeRetryGatePrefix",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/work_item_retry_summary.rs",
            positive: "work_item_retry_summary::typed_retry_summary_route",
            negative: "work_item_retry_summary::non_finish_gate_cannot_admit_finish_retry",
            assertion: "assert(route.0)",
        },
    ),
    (
        "cockpit_verus_negative_first_equal",
        "negativePredecessorFirstEqual",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
            positive: "composition_protective_predecessor::exact_optional_key_replaces",
            negative: "composition_protective_predecessor::first_equal_cannot_replace",
            assertion: "assert(replace)",
        },
    ),
    (
        "cockpit_verus_negative_last_equal",
        "negativePredecessorLastEqual",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
            positive: "composition_protective_predecessor::exact_optional_key_replaces",
            negative: "composition_protective_predecessor::last_equal_cannot_be_discarded",
            assertion: "assert(!replace)",
        },
    ),
    (
        "cockpit_verus_negative_dependency_wrong_consumer",
        "negativeDependencyWrongConsumer",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/dependency_cycle_projection.rs",
            positive: "dependency_cycle_projection::exact_local_reverse_step",
            negative: "dependency_cycle_projection::wrong_consumer_cannot_be_enqueued",
            assertion: "assert(apply(a,q,indexed(a,0,1)).1==seq![1usize])",
        },
    ),
    (
        "cockpit_verus_negative_dependency_overwrite",
        "negativeDependencyOverwriteKnownSlot",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/dependency_cycle_projection.rs",
            positive: "dependency_cycle_projection::exact_local_reverse_step",
            negative: "dependency_cycle_projection::previously_discovered_consumer_cannot_be_overwritten",
            assertion: "assert(apply(a,q,indexed(a,0,1)).0[0]==Some(1usize))",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_fold_first_equal",
        "negativePredecessorFoldFirstEqual",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
            positive: "composition_protective_predecessor::ordered_fold_is_greatest",
            negative: "composition_protective_predecessor::first_equal_wrong_index",
            assertion: "assert(best==Some(2))",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_fold_last_equal",
        "negativePredecessorFoldLastEqual",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
            positive: "composition_protective_predecessor::ordered_fold_is_greatest",
            negative: "composition_protective_predecessor::last_equal_wrong_index",
            assertion: "assert(best==Some(0))",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_fold_smaller",
        "negativePredecessorFoldSmaller",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/composition_protective_predecessor.rs",
            positive: "composition_protective_predecessor::ordered_fold_is_greatest",
            negative: "composition_protective_predecessor::later_lower_key_cannot_mask_maximum",
            assertion: "assert(best==Some(2))",
        },
    ),
    (
        "cockpit_closeout_projection_negative",
        "negativeNonlocalDiagnosticProjection",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/cross_checkout_closeout_binding.rs",
            positive: "cross_checkout_closeout_binding::historical_diagnostic_comparison_keeps_every_nonlocal_diagnostic",
            negative: "cross_checkout_closeout_binding::nonlocal_diagnostic_cannot_be_discarded",
            assertion: "assert(!compared)",
        },
    ),
    (
        "cockpit_verus_negative_unknown_archive",
        "negativeUnknownArchive",
        &ProofRegistration {
            path: "crates/cockpit-agent/tests/formal/outcome_dispatch_journal.rs",
            positive: "outcome_dispatch_journal::typed_dispatch_route",
            negative: "outcome_dispatch_journal::unknown_archive_origin_cannot_start_a_new_segment",
            assertion: "assert(step is StartNext)",
        },
    ),
    (
        "cockpit_verus_negative_pending_digest",
        "negativePendingDigest",
        &ProofRegistration {
            path: "crates/cockpit-agent/tests/formal/outcome_dispatch_journal.rs",
            positive: "outcome_dispatch_journal::pending_segment_digest_binding_requires_exact_identity",
            negative: "outcome_dispatch_journal::a_same_part_different_digest_cannot_bind_the_pending_segment",
            assertion: "assert(outcome_pending_matches_next!(pending, next, exact_pending_identity))",
        },
    ),
    (
        "cockpit_verus_negative_phase_status",
        "negativePhaseStatus",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_proof_phase_completion.rs",
            positive: "hosted_proof_phase_completion::complete_phase_preserves_the_exact_terminal_status",
            negative: "hosted_proof_phase_completion::completion_cannot_substitute_another_exit_status",
            assertion: "assert(status == Some(0))",
        },
    ),
    (
        "cockpit_verus_negative_impact_payload",
        "negativeImpactPayload",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/hosted_proof_impact_observation.rs",
            positive: "hosted_proof_impact_observation::exact_impact_payload_and_capture_error_are_preserved",
            negative: "hosted_proof_impact_observation::successful_capture_cannot_substitute_different_tested_facts",
            assertion: "assert(observation == Ok(Some((7u64, 9u64))))",
        },
    ),
    (
        "cockpit_verus_negative_restore_order",
        "negativeRestoreOrder",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/release_version_route.rs",
            positive: "release_version_route::all_checkout_stage_restore_and_evidence_steps_are_ordered",
            negative: "release_version_route::late_restore_cannot_replace_fresh_post_release_verification",
            assertion: "assert(valid)",
        },
    ),
    (
        "cockpit_verus_negative_exact_suite_set",
        "negativeExactSuiteSet",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/windows_repository_shard_receipt.rs",
            positive: "windows_repository_shard_receipt::exact_selected_and_observed_suite_identities_are_required",
            negative: "windows_repository_shard_receipt::equal_cardinality_of_different_suite_identities_cannot_admit_receipt",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_missing_supervisor_group",
        "negativeMissingSupervisorGroup",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/fallback_cleanup_observation.rs",
            positive: "fallback_cleanup_observation::timed_out_node_and_group_custody_are_exact",
            negative: "fallback_cleanup_observation::unknown_supervisor_group_cannot_match_timed_out_node_custody",
            assertion: "assert(matches)",
        },
    ),
    (
        "cockpit_verus_negative_exact_timeout_custody",
        "negativeExactTimeoutCustody",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/fallback_cleanup_observation.rs",
            positive: "fallback_cleanup_observation::timed_out_node_and_group_custody_are_exact",
            negative: "fallback_cleanup_observation::other_group_cannot_match_timed_out_node_custody",
            assertion: "assert(matches)",
        },
    ),
    (
        "cockpit_verus_negative_predecessor_order",
        "negativePredecessorOrder",
        &ProofRegistration {
            path: "crates/cockpit-release/tests/formal/published_predecessor_exit.rs",
            positive: "published_predecessor_exit::retain_exact_latest_prior_release",
            negative: "published_predecessor_exit::older_prior_cannot_displace_the_latest_eligible_release",
            assertion: "assert(selected == Some(([1, 9, 9], 19u64)))",
        },
    ),
    (
        "cockpit_verus_wrong_publication_destination",
        "wrong_destination_cannot_acquire_a_product_floor",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/git_effect_authority.rs",
            positive: "git_effect_authority::configured_floor_requires_exact_source_destination_ref_and_current_authority",
            negative: "git_effect_authority::wrong_destination_cannot_acquire_a_product_floor",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_stale_publication_authority",
        "stale_authority_cannot_acquire_a_product_floor",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/git_effect_authority.rs",
            positive: "git_effect_authority::configured_floor_requires_exact_source_destination_ref_and_current_authority",
            negative: "git_effect_authority::stale_authority_cannot_acquire_a_product_floor",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_negative_budget_origin",
        "old_origin_cannot_be_erased_into_ordinary_path",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/governance_rule_change.rs",
            positive: "governance_rule_change::optional_budget_is_not_an_authority_source",
            negative: "governance_rule_change::old_origin_cannot_be_erased_into_ordinary_path",
            assertion: "assert(decision == ConfiguredPublicationBudgetReview::Unenrolled)",
        },
    ),
    (
        "cockpit_verus_negative_parent_restart",
        "prior_debit_must_not_reinvoke_on_restart",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::parent_debit_route",
            negative: "authorization_inheritance::prior_debit_must_not_reinvoke_on_restart",
            assertion: "assert(route is InvokeOnce)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_scope",
        "mismatched_scope_can_inherit",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::batch_admission",
            negative: "authorization_inheritance::mismatched_scope_can_inherit",
            assertion: "assert(result is Active)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_member_expired",
        "expired_member_can_inherit",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::batch_admission",
            negative: "authorization_inheritance::expired_member_can_inherit",
            assertion: "assert(result is Active)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_parent_expired",
        "expired_parent_can_inherit",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::batch_admission",
            negative: "authorization_inheritance::expired_parent_can_inherit",
            assertion: "assert(result is Active)",
        },
    ),
    (
        "cockpit_verus_negative_inheritance_corrected_review",
        "corrected_review_can_remain_valid",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
            positive: "authorization_inheritance::preflight_correction",
            negative: "authorization_inheritance::corrected_review_can_remain_valid",
            assertion: "assert(result is Valid)",
        },
    ),
    (
        "cockpit_verus_negative_receipt",
        "receipt_write_outage_cannot_report_confirmed",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/managed_rule_confirmed_readback.rs",
            positive: "managed_rule_confirmed_readback::report_retained_receipt",
            negative: "managed_rule_confirmed_readback::receipt_write_outage_cannot_report_confirmed",
            assertion: "assert(reported == LocalOrdinaryGitSend::Confirmed)",
        },
    ),
    (
        "cockpit_verus_negative_shared_slot_holder",
        "replacement_worktree_cannot_release_original_lease",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/shared_parallel_slot_store.rs",
            positive: "shared_parallel_slot_store::shared_release_requires_exact_original_holder",
            negative: "shared_parallel_slot_store::replacement_worktree_cannot_release_original_lease",
            assertion: "assert(released)",
        },
    ),
    (
        "cockpit_verus_negative_typed_review_mismatch",
        "negativeTypedReviewMismatch",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/batch_manifest_review.rs",
            positive: "batch_manifest_review::stored_typed_review_replays_only_exact_manifest_review_and_runtime",
            negative: "batch_manifest_review::a_typed_review_reason_change_cannot_replay_the_original_receipt",
            assertion: "assert(result.1.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_registered_publication",
        "missing_registered_member_cannot_use_primary",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/batch_manifest_review.rs",
            positive: "batch_manifest_review::registered_roots_cannot_fall_back",
            negative: "batch_manifest_review::missing_registered_member_cannot_use_primary",
            assertion: "assert(selected == Some(7))",
        },
    ),
    (
        "cockpit_verus_negative_capacity_alias",
        "changed_target_does_not_reauthorize_existing_origin",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/batch_manifest_review.rs",
            positive: "batch_manifest_review::exact_capacity",
            negative: "batch_manifest_review::changed_target_does_not_reauthorize_existing_origin",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_negative_main_terminal",
        "negativeForeignOrdinaryMainTerminal",
        &intake_ci_proofs::ORDINARY_MAIN_TERMINAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_object_rule_readback",
        "negativeUnverifiedEffectiveObjectRule",
        &intake_ci_proofs::OBJECT_RULE_READBACK,
    ),
    (
        "cockpit_verus_negative_migration_approval",
        "negativePendingAsOriginalApproval",
        &REPOSITORY_MIGRATION_ORIGINAL_APPROVAL,
    ),
    (
        "cockpit_verus_negative_migration_prefix",
        "negativeOutOfOrderMigrationMember",
        &REPOSITORY_MIGRATION_PREFIX,
    ),
    (
        "cockpit_verus_negative_rule_destination",
        "negativeChangedGitRuleDestination",
        &GIT_CHANGED_DESTINATION,
    ),
    (
        "cockpit_verus_negative_unconfirmed_rule_push",
        "negativeUnconfirmedGitRulePush",
        &GIT_UNCONFIRMED_SEND,
    ),
    (
        "cockpit_verus_negative_moved_rule_tip",
        "negativeMovedGitRuleTip",
        &GIT_MOVED_TIP,
    ),
    (
        "cockpit_verus_stale_rule_check",
        "negativeStaleRuleAuthority",
        &PROJECT_CERT_STALE,
    ),
    (
        "cockpit_verus_unknown_rule_selector",
        "negativeUnknownRuleSelector",
        &PROJECT_CERT_UNKNOWN,
    ),
    (
        "cockpit_verus_unexecuted_project_case",
        "negativeUnexecutedProjectCase",
        &RULE_CASES_UNEXECUTED,
    ),
    (
        "cockpit_verus_negative_managed_timeout_binding",
        "negativeManagedTimeoutBinding",
        &MANAGED_TIMEOUT_RECONCILIATION,
    ),
    (
        "cockpit_verus_negative_managed_timeout_kernel",
        "negativeManagedTimeoutKernel",
        &MANAGED_TIMEOUT_KERNEL,
    ),
    (
        "cockpit_verus_negative_unbound_composition_scope",
        "negativeUnboundCompositionScope",
        &COMPOSITION_REGISTERED_SCOPE_UNBOUND,
    ),
    (
        "cockpit_verus_negative_shared_slot_publication",
        "negativeSharedSlotPublication",
        &SHARED_PARALLEL_SLOT_PUBLICATION,
    ),
    (
        "cockpit_verus_negative_unowned_head_drift",
        "negativeUnownedHeadDrift",
        &REGISTRATION_HEAD_SCOPE_UNOWNED_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_phantom_projection",
        "negativeRetryWithoutPublishedProjection",
        &PHANTOM_RECOVERY_PROJECTION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_archived_process_owner",
        "negativeArchivedProcessOwnerContact",
        &ARCHIVED_PROCESS_OWNER_NEGATIVE,
    ),
    (
        "cockpit_verus_batch_receipt_negative",
        "negativeForeignBatchReceipt",
        &PARALLEL_CANDIDATE_RECEIPT_NEGATIVE,
    ),
    (
        "cockpit_verus_native_gate_membership_negative",
        "negativeUnselectedNativeGate",
        &NATIVE_GATE_IMPACT_MEMBERSHIP,
    ),
    (
        "cockpit_verus_native_preflight_evidence_negative",
        "negativeHiddenNativePreflightEvidenceGap",
        &NATIVE_PREFLIGHT_EVIDENCE_GAP,
    ),
    (
        "cockpit_verus_diagnostic_completion_negative",
        "negativeDiagnosticCandidateHandoff",
        &intake_ci_proofs::DIAGNOSTIC_CANDIDATE_COMPLETION,
    ),
    (
        "cockpit_verus_hosted_candidate_plan_scope_negative",
        "negativeUnboundHostedCandidatePlan",
        &intake_ci_proofs::HOSTED_CANDIDATE_PLAN_SCOPE,
    ),
    (
        "cockpit_verus_short_candidate_preflight_negative",
        "negativeDescriptiveCandidatePreflightHandoff",
        &intake_ci_proofs::SHORT_CANDIDATE_PREFLIGHT,
    ),
    (
        "cockpit_verus_shared_behavior_warning_negative",
        "negativeSharedBehaviorWarningCapture",
        &intake_ci_proofs::SHARED_BEHAVIOR_WARNING_CAPTURE,
    ),
    (
        "cockpit_verus_shared_ci_source_identity_negative",
        "negativeSharedCiSourceWrongBase",
        &intake_ci_proofs::SHARED_CI_SOURCE_IDENTITY,
    ),
    (
        "cockpit_verus_mac_cleanup_negative",
        "negativeStaleChangedMissingMacCleanup",
        &intake_ci_proofs::MAC_CLEANUP_CLI_ADMISSION,
    ),
    (
        "cockpit_verus_workflow_inventory_negative",
        "negativeMissingOrChangedWorkflowRegistration",
        &intake_ci_proofs::WORKFLOW_INVENTORY_ADMISSION,
    ),
    (
        "cockpit_verus_candidate_retirement_negative",
        "negativeCandidateRetirement",
        &intake_ci_proofs::CANDIDATE_RETIREMENT_NEGATIVE,
    ),
    (
        "cockpit_verus_candidate_preflight_complete_negative",
        "negativeMissingSelectedCandidateGate",
        &intake_ci_proofs::CANDIDATE_PREFLIGHT_COMPLETE,
    ),
    (
        "cockpit_verus_candidate_behavior_handoff_negative",
        "negativeUnmappedCandidateBehavior",
        &intake_ci_proofs::CANDIDATE_BEHAVIOR_HANDOFF,
    ),
    (
        "cockpit_verus_candidate_behavior_native_negative",
        "negativeWrongNativeCandidateBehavior",
        &intake_ci_proofs::CANDIDATE_BEHAVIOR_NATIVE,
    ),
    (
        "cockpit_verus_prelaunch_negative",
        "negativeUnrecordedPrelaunchRefusal",
        &PARALLEL_CANDIDATE_PRELAUNCH_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_withdrawn_close",
        "negativeWithdrawnCleanupWithoutConfirmedClose",
        &WITHDRAWN_ARCHIVE_CONFIRMED_CLOSE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_timeout_cleanup",
        "verificationRestartUnknownCleanup",
        &VERIFIED_TIMEOUT_CLEANUP,
    ),
    (
        "cockpit_verus_negative_timeout_wait",
        "verificationRestartMissingWait",
        &VERIFIED_TIMEOUT_WAIT,
    ),
    (
        "cockpit_verus_negative_ordinary_draft",
        "negativeMalformedCleanupDraft",
        &ORDINARY_CLEANUP_DRAFT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_ordinary_absence",
        "negativePartialOrUnauthorizedAbsence",
        &ORDINARY_CLEANUP_ABSENCE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_background_observation",
        "negativeHostedBackgroundObservation",
        &HOSTED_BACKGROUND_OBSERVATION,
    ),
    (
        "cockpit_verus_cleanup_budget_negative",
        "negativeExpiredCleanupObservation",
        &START_CLEANUP_BUDGET_NEGATIVE,
    ),
    (
        "cockpit_verus_cleanup_locked_namespace_negative",
        "negativeCleanupLockedNamespace",
        &START_CLEANUP_LOCKED_NAMESPACE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_handoff_subject",
        "historicalArtifactHandoffSubject",
        &HISTORICAL_ARTIFACT_HANDOFF_SUBJECT,
    ),
    (
        "cockpit_verus_negative_handoff_content",
        "historicalArtifactHandoffContent",
        &HISTORICAL_ARTIFACT_HANDOFF_CONTENT,
    ),
    (
        "cockpit_verus_negative_cli_shape_retirement",
        "negativePresentCliRetirement",
        &CLI_WORKFLOW_SHAPE_RETIREMENT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_managed_preflight_hold",
        "negativeManagedPreflightHold",
        &intake_ci_proofs::MANAGED_PREFLIGHT_HOLD,
    ),
    (
        "cockpit_verus_negative_prepared_retry_status",
        "negativePreparedStatusRetry",
        &PREPARED_RETRY_STATUS_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_prepared_retry_budget",
        "negativeRepeatedPreparedBudget",
        &PREPARED_RETRY_BUDGET_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_outcome_fallback",
        "negativeOutcomeNestedRecovery",
        &OUTCOME_PUBLICATION_OBSERVATION_NESTED_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_outcome_wait",
        "negativeOutcomeObservationMayWait",
        &OUTCOME_PUBLICATION_OBSERVATION_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_writer_retry",
        "negativeExhaustedWriterRetry",
        &LIFECYCLE_WRITER_ADMISSION_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_borrowed_action",
        "negativeBorrowedParallelAuthority",
        &PARALLEL_SLOT_BORROWED_ACTION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_acquire_recovers",
        "negativeParallelAcquisitionRepairsPending",
        &PARALLEL_SLOT_PENDING_RECOVERY_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_scope_held",
        "negativeScopeChangeUnderLease",
        &PARALLEL_SLOT_SCOPE_HELD_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_parallel_old_lease",
        "negativeDelayedOldLease",
        &PARALLEL_SLOT_OLD_LEASE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_slot_observation",
        "negativePartialSlotInventoryAsComplete",
        &PARALLEL_SLOT_QUARANTINE_OBSERVATION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_slot_duplicate",
        "negativeDuplicateSlot",
        &PARALLEL_SLOT_QUARANTINE_DUPLICATE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_slot_archive",
        "negativeQuarantinedSlotArchive",
        &PARALLEL_SLOT_QUARANTINE_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_runtime_terminal",
        "negativeRuntimeTerminalStatus",
        &COMPOSITION_RUNTIME_TERMINAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_reservation_balance",
        "negativeReservationBalance",
        &FULL_BUDGET_RESERVATION_BALANCE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_transaction",
        "negativeReceiptTransaction",
        &RECEIPT_TRANSACTION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_close_head_mismatch",
        "negativeMismatchedHead",
        &EXACT_REVIEW_CLOSE_MISMATCH_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_close_head",
        "negativeUnboundHead",
        &EXACT_REVIEW_CLOSE_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_upstream_cycle",
        "negativeUpstreamCycleScope",
        &UPSTREAM_DEPENDENCY_CYCLE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_cycle_scope",
        "negativeCycleScope",
        &DEPENDENCY_CYCLE_PROJECTION_ADDITIONAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_automatic_progress",
        "negativeAutomaticProgress",
        &PREPARED_START_PROGRESS_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_reachable_retry",
        "negativeReachableRetry",
        &PREPARED_START_REACHABLE_RETRY_NEGATIVE,
    ),
    (
        "cockpit_verus_recorded_snapshot_negative",
        "negativeRecordedSnapshot",
        &HOSTED_RECORDED_SNAPSHOT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_material_review_intent",
        "negativeMaterialReviewIntent",
        &MATERIAL_REVIEW_INTENT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_material_review_replaced_intent",
        "negativeMaterialReviewReplacedIntent",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/material_review_record.rs",
            positive: "material_review_record::committed_cleanup_requires_the_actual_precommit_intent_bytes",
            negative: "material_review_record::same_name_replacement_cannot_be_cleared_after_summary_commit",
            assertion: "assert(clear)",
        },
    ),
    (
        "cockpit_verus_negative_material_review_terminal",
        "negativeMaterialReviewTerminal",
        &MATERIAL_REVIEW_TERMINAL_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_scenario_duplicate_projection",
        "negativeScenarioDuplicateProjection",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/scenario_coverage_record.rs",
            positive: "scenario_coverage_record::exact_scenario_projection_has_the_same_names_and_row_count",
            negative: "scenario_coverage_record::duplicate_summary_rows_cannot_match_the_exact_contract_projection",
            assertion: "assert(exact)",
        },
    ),
    (
        "cockpit_verus_negative_scenario_missing_plan_field",
        "negativeScenarioMissingPlanField",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/scenario_coverage_record.rs",
            positive: "scenario_coverage_record::required_pending_scenario_needs_both_actual_plan_fields",
            negative: "scenario_coverage_record::missing_verification_plan_cannot_count_as_a_planned_required_scenario",
            assertion: "assert(!missing)",
        },
    ),
    (
        "cockpit_verus_negative_scenario_missing_material",
        "negativeScenarioMissingMaterial",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/scenario_coverage_record.rs",
            positive: "scenario_coverage_record::verified_and_inapplicable_status_require_actual_material",
            negative: "scenario_coverage_record::empty_evidence_or_reason_cannot_support_terminal_status",
            assertion: "assert(!missing_evidence.0 || !missing_reason.1)",
        },
    ),
    (
        "cockpit_verus_negative_scenario_completion",
        "negativeScenarioCompletion",
        &SCENARIO_COVERAGE_COMPLETION_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_scenario_plan",
        "negativeScenarioPlan",
        &SCENARIO_COVERAGE_PLAN_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_evidence_phase",
        "negativeEvidencePhase",
        &EVIDENCE_CLASS_PHASE_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_mixed_receipt",
        "negativeMixedReceipt",
        &MIXED_GOVERNANCE_FOREIGN_RECEIPT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_other_logical_resource",
        "negativeOtherLogicalResource",
        &LOGICAL_RETIREMENT_OTHER_SUBJECT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_marker_assignment",
        "negativeRetiredAssignment",
        &LOGICAL_RETIREMENT_MARKER_ASSIGNMENT_NEGATIVE,
    ),
    (
        "cockpit_verus_negative_handoff_snapshot_roster",
        "negativeHandoffSnapshotRoster",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/historical_artifact_handoff.rs",
            positive: "historical_artifact_handoff::historical_finish_snapshot_requires_exactly_four_distinct_named_payloads",
            negative: "historical_artifact_handoff::duplicate_or_extra_snapshot_slot_cannot_bind_historical_finish",
            assertion: "assert(duplicate.is_some() || extra.is_some() || missing.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_historical_copy_bound",
        "negativeHistoricalCopyBound",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/historical_object_projection.rs",
            positive: "historical_object_projection::copied_byte_count_must_not_overflow_or_exceed_opened_object_size",
            negative: "historical_object_projection::grown_or_wrapped_object_copy_cannot_be_accepted",
            assertion: "assert(grown.is_some() || wrapped.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_historical_copy_changed_metadata",
        "negativeHistoricalCopyChangedMetadata",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/historical_object_projection.rs",
            positive: "historical_object_projection::completed_copy_requires_exact_opened_size_and_current_metadata",
            negative: "historical_object_projection::short_copy_or_changed_metadata_cannot_complete_projection",
            assertion: "assert(short || grown || changed)",
        },
    ),
    (
        "cockpit_verus_negative_archive_impossible_cardinality",
        "negativeArchiveImpossibleCardinality",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/ordinary_archive_manifest_shape.rs",
            positive: "ordinary_archive_manifest_shape::actual_manifest_shape_binds_key_count_and_optional_origin_version",
            negative: "ordinary_archive_manifest_shape::fewer_rows_than_required_cannot_be_an_exact_archive_shape",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_archive_foreign_key",
        "negativeArchiveForeignKey",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/ordinary_archive_manifest_shape.rs",
            positive: "ordinary_archive_manifest_shape::accepted_manifest_has_only_the_exact_base_and_named_optional_keys",
            negative: "ordinary_archive_manifest_shape::same_cardinality_substituted_key_cannot_be_accepted",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_untyped_retry_identity",
        "negativeUntypedRetryIdentity",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/finish_report_protection.rs",
            positive: "finish_report_protection::actual_consumed_retry_requires_typed_exact_current_evidence",
            negative: "finish_report_protection::equal_missing_snapshot_cannot_bind_consumed_retry",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_prior_binding",
        "negativePriorBinding",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/verification_restart.rs",
            positive: "verification_restart::prior_terminal_requires_exact_preparation_and_optional_dispatch",
            negative: "verification_restart::substituted_prior_runtime_or_commands_cannot_release",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_impact_digest_map",
        "negativeImpactDigestMap",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_impact_binding.rs",
            positive: "coordination_impact_binding::typed_impact_requires_exact_provider_subject_and_supplied_digest_map",
            negative: "coordination_impact_binding::a_supplied_nonempty_different_path_digest_map_must_not_be_admitted",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_missing_archived_approval_evidence",
        "negativeMissingArchivedApprovalEvidence",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/archived_recovery_decision_record.rs",
            positive: "archived_recovery_decision_record::archived_approval_readback_requires_exact_evidence_and_binding",
            negative: "archived_recovery_decision_record::missing_or_unicode_blank_approval_evidence_cannot_be_admitted",
            assertion: "assert(missing || blank)",
        },
    ),
    (
        "cockpit_verus_negative_archived_approval_substituted_binding",
        "negativeArchivedApprovalSubstitutedBinding",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/archived_recovery_decision_record.rs",
            positive: "archived_recovery_decision_record::archived_approval_readback_requires_exact_evidence_and_binding",
            negative: "archived_recovery_decision_record::substituted_whole_approval_binding_cannot_be_admitted",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_selected_foreign_destination",
        "negativeSelectedForeignDestination",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/selected_lineage_record.rs",
            positive: "selected_lineage_record::selected_lineage_whole_record_requires_two_exact_destination_observations",
            negative: "selected_lineage_record::foreign_or_unusable_selected_destination_cannot_be_replaced",
            assertion: "assert(matches!(foreign_route.1, Some(RecordRoute::Install)) || matches!(unusable_route.1, Some(RecordRoute::Install)))",
        },
    ),
    (
        "cockpit_verus_negative_batch_attempt_key",
        "negativeBatchAttemptKey",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/batch_outcome_record_route.rs",
            positive: "batch_outcome_record_route::exact_attempt_event_key",
            negative: "batch_outcome_record_route::a_foreign_attempt_key_cannot_supply_a_reserved_result",
            assertion: "assert(found.0 || found.1)",
        },
    ),
    (
        "cockpit_verus_negative_staged_delta_substitution",
        "negativeStagedDeltaSubstitution",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/isolated_staged_tree.rs",
            positive: "isolated_staged_tree::actual_tree_return_requires_exact_review_digest_and_one_raw_delta",
            negative: "isolated_staged_tree::another_raw_path_cannot_return_a_tree_with_the_same_index_and_review",
            assertion: "assert(exact_tree)",
        },
    ),
    (
        "cockpit_verus_negative_staged_index_substitution",
        "negativeStagedIndexSubstitution",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/isolated_staged_tree.rs",
            positive: "isolated_staged_tree::actual_tree_return_requires_exact_review_digest_and_one_raw_delta",
            negative: "isolated_staged_tree::another_index_digest_cannot_return_a_tree_with_the_same_delta_and_review",
            assertion: "assert(exact_tree)",
        },
    ),
    (
        "cockpit_verus_negative_snapshot_reordered_blobs",
        "negativeSnapshotReorderedBlobs",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/isolated_tree_snapshot.rs",
            positive: "isolated_tree_snapshot::actual_snapshot_requires_all_paths_and_ordered_hash_per_requested_entry",
            negative: "isolated_tree_snapshot::reordered_expected_blob_identities_cannot_be_accepted_as_exact_snapshot",
            assertion: "assert(verified)",
        },
    ),
    (
        "cockpit_verus_negative_snapshot_extra_path",
        "negativeSnapshotExtraPath",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/isolated_tree_snapshot.rs",
            positive: "isolated_tree_snapshot::actual_snapshot_requires_all_paths_and_ordered_hash_per_requested_entry",
            negative: "isolated_tree_snapshot::an_extra_path_cannot_be_accepted_even_with_exact_requested_blob_identity",
            assertion: "assert(verified)",
        },
    ),
    (
        "cockpit_verus_negative_snapshot_duplicate_path",
        "negativeSnapshotDuplicatePath",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/isolated_tree_snapshot.rs",
            positive: "isolated_tree_snapshot::actual_snapshot_requires_all_paths_and_ordered_hash_per_requested_entry",
            negative: "isolated_tree_snapshot::duplicate_path_cannot_claim_two_exact_blob_observations",
            assertion: "assert(verified)",
        },
    ),
    (
        "cockpit_verus_negative_final_authority_drift",
        "negativeFinalAuthorityDrift",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::final_authority_send_requires_rechecked_exact_source_and_configured_target",
            negative: "private_tested_revision::final_authority_drift_cannot_admit_any_send",
            assertion: "assert(target_drift || source_drift || config_drift)",
        },
    ),
    (
        "cockpit_verus_negative_final_transport_drift",
        "negativeFinalTransportDrift",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::final_authority_send_requires_rechecked_exact_source_and_configured_target",
            negative: "private_tested_revision::lost_bare_transport_cannot_admit_send_after_authority",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_private_head",
        "negativeWrongPrivateHead",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::actual_private_revision_requires_exact_head_tree_and_single_parent",
            negative: "private_tested_revision::wrong_head_cannot_admit_exact_tree_and_parent",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_private_tree",
        "negativeWrongPrivateTree",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::actual_private_revision_requires_exact_head_tree_and_single_parent",
            negative: "private_tested_revision::wrong_tree_cannot_admit_exact_head_and_parent",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_extra_private_parent",
        "negativeExtraPrivateParent",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::actual_private_revision_requires_exact_head_tree_and_single_parent",
            negative: "private_tested_revision::first_exact_parent_cannot_hide_an_additional_parent",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_final_checkout",
        "negativeWrongFinalCheckout",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::actual_final_commit_source_binds_three_checkout_paths_branch_and_head",
            negative: "private_tested_revision::matching_final_head_cannot_hide_another_git_directory",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_stale_private_head",
        "negativeStalePrivateHead",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::private_revision_return_requires_current_rechecked_head",
            negative: "private_tested_revision::a_changed_private_head_cannot_return_a_previously_valid_revision",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_send_target",
        "negativeWrongSendTarget",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::actual_local_send_requires_exact_prior_fetch_push_and_strict_time",
            negative: "private_tested_revision::different_configured_push_target_cannot_admit_exact_prior_and_deadline",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_send_prior",
        "negativeWrongSendPrior",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::actual_local_send_requires_exact_prior_fetch_push_and_strict_time",
            negative: "private_tested_revision::stale_remote_parent_cannot_admit_a_current_local_send",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_expired_send",
        "negativeExpiredSend",
        &ProofRegistration {
            path: "crates/cockpit-git/tests/formal/private_tested_revision.rs",
            positive: "private_tested_revision::actual_local_send_requires_exact_prior_fetch_push_and_strict_time",
            negative: "private_tested_revision::exactly_expired_send_cannot_admit_even_with_exact_target_and_parent",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_unsafe_gate_id",
        "negativeUnsafeGateId",
        &ProofRegistration {
            path: "crates/cockpit-cli/tests/formal/ordinary_prefix_failure_diagnostic.rs",
            positive: "ordinary_prefix_failure_diagnostic::safe_gate_id_bytes",
            negative: "ordinary_prefix_failure_diagnostic::unsafe_punctuation_cannot_be_a_gate_identifier",
            assertion: "assert(accepted)",
        },
    ),
    (
        "cockpit_verus_negative_typed_detection_boundary",
        "negativeTypedDetectionBoundary",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/managed_git_effect_boundary.rs",
            positive: "managed_git_effect_boundary::actual_callable_boundary_and_receipt_require_exact_host_operation_and_binding",
            negative: "managed_git_effect_boundary::audited_execution_cannot_commit_an_approved_protected_git_effect",
            assertion: "assert(decided is CheckAtProtectedBoundary)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_external_operation",
        "negativeWrongExternalOperation",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/managed_git_effect_receipt_binding.rs",
            positive: "managed_git_effect_receipt_binding::receipt_compares_actual_operation_and_binding_values",
            negative: "managed_git_effect_receipt_binding::another_operation_cannot_supply_the_exact_binding_receipt",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_negative_wrong_external_binding",
        "negativeWrongExternalBinding",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/managed_git_effect_receipt_binding.rs",
            positive: "managed_git_effect_receipt_binding::receipt_compares_actual_operation_and_binding_values",
            negative: "managed_git_effect_receipt_binding::another_binding_cannot_supply_the_exact_operation_receipt",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_negative_invalid_external_evidence",
        "negativeInvalidExternalEvidence",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/managed_git_effect_receipt_binding.rs",
            positive: "managed_git_effect_receipt_binding::exact_observed_receipt_returns_only_matching_canonical_evidence",
            negative: "managed_git_effect_receipt_binding::matching_operation_and_binding_cannot_return_malformed_evidence_digest",
            assertion: "assert(evidence.is_some())",
        },
    ),
    (
        "cockpit_verus_negative_missing_target",
        "negativeMissingTarget",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/composition_target_observation.rs",
            positive: "composition_target_observation::only_known_matching_target_can_authorize",
            negative: "composition_target_observation::missing_typed_target_cannot_authorize",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_exact_target",
        "negativeExactTarget",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/composition_target_observation.rs",
            positive: "composition_target_observation::only_known_matching_target_can_authorize",
            negative: "composition_target_observation::same_prefix_target_is_not_exact_target",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_status_hold",
        "negativeStatusHold",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/status_publication_observation.rs",
            positive: "status_publication_observation::classify_public_status",
            negative: "status_publication_observation::public_status_cannot_be_confused_with_pending_hint",
            assertion: "assert(result is Hold)",
        },
    ),
    (
        "cockpit_verus_negative_status_wait",
        "negativeStatusWait",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/status_publication_observation.rs",
            positive: "status_publication_observation::public_status_is_always_nonblocking_observation",
            negative: "status_publication_observation::public_status_cannot_select_blocking_lock",
            assertion: "assert(!try_only)",
        },
    ),
    (
        "cockpit_verus_negative_repository_context",
        "negativeRepositoryContext",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/final_dimensions_context.rs",
            positive: "final_dimensions_context::optional_expected_context_binds_each_actual_receipt_identity",
            negative: "final_dimensions_context::stale_repository_identity_cannot_be_current",
            assertion: "assert(!drift.0)",
        },
    ),
    (
        "cockpit_verus_negative_work_item_context",
        "negativeWorkItemContext",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/final_dimensions_context.rs",
            positive: "final_dimensions_context::optional_expected_context_binds_each_actual_receipt_identity",
            negative: "final_dimensions_context::stale_work_item_identity_cannot_be_current",
            assertion: "assert(!drift.1)",
        },
    ),
    (
        "cockpit_verus_negative_runtime_version_context",
        "negativeRuntimeVersionContext",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/final_dimensions_context.rs",
            positive: "final_dimensions_context::optional_expected_context_binds_each_actual_receipt_identity",
            negative: "final_dimensions_context::stale_runtime_version_cannot_be_current",
            assertion: "assert(!drift.2)",
        },
    ),
    (
        "cockpit_verus_negative_lineage_zero_epoch",
        "negativeLineageZeroEpoch",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/governance_rule_authority_lineage.rs",
            positive: "governance_rule_authority_lineage::exact_authority_lineage_is_required",
            negative: "governance_rule_authority_lineage::an_exact_snapshot_never_authorizes_the_zero_epoch",
            assertion: "assert(matched)",
        },
    ),
    (
        "cockpit_verus_negative_branch_publication_review",
        "negativeBranchPublicationReview",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/branch_publication.rs",
            positive: "branch_publication::a_branch_publication_needs_every_current_condition",
            negative: "branch_publication::a_required_review_cannot_be_skipped",
            assertion: "assert(step is Admit)",
        },
    ),
    (
        "cockpit_verus_negative_branch_publication_denied",
        "negativeBranchPublicationDenied",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/branch_publication.rs",
            positive: "branch_publication::a_branch_publication_needs_every_current_condition",
            negative: "branch_publication::an_approval_cannot_override_a_denying_rule",
            assertion: "assert(step is Admit)",
        },
    ),
    (
        "cockpit_verus_negative_branch_publication_rules_removed",
        "negativeBranchPublicationRulesRemoved",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/branch_publication.rs",
            positive: "branch_publication::a_branch_publication_needs_every_current_condition",
            negative: "branch_publication::removed_rules_are_not_an_unrestricted_repository",
            assertion: "assert(step is Admit)",
        },
    ),
    (
        "cockpit_verus_negative_gate_admission_self_accepted",
        "negativeGateAdmissionSelfAccepted",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/gate_admission.rs",
            positive: "gate_admission::only_an_accepted_unique_witness_of_a_real_fact_is_admitted",
            negative: "gate_admission::a_gate_without_independent_acceptance_is_refused",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_gate_admission_unreplaced",
        "negativeGateAdmissionUnreplaced",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/gate_admission.rs",
            positive: "gate_admission::only_an_accepted_unique_witness_of_a_real_fact_is_admitted",
            negative: "gate_admission::a_gate_cannot_be_removed_without_a_replacement",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_gate_admission_unproven_rule",
        "negativeGateAdmissionUnprovenRule",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/gate_admission.rs",
            positive: "gate_admission::only_an_accepted_unique_witness_of_a_real_fact_is_admitted",
            negative: "gate_admission::an_unproven_pure_rule_is_refused",
            assertion: "assert(result)",
        },
    ),
    (
        "cockpit_verus_negative_gate_admission_unplanned",
        "negativeGateAdmissionUnplanned",
        &ProofRegistration {
            path: "crates/cockpit-verification/tests/formal/gate_admission.rs",
            positive: "gate_admission::only_an_accepted_unique_witness_of_a_real_fact_is_admitted",
            negative: "gate_admission::an_unnamed_change_is_refused",
            assertion: "assert(result)",
        },
    ),
    (
        "cockpit_verus_negative_executable_link_outward",
        "negativeExecutableLinkOutward",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/executable_link.rs",
            positive: "executable_link::a_link_never_crosses_the_boundary_unconfirmed",
            negative: "executable_link::a_repository_link_cannot_reach_an_uninstalled_file",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_rule_change_unapproved",
        "negativeRuleChangeUnapproved",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/governance_rule_change.rs",
            positive: "governance_rule_change::a_rule_change_requires_its_own_approval",
            negative: "governance_rule_change::an_unapproved_rule_change_cannot_be_permitted",
            assertion: "assert(permitted)",
        },
    ),
    (
        "cockpit_verus_negative_rule_change_budget",
        "negativeRuleChangeBudget",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/governance_rule_change.rs",
            positive: "governance_rule_change::a_rule_change_requires_its_own_approval",
            negative: "governance_rule_change::a_relaxed_budget_cannot_be_permitted_unapproved",
            assertion: "assert(permitted)",
        },
    ),
    (
        "cockpit_verus_negative_rule_change_rejected",
        "negativeRuleChangeRejected",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/governance_rule_change.rs",
            positive: "governance_rule_change::a_rule_change_requires_its_own_approval",
            negative: "governance_rule_change::a_rejected_rule_change_cannot_be_permitted",
            assertion: "assert(permitted)",
        },
    ),
    (
        "cockpit_verus_negative_governance_rule_digest_suffix",
        "negativeGovernanceRuleDigestSuffix",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/governance_rule_change.rs",
            positive: "governance_rule_change::requires_current_reviewed_rule_facts",
            negative: "governance_rule_change::any_changed_digest_suffix_cannot_authorize_a_rule_write",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_object_binding_digest_suffix",
        "negativeObjectBindingDigestSuffix",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/object_execution.rs",
            positive: "object_execution::exact_current_effect_and_review_must_agree",
            negative: "object_execution::any_changed_object_binding_digest_suffix_cannot_permit_exact",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_object_rule_digest_suffix",
        "negativeObjectRuleDigestSuffix",
        &ProofRegistration {
            path: "crates/cockpit-core/tests/formal/object_execution.rs",
            positive: "object_execution::exact_current_effect_and_review_must_agree",
            negative: "object_execution::any_changed_object_rule_digest_suffix_cannot_permit_exact",
            assertion: "assert(admitted)",
        },
    ),
    (
        "cockpit_verus_negative_registration_nested_declaration",
        "negativeRegistrationNestedDeclaration",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_registration_route.rs",
            positive: "coordination_registration_route::typed_registration_requires_full_replay_or_new_generation",
            negative: "coordination_registration_route::changed_nested_target_cannot_replay_same_generation",
            assertion: "assert(route.0 || route.1)",
        },
    ),
    (
        "cockpit_verus_negative_registration_environment_observation",
        "negativeRegistrationEnvironmentObservation",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_registration_route.rs",
            positive: "coordination_registration_route::typed_registration_requires_full_replay_or_new_generation",
            negative: "coordination_registration_route::changed_environment_inputs_cannot_replay_same_generation",
            assertion: "assert(route.0 || route.1)",
        },
    ),
    (
        "cockpit_verus_negative_recovery_consumer_identity",
        "negativeRecoveryConsumerIdentity",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_recovery_binding.rs",
            positive: "coordination_recovery_binding::exact_event_and_current_consumer_required_for_recovery",
            negative: "coordination_recovery_binding::same_prefix_foreign_consumer_cannot_write_recovery",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_recovery_repository_identity",
        "negativeRecoveryRepositoryIdentity",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/coordination_recovery_binding.rs",
            positive: "coordination_recovery_binding::exact_event_and_current_consumer_required_for_recovery",
            negative: "coordination_recovery_binding::same_prefix_foreign_repository_cannot_write_recovery",
            assertion: "assert(allowed)",
        },
    ),
    (
        "cockpit_verus_negative_successor_full_observation",
        "negativeSuccessorFullObservation",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/successor_projection_member.rs",
            positive: "successor_projection_member::successor_projection_resumes_without_replacing_a_foreign_member",
            negative: "successor_projection_member::same_prefix_foreign_member_cannot_publish",
            assertion: "assert(route.0 || route.1)",
        },
    ),
    (
        "cockpit_verus_negative_outcome_status_hint_hold",
        "negativeOutcomeStatusHintHold",
        &ProofRegistration {
            path: "crates/cockpit-repository/tests/formal/outcome_publication_observation.rs",
            positive: "outcome_publication_observation::plain_outcome_and_nested_read_only_fallback_never_recover",
            negative: "outcome_publication_observation::inherited_pending_status_hint_cannot_hold_public_outcome",
            assertion: "assert(matches!(result, PublicationStartup::Hold))",
        },
    ),
    (
        "cockpit_verus_negative_retention_removed",
        "negativeRetentionRemoved",
        &ProofRegistration {
            path: DRAFT.path,
            positive: "project_rule_draft::retains_rule",
            negative: "project_rule_draft::a_removed_rule_is_retained",
            assertion: "assert(removed_kept)",
        },
    ),
    (
        "cockpit_verus_negative_retention_weakened",
        "negativeRetentionWeakened",
        &ProofRegistration {
            path: DRAFT.path,
            positive: "project_rule_draft::retains_rule",
            negative: "project_rule_draft::a_weakened_rule_is_retained",
            assertion: "assert(weakened_kept)",
        },
    ),
];

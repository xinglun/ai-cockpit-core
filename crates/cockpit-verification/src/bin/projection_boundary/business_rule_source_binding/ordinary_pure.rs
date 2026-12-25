use super::Binding;

pub(super) const BINDINGS: &[Binding] = &[
    Binding {
        path: "crates/cockpit-repository/tests/final_dimensions_context_identity.rs",
        anchors: &["rule"],
        digest: "abceb64cd3bec3e0029419ba1035a0f0b0497a55d58ad60a0c75dd762903eba2",
    },
    Binding {
        path: "crates/cockpit-repository/src/test_finding_review.rs",
        anchors: &[
            "struct:TestFindingItem",
            "struct:TestFindingPlan",
            "use:cockpit_core",
        ],
        digest: "717faa872aa6800c9ff77ca5a0ffed39a10a91132aec63a88aee6d490df4bde2",
    },
    Binding {
        path: "crates/cockpit-repository/src/lib.rs",
        anchors: &["mod:test_finding_review", "use:test_finding_review"],
        digest: "688ceac92a99a64b8cf13221e1006a05e57825a10771490195e2ecacb9f988d4",
    },
    Binding {
        path: "crates/cockpit-repository/tests/test_finding_plan_identity.rs",
        anchors: &["rule"],
        digest: "558543e969aa5ed49ac8b053cec0d832728c0d0a2bbb2fda3cbc6cdf0aaa8ff8",
    },
    Binding {
        path: "crates/cockpit-repository/tests/support/test_finding_plan_identity_fields.rs",
        anchors: &["rule"],
        digest: "3a85ead404c4a6e8f453d5baeaa40818b789acd22cd7a60c27ffd056030eb9b0",
    },
    Binding {
        path: "crates/cockpit-repository/tests/formal/test_finding_plan_identity.rs",
        anchors: &["rule"],
        digest: "23c1580d123533906ca79dcd2d012e9e6b37d0fec3eee1953e6e1e01f50aed0e",
    },
    Binding {
        path: "crates/cockpit-repository/src/governance_controls.rs",
        anchors: &[
            "mod:intent_alignment_control_rule",
            "use:intent_alignment_control_rule",
            "mod:intent_alignment_raw",
            "fn:validate_intent_alignment_values",
        ],
        digest: "57719801a9eeecfba953e3e444221e4ad7db04bd86a42b762de9b8ec939ae7a0",
    },
    Binding {
        path: "crates/cockpit-repository/src/intent_alignment_raw.rs",
        anchors: &["rule"],
        digest: "ba2989935576048698fce59380a501c0f84ade4e43040f531e93db051f32621b",
    },
    Binding {
        path: "crates/cockpit-repository/src/intent_alignment_raw_rule.rs",
        anchors: &["rule"],
        digest: "2e92ec5750c5892ed6dc7113700837e59f53c7b82c30de8199355a3110475694",
    },
    Binding {
        path: "crates/cockpit-repository/tests/common/intent_alignment_scalar_model.rs",
        anchors: &["rule"],
        digest: "a011dfd7ca07300274a41d4cfc8507580cfb4cdb98d267f4c9a3a310ed83d6f9",
    },
    Binding {
        path: "crates/cockpit-repository/src/intent_alignment_control_rule.rs",
        anchors: &["rule"],
        digest: "2c87331153fd61ee5bd9b10ff225201602197421ead19d4edeb9a4d429f8b4bf",
    },
    Binding {
        path: "crates/cockpit-release/src/published_predecessor/mod.rs",
        anchors: &["mod:version_rule", "mod:version_parser", "fn:version"],
        digest: "e200253ffb6c31a2e3efbdcc358194f30db69e58dc5ac70bf38caa470f868581",
    },
    Binding {
        path: "crates/cockpit-release/src/published_predecessor/version_rule.rs",
        anchors: &["rule"],
        digest: "77dc553eb9905ea36a811c135129399f4a3a6567f7aff2663385726879c0375a",
    },
    Binding {
        path: "crates/cockpit-release/src/published_predecessor/version_parser.rs",
        anchors: &["rule"],
        digest: "829ec95f910af2fb9a83df2ba2a6c23d53080cfae9f832a5ae5f8e6d9103768c",
    },
    Binding {
        path: "crates/cockpit-protocol/src/lib.rs",
        anchors: &[
            "mod:verification_environment_prefix_rule",
            "mod:verification_environment_prefix",
            "use:verification_environment_prefix",
            "fn:parse_verification_argv",
        ],
        digest: "893465ff50c970431d2a1fe87060b8cbb2a0e64bdbe153771aca476a690d3819",
    },
    Binding {
        path: "crates/cockpit-verification/src/incremental_impact.rs",
        anchors: &[
            "mod:verified_no_change_rule",
            "use:verified_no_change_rule",
            "fn:native_snapshot_byte_eq",
            "fn:native_snapshot_paths_empty",
            "method:DevelopmentImpactReceipt::derive",
            "method:DevelopmentImpactReceipt::is_verified_no_change",
        ],
        digest: "fc298fc1c6fdbbe8ee8dd0c5b4edca7caba0e47f4d0796915e70a7b0a0211549",
    },
    Binding {
        path: "crates/cockpit-verification/src/incremental_impact/verified_no_change_rule.rs",
        anchors: &["rule"],
        digest: "aae9121a0895e1fab64934f6326bc6c7abea75b6479e0db4f7094fa5f15cdd7a",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs",
        anchors: &["rule"],
        digest: "fa09619b3f4be206c21ebe872fa79eff936e4cb9a7ade4f4f8e79937b7712fb2",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
        anchors: &[
            "mod:supervisor_registration_name_rule",
            "fn:portable_supervisor_digest_component",
            "mod:supervisor_registration_name_tests",
        ],
        digest: "b5b291d6d6dc36b3b911e5ac55a9b0b5e40cb2b76b37ef32ef019ecebb63b5ed",
    },
    Binding {
        path: "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_tests.rs",
        anchors: &["fn:portable_digest_sequence_matches_original_byte_to_char_mapping"],
        digest: "afd70c1d1fbebd94f093da3b2bcd1dd1537de0390a38550fad3c95b2a30c1e64",
    },
    Binding {
        path: "crates/cockpit-cli/src/dependency_audit_verdict.rs",
        anchors: &["rule"],
        digest: "619a98a667b36832634bf9b41bab418021faa0c6aaf27c0294c679e6afbb596e",
    },
    Binding {
        path: "crates/cockpit-cli/src/dependency_audit.rs",
        anchors: &[
            "struct:AuditReport",
            "struct:AdvisoryDatabase",
            "struct:Vulnerabilities",
            "fn:classify_scan",
        ],
        digest: "e228f7527f509c708151aa23747ed4998b3c6480b8a0e630d4215b1c67724f6d",
    },
    Binding {
        path: "crates/cockpit-core/src/file_size_exit_rule.rs",
        anchors: &["rule"],
        digest: "89864b220adb5f67be02ad0705dbf90aeb360aedd0c39532918e801ff9562f68",
    },
    Binding {
        path: "crates/cockpit-core/src/core_source_file_budget.rs",
        anchors: &[
            "const:IDENTITY_PATHS",
            "fn:is_committed_core_source",
            "fn:requires_core_size_policy",
        ],
        digest: "94bdd6af80f8655d82df387abb58a2f40a6b79bb05fe4302454abcfa2836d678",
    },
    Binding {
        path: "crates/cockpit-cli/src/first_party_script_policy.rs",
        anchors: &["fn:is_core_source", "fn:regular_source"],
        digest: "8a55ca8781b4c4cfe49df2c4a56b82f987a6445a9eccc7648bacae3f97223ac5",
    },
    Binding {
        path: "crates/cockpit-repository/src/execution_checklist_preparation_rule.rs",
        anchors: &["rule"],
        digest: "20a63d3ccfeaa1e0122233baceab072285520f89a9a12723280dc032557cfdec",
    },
    Binding {
        path: "crates/cockpit-repository/src/execution_checklist_gate_preparation.rs",
        anchors: &["fn:observe_gate_preparation"],
        digest: "003b9591a5e6cc468d59813b2d7af7f640fff7c085554a54c4b68c3de12968e0",
    },
    Binding {
        path: "crates/cockpit-git/src/bounded_process/terminal_pipe_deadline_rule.rs",
        anchors: &["rule"],
        digest: "85624e765e64466d3b0f966eb09a16fed0f9a72a400a275d62d80e71ee34a5f4",
    },
    Binding {
        path: "crates/cockpit-git/src/bounded_process.rs",
        anchors: &[
            "fn:completed_at_pipe_deadline",
            "fn:streams_completed_by_deadline",
        ],
        digest: "20034db47b0308908969cb60816b5b919d3c23a80106311a843c1038e1137a02",
    },
];

#[cfg(test)]
mod tests {
    use super::super::{digest, validate};
    use super::BINDINGS;
    use std::{fs, path::Path};

    #[test]
    fn pure_final_dimensions_context_identity_rejects_parse_valid_omissions() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        let path = "crates/cockpit-repository/tests/final_dimensions_context_identity.rs";
        let binding = BINDINGS
            .iter()
            .find(|binding| binding.path == path)
            .unwrap();
        let source = fs::read_to_string(repo.join(path)).unwrap();
        assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
        for (before, after) in [
            ("&value.runtime_digest\n", "&value.summary_digest\n"),
            (
                "runtime.runtime_digest.as_str() != value.runtime_digest.as_str()",
                "false",
            ),
            (
                "std::iter::once(None).chain(runtime_contexts.iter().map(Some))",
                "std::iter::once(None)",
            ),
        ] {
            assert_eq!(source.matches(before).count(), 1, "{path}: {before}");
            let altered = source.replacen(before, after, 1);
            assert!(syn::parse_file(&altered).is_ok());
            assert_ne!(digest(&altered, binding.anchors).unwrap(), binding.digest);
        }
    }

    #[test]
    fn pure_test_finding_identity_sources_reject_parse_valid_omissions() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-repository/src/test_finding_review.rs",
                "pub struct TestFindingPlan {\n    pub schema_version: u32,",
                "pub struct TestFindingPlan {\n    pub schema_version: u64,",
            ),
            (
                "crates/cockpit-repository/src/test_finding_review.rs",
                "pub struct TestFindingItem {\n    pub path: String,",
                "pub struct TestFindingItem {\n    pub path: Option<String>,",
            ),
            (
                "crates/cockpit-repository/src/test_finding_review.rs",
                "    pub scanner_digest: Digest,\n    pub findings: Vec<TestFindingItem>,",
                "    pub findings: Vec<TestFindingItem>,\n    pub scanner_digest: Digest,",
            ),
            (
                "crates/cockpit-repository/tests/support/test_finding_plan_identity_fields.rs",
                "&& $eq!($a.scanner_digest, $b.scanner_digest)",
                "&& true",
            ),
            (
                "crates/cockpit-repository/tests/test_finding_plan_identity.rs",
                "let _: &Digest = scanner_digest;",
                "let _ = scanner_digest;",
            ),
            (
                "crates/cockpit-repository/tests/test_finding_plan_identity.rs",
                "assert_eq!(exact_plan_fields!(native_eq, a, b), a == b, \"{case}\");",
                "assert_eq!(a == b, a == b, \"{case}\");",
            ),
            (
                "crates/cockpit-repository/tests/formal/test_finding_plan_identity.rs",
                "scanner_digest:Seq<u8>, findings:Seq<FindingData>",
                "scanner_digest:u64, findings:Seq<FindingData>",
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
    fn pure_intent_raw_sources_reject_parse_valid_omissions() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-repository/src/governance_controls.rs",
                "match intent_alignment_raw::validate_raw_record(",
                "match alternate_raw_validator(",
            ),
            (
                "crates/cockpit-repository/src/intent_alignment_raw.rs",
                "raw.is_some_and(|text| !text.trim().is_empty())",
                "true",
            ),
            (
                "crates/cockpit-repository/src/intent_alignment_raw_rule.rs",
                "if $items.is_empty() { return false; }",
                "if false { return false; }",
            ),
            (
                "crates/cockpit-repository/src/intent_alignment_raw_rule.rs",
                "if !intent_nonblank(raw_item_chars(&$items[$i])) {",
                "if false {",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1);
            let altered = source.replacen(before, after, 1);
            assert!(syn::parse_file(&altered).is_ok());
            assert_ne!(digest(&altered, binding.anchors).unwrap(), binding.digest);
        }
    }

    #[test]
    fn pure_predecessor_grammar_sources_reject_parse_valid_omissions() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-release/src/published_predecessor/mod.rs",
                "version_parser::version(tag)",
                "Some([0, 0, 0])",
            ),
            (
                "crates/cockpit-release/src/published_predecessor/version_parser.rs",
                "predecessor_version_array!(tag_version(tag.as_bytes()))",
                "Some([0, 0, 0])",
            ),
            (
                "crates/cockpit-release/src/published_predecessor/version_rule.rs",
                "if $next_value > u64::MAX as u128 {",
                "if false {",
            ),
            (
                "crates/cockpit-release/src/published_predecessor/version_rule.rs",
                "if $k != $bytes.len() {",
                "if false {",
            ),
            (
                "crates/cockpit-release/src/published_predecessor/version_rule.rs",
                "matches!(byte, b'0'..=b'9')",
                "true",
            ),
        ] {
            let binding = BINDINGS
                .iter()
                .find(|binding| binding.path == path)
                .unwrap();
            let source = fs::read_to_string(repo.join(path)).unwrap();
            assert_eq!(digest(&source, binding.anchors).unwrap(), binding.digest);
            assert_eq!(source.matches(before).count(), 1);
            let altered = source.replacen(before, after, 1);
            assert!(syn::parse_file(&altered).is_ok());
            assert_ne!(digest(&altered, binding.anchors).unwrap(), binding.digest);
        }
    }

    #[test]
    fn typed_ordinary_rule_producers_reject_parse_valid_omissions() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate(&repo).unwrap();
        for (path, before, after) in [
            (
                "crates/cockpit-verification/src/incremental_impact.rs",
                "fn native_snapshot_paths_empty(paths: &[ChangedPath]) -> bool {\n    paths.is_empty()\n}",
                "fn native_snapshot_paths_empty(paths: &[ChangedPath]) -> bool {\n    true\n}",
            ),
            (
                "crates/cockpit-verification/src/incremental_impact/verified_no_change_rule.rs",
                "$equal($base, $head), $empty($changed_paths); observed",
                "$equal($base, $head), true; observed",
            ),
            (
                "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs",
                "$output.push($convert(portable_supervisor_digest_byte!($bytes[$index])));",
                "let _ = $convert(portable_supervisor_digest_byte!($bytes[$index]));",
            ),
            (
                "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_rule.rs",
                "$bytes[$index]",
                "$bytes[0]",
            ),
            (
                "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
                "let bytes = digest.as_bytes();",
                "let bytes = b\"\";",
            ),
            (
                "crates/cockpit-repository/src/collaboration/composition_supervision/supervisor_registration_name_tests.rs",
                "for value in 0u16..=1023 {",
                "for value in 0u16..=1 {",
            ),
            (
                "crates/cockpit-cli/src/dependency_audit_verdict.rs",
                "report.database.advisory_count,",
                "findings.count,",
            ),
            (
                "crates/cockpit-cli/src/dependency_audit_verdict.rs",
                "findings.list.as_slice(),",
                "&[],",
            ),
            (
                "crates/cockpit-cli/src/dependency_audit.rs",
                "#[serde(rename = \"advisory-count\")]",
                "#[serde(rename = \"advisory_count\")]",
            ),
            (
                "crates/cockpit-cli/src/dependency_audit.rs",
                "match dependency_audit_report_verdict!(report, output.status.code())",
                "match dependency_audit_report_verdict!(report, Some(0))",
            ),
            (
                "crates/cockpit-core/src/file_size_exit_rule.rs",
                "($observer)(($paths)[1])",
                "($observer)(($paths)[0])",
            ),
            (
                "crates/cockpit-core/src/core_source_file_budget.rs",
                "core_identity_observed!(IDENTITY_PATHS, has_regular_path)",
                "core_identity_observed!(IDENTITY_PATHS, |_| true)",
            ),
            (
                "crates/cockpit-cli/src/first_party_script_policy.rs",
                "tree.get(path.as_bytes()).is_some_and(regular_source)",
                "tree.contains_key(path.as_bytes())",
            ),
            (
                "crates/cockpit-cli/src/first_party_script_policy.rs",
                "matches!(entry.mode.as_str(), \"100644\" | \"100755\")",
                "matches!(entry.mode.as_str(), \"100644\")",
            ),
            (
                "crates/cockpit-repository/src/execution_checklist_preparation_rule.rs",
                "$manifest_in_scope || $help.is_some() || $regression_count != 0",
                "$manifest_in_scope || $help.is_some()",
            ),
            (
                "crates/cockpit-repository/src/execution_checklist_gate_preparation.rs",
                "return if missing_manifest_unavailable_from_catalog!",
                "return if missing_manifest_unavailable!",
            ),
            (
                "crates/cockpit-git/src/bounded_process/terminal_pipe_deadline_rule.rs",
                "stdout <= $deadline && stderr <= $deadline",
                "stdout <= $deadline",
            ),
            (
                "crates/cockpit-git/src/bounded_process.rs",
                "both_stream_eofs_by_deadline!(stdout_eof, stderr_eof, deadline)",
                "both_stream_eofs_by_deadline!(stdout_eof, stdout_eof, deadline)",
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
}

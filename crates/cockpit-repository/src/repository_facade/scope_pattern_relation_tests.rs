use super::{
    ScopeRelation, declared_scope_allows_path, scope_pattern_matches_path, scope_pattern_relation,
    scope_requires_documentation_projection,
};

const RECEIPT_PATTERN: &str = ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.*.json";

#[test]
fn single_component_filename_pattern_matches_exact_digest_receipts() {
    for digest in ["a".repeat(64), "b".repeat(64)] {
        let receipt = format!(".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.{digest}.json");
        assert_eq!(
            scope_pattern_matches_path(RECEIPT_PATTERN, &receipt),
            Some(true),
            "receipt path: {receipt}"
        );
    }
}

#[test]
fn single_component_filename_pattern_rejects_foreign_or_mismatched_paths() {
    for path in [
        ".ai/decisions/WI-OTHER.preflight-review.aaaaaaaa.json",
        ".ai/decisions/WI-TASK-AUTHORIZATION.xpreflight-review.aaaaaaaa.json",
        ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.toml",
        ".ai/other/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json",
        ".ai/decisions/nested/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json",
    ] {
        assert_eq!(
            scope_pattern_matches_path(RECEIPT_PATTERN, path),
            Some(false),
            "out-of-pattern path: {path}"
        );
    }
}

#[test]
fn star_is_limited_to_one_path_component() {
    assert_eq!(
        scope_pattern_matches_path("*", "directory/file.json"),
        Some(false)
    );
    assert_eq!(scope_pattern_matches_path("*", "file.json"), Some(true));
    assert_eq!(
        scope_pattern_matches_path("directory/*.json", "directory/nested/file.json"),
        Some(false)
    );
    assert_eq!(
        scope_pattern_matches_path("directory/*.json", "directory/file.json"),
        Some(true)
    );
    assert_eq!(
        scope_pattern_matches_path("**", "directory/nested/file.json"),
        Some(true)
    );
    assert_eq!(
        scope_pattern_relation("*", "directory/file.json"),
        ScopeRelation::Unknown,
        "pattern overlap stays separate from path membership"
    );
}

#[test]
fn unsafe_or_unsupported_patterns_remain_unknown() {
    for (pattern, path) in [
        (
            RECEIPT_PATTERN,
            "../.ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json",
        ),
        (
            RECEIPT_PATTERN,
            "/.ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json",
        ),
        (
            ".ai/**/preflight-review.*.json",
            ".ai/decisions/preflight-review.a.json",
        ),
        (
            ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.?.json",
            ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json",
        ),
        (
            ".ai/decisions/WI-*/preflight-review.*.json",
            ".ai/decisions/WI-TASK-AUTHORIZATION/preflight-review.a.json",
        ),
    ] {
        assert_eq!(
            scope_pattern_matches_path(pattern, path),
            None,
            "unsupported or unsafe membership: {pattern:?} ↔ {path:?}"
        );
    }
}

#[test]
fn an_out_of_scope_match_or_unknown_still_denies_membership() {
    let scope = vec![RECEIPT_PATTERN.to_owned()];
    let receipt = ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json";
    assert!(declared_scope_allows_path(&scope, &[], receipt));
    assert!(!declared_scope_allows_path(
        &scope,
        &[receipt.to_owned()],
        receipt
    ));
    assert!(!declared_scope_allows_path(
        &scope,
        &[".ai/**/preflight-review.*.json".to_owned()],
        receipt
    ));
}

#[test]
fn unrelated_code_scope_does_not_require_documentation_projection() {
    let scope = vec!["src/**/*.rs".to_owned()];
    let projections = vec!["docs/reference/commands.md".to_owned()];
    assert!(!scope_requires_documentation_projection(
        &scope,
        &projections
    ));
}

#[test]
fn unrelated_out_of_scope_prefix_does_not_block_receipt_membership() {
    let scope = vec![RECEIPT_PATTERN.to_owned()];
    let out_of_scope = vec!["other/**/*.rs".to_owned()];
    let receipt = ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.aaaaaaaa.json";
    assert!(declared_scope_allows_path(&scope, &out_of_scope, receipt));
}

#[test]
fn exact_paths_and_directory_prefix_patterns_keep_their_existing_meaning() {
    assert_eq!(
        scope_pattern_relation(
            "crates/cockpit-repository/**",
            "crates/cockpit-repository/src/lib.rs"
        ),
        ScopeRelation::Overlap
    );
    assert_eq!(
        scope_pattern_relation("docs/work-items/**", "crates/cockpit-repository/src/lib.rs"),
        ScopeRelation::Disjoint
    );
    assert_eq!(
        scope_pattern_relation("README.md", "src/lib.rs"),
        ScopeRelation::Disjoint
    );
    assert_eq!(
        scope_pattern_relation(
            "**",
            ".ai/decisions/WI-TASK-AUTHORIZATION.preflight-review.a.json"
        ),
        ScopeRelation::Overlap
    );
    assert_eq!(
        scope_pattern_matches_path(
            "crates/cockpit-repository/**",
            "crates/cockpit-repository/src/lib.rs"
        ),
        Some(true)
    );
    assert_eq!(
        scope_pattern_matches_path("docs/work-items/**", "crates/cockpit-repository/src/lib.rs"),
        Some(false)
    );
    assert_eq!(
        scope_pattern_matches_path("README.md", "README.md"),
        Some(true)
    );
    assert_eq!(
        scope_pattern_matches_path("README.md", "docs/reference.md"),
        Some(false)
    );
}

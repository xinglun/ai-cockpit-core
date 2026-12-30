use cockpit_git::{
    AddedLineOrigin, ChangeContentState, ChangeEvidence, ChangeKind, RepositorySnapshot,
};
use cockpit_repository::derive_governance_signals;
use std::path::PathBuf;

fn snapshot(changes: Vec<ChangeEvidence>) -> RepositorySnapshot {
    let files = changes.len();
    RepositorySnapshot {
        root: PathBuf::from("/tmp/repo"),
        git_root: PathBuf::from("/tmp/repo"),
        head: Some("0123456789abcdef0123456789abcdef01234567".into()),
        changed_paths: changes.iter().map(|change| change.path.clone()).collect(),
        change_evidence: changes,
        git_calls: 4,
        tree_digest: "sha256:tree".into(),
        diff_digest: "sha256:diff".into(),
        dependency_fingerprint: "sha256:dependencies".into(),
        files_read: files,
        files_hashed: files,
        bytes_read: 0,
        bytes_hashed: 0,
        source_tree_digest: None,
    }
}

fn deleted_test(path: &str) -> ChangeEvidence {
    ChangeEvidence {
        path: path.into(),
        kind: ChangeKind::Deleted,
        added_lines: vec![],
        added_line_origins: vec![],
        removed_lines: vec!["    assert_eq!(total, 1);".into()],
        after_text: None,
        content_state: ChangeContentState::Deleted,
    }
}

fn lowered_threshold() -> ChangeEvidence {
    ChangeEvidence {
        path: "pyproject.toml".into(),
        kind: ChangeKind::Modified,
        added_lines: vec!["fail_under = 70".into()],
        added_line_origins: vec![AddedLineOrigin {
            after_line: 1,
            hunk_index: 0,
        }],
        removed_lines: vec!["fail_under = 90".into()],
        after_text: Some("fail_under = 70".into()),
        content_state: ChangeContentState::Text,
    }
}

fn uninspectable(path: &str) -> ChangeEvidence {
    ChangeEvidence {
        path: path.into(),
        kind: ChangeKind::Modified,
        added_lines: vec![],
        added_line_origins: vec![],
        removed_lines: vec![],
        after_text: None,
        content_state: ChangeContentState::TooLarge,
    }
}

#[test]
fn findings_are_sorted_and_deduplicated_across_changes() {
    let assessment = derive_governance_signals(&snapshot(vec![
        deleted_test("tests/security.rs"),
        deleted_test("tests/limits.rs"),
        lowered_threshold(),
    ]));

    assert_eq!(
        assessment.findings,
        ["coverage_weakening", "test_weakening"]
    );
}

#[test]
fn unknowns_are_sorted_and_deduplicated_across_uninspectable_changes() {
    let assessment = derive_governance_signals(&snapshot(vec![
        uninspectable("tests/first.rs"),
        uninspectable("tests/second.rs"),
    ]));

    assert_eq!(
        assessment.unknowns,
        [
            "repository_material_inspection_unavailable",
            "test_weakening_inspection_unavailable",
        ]
    );
    assert!(assessment.findings.is_empty(), "{assessment:?}");
}

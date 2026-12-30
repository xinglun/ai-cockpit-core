use cockpit_verification::documentation_budget::{BudgetError, BudgetMode, check};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

// None is a directory. An empty regular file still has Some(bytes).
type Snapshot = BTreeMap<PathBuf, Option<Vec<u8>>>;

fn snapshot(root: &Path) -> Snapshot {
    let mut result = Snapshot::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for item in fs::read_dir(dir).unwrap() {
            let item = item.unwrap();
            let path = item.path();
            let kind = item.file_type().unwrap();
            let contents = if kind.is_dir() {
                pending.push(path.clone());
                None
            } else {
                assert!(kind.is_file());
                Some(fs::read(&path).unwrap())
            };
            result.insert(path.strip_prefix(root).unwrap().to_owned(), contents);
        }
    }
    result
}

const GENERATED: &str = ".ai/agent-interface.json";

fn fixture() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join(".ai")).unwrap();
    fs::write(root.join(GENERATED), b"{}").unwrap();
    fs::write(root.join("AGENTS.md"), b"fixture").unwrap();
    dir
}

fn at_size(total: usize) -> TempDir {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("agents/skills")).unwrap();
    fs::write(root.join(".ai/README.md"), b"").unwrap();
    fs::write(root.join("agents/skills/README.md"), b"").unwrap();
    let guide = "文档\r\nprovider\r\n";
    fs::write(root.join("agents/skills/ordinary-work-item.md"), guide).unwrap();
    fs::write(
        root.join("AGENTS.md"),
        vec![b'x'; total - guide.len() - b"{}".len()],
    )
    .unwrap();
    dir
}

fn assert_rule(dir: &TempDir, message: &str) {
    // The optional input is always present. No Git index query is needed.
    assert!(
        fs::symlink_metadata(dir.path().join(GENERATED))
            .unwrap()
            .is_file()
    );
    match check(dir.path(), BudgetMode::Runtime) {
        Err(BudgetError::Rule(actual)) => assert_eq!(actual, message),
        other => panic!("expected rule diagnostic {message:?}, got {other:?}"),
    }
}

#[test]
fn runtime_budget_keeps_root_local_byte_totals_and_partial_errors() {
    let a = at_size(13_248);
    let b = at_size(13_249);
    let before_a = snapshot(a.path());
    let before_b = snapshot(b.path());
    for (tree, expected) in [(&before_a, 13_248), (&before_b, 13_249)] {
        let files: Vec<_> = tree.values().flatten().collect();
        assert_eq!(files.len(), 5);
        assert_eq!(
            files.iter().map(|bytes| bytes.len()).sum::<usize>(),
            expected
        );
    }
    let at_limit = "ordinary guide contains conditional provider guidance";
    let over_limit = "ordinary default read set grew beyond the budget: 13249 > 13248";
    for (dir, message) in [(&a, at_limit), (&b, over_limit), (&a, at_limit)] {
        assert_rule(dir, message);
        assert_eq!(snapshot(a.path()), before_a);
        assert_eq!(snapshot(b.path()), before_b);
    }
}

#[test]
fn runtime_budget_preserves_first_required_observation_error() {
    let a = fixture();
    let b = fixture();
    fs::create_dir(a.path().join(".ai/README.md")).unwrap();
    fs::write(b.path().join(".ai/README.md"), b"ordinary").unwrap();
    let before_a = snapshot(a.path());
    let before_b = snapshot(b.path());
    for (dir, message) in [
        (&a, "read-set entry is not a regular file: .ai/README.md"),
        (
            &b,
            "required read-set entry is missing: agents/skills/README.md",
        ),
    ] {
        assert_rule(dir, message);
        assert_eq!(snapshot(a.path()), before_a);
        assert_eq!(snapshot(b.path()), before_b);
    }
}

use cockpit_verification::promotion_projection::{
    ProjectionReferences, planned_changes, projection_documents,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const ITEM: &str = "WI-700a-synthetic";

fn references(finalize: bool) -> ProjectionReferences {
    serde_json::from_value(json!({
        "workItemId": ITEM,
        "archive": "synthetic/archive.json",
        "verification": "synthetic/verification.json",
        "finalization": finalize.then_some("synthetic/finalization.json"),
        "close": "synthetic/close.json"
    }))
    .unwrap()
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = BTreeMap::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let bytes = if entry.file_type().unwrap().is_dir() {
                dirs.push(path.clone());
                None
            } else {
                Some(fs::read(&path).unwrap())
            };
            entries.insert(path, bytes);
        }
    }
    entries
}

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for dir in ["docs/work-items", "docs/reference"] {
        fs::create_dir_all(root.path().join(dir)).unwrap();
    }
    root
}

#[test]
fn pending_documents_keep_locale_and_input_bytes() {
    for finalize in [false, true] {
        let dir = fixture();
        let root = dir.path();
        let refs = references(finalize);
        let mut inputs = BTreeMap::new();
        let mut expected = BTreeMap::new();
        let (pending_final, header_final, row_final) = if finalize {
            (
                "; finalization `.ai/decisions/WI-700a-synthetic.finalize.json`",
                "terminalFinalization: synthetic/finalization.json\n",
                "; finalization `synthetic/finalization.json`",
            )
        } else {
            ("", "", "")
        };
        for (suffix, newline, body, pending, status, label) in [
            (
                "",
                "\n",
                "Notes",
                "In progress → Implemented after verified close",
                "Implemented",
                "terminal lifecycle",
            ),
            (
                ".zh-CN",
                "\r\n",
                "说明",
                "进行中 → 验证关闭后已实现",
                "已实现",
                "终态 lifecycle",
            ),
            (
                ".ja",
                "\r",
                "備考",
                "In progress → verified close 後 Implemented",
                "Implemented",
                "terminal lifecycle",
            ),
        ] {
            let item = format!("docs/work-items/{ITEM}{suffix}.md");
            let parity = format!("docs/reference/reference-parity{suffix}.md");
            let link = format!("[Work Item](../work-items/{ITEM}{suffix}.md)");
            let before = "| Earlier | Pending | unchanged |\n";
            let after = "| Later | Pending | unchanged |\n";
            let page = format!("---\nstatus: in_progress\nlastVerifiedBy: {ITEM}\n---\n{body}\n");
            let row = format!(
                "{before}| {ITEM} | {pending} | {link}; archive `.ai/work-items/archive/{ITEM}.contract.json`; \
                 verification `.ai/evidence/{ITEM}.verification.json`{pending_final}; close `.ai/decisions/{ITEM}.close.json` |\n{after}"
            );
            for (path, text) in [(&item, page), (&parity, row)] {
                fs::write(root.join(path), text.replace('\n', newline)).unwrap();
                inputs.insert(path.clone(), text);
            }
            expected.insert(item, format!(
                "---\nstatus: implemented\nlastVerifiedBy: {ITEM}\nterminalArchive: synthetic/archive.json\n\
                 terminalVerification: synthetic/verification.json\n{header_final}terminalDecision: synthetic/close.json\n---\n{body}\n"
            ));
            expected.insert(parity, format!(
                "{before}| {ITEM} | {status} | {link}; {label}: archive `synthetic/archive.json`; \
                 verification `synthetic/verification.json`{row_final}; close `synthetic/close.json`. |\n{after}"
            ));
        }
        let original = snapshot(root);
        let documents = projection_documents(root, &refs).unwrap();
        assert_eq!(snapshot(root), original);
        assert_eq!(documents.len(), 6);
        assert!(documents.keys().eq(expected.keys()));
        for (path, document) in documents {
            assert!(document.pending_matches, "{path}, finalize={finalize}");
            assert_eq!(document.current, inputs[&path], "{path}");
            assert_eq!(document.expected, expected[&path], "{path}");
        }
        assert_eq!(planned_changes(root, &refs).unwrap(), expected);
        assert_eq!(snapshot(root), original);
    }
}

#[test]
fn projection_preserves_first_input_error() {
    let dir = fixture();
    let root = dir.path();
    let refs = references(false);
    fs::write(
        root.join(format!("docs/work-items/{ITEM}.md")),
        format!("---\nstatus: in_progress\nlastVerifiedBy: {ITEM}\n---\nNotes\n"),
    )
    .unwrap();
    fs::write(
        root.join("docs/reference/reference-parity.md"),
        format!("| {ITEM} | Pending | details |\n"),
    )
    .unwrap();

    let check = |message: &str| {
        let original = snapshot(root);
        assert_eq!(
            projection_documents(root, &refs).err().as_deref(),
            Some(message)
        );
        assert_eq!(snapshot(root), original);
        assert_eq!(planned_changes(root, &refs).unwrap_err(), message);
        assert_eq!(snapshot(root), original);
    };
    let item = root.join(format!("docs/work-items/{ITEM}.zh-CN.md"));
    let parity = root.join("docs/reference/reference-parity.zh-CN.md");
    check(&format!(
        "{}: must be a regular non-symlink file",
        item.display()
    ));
    fs::write(item, "说明\n").unwrap();
    check(&format!(
        "{}: must be a regular non-symlink file",
        parity.display()
    ));
    fs::write(parity, "说明\n").unwrap();
    check("Work Item document frontmatter is missing");
}

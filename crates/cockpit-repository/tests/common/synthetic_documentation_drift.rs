use std::fs;

pub(crate) const WORK_ITEM: &str = "WI-990101-synthetic-status";

pub(crate) fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join(".ai")).unwrap();
    fs::write(
        root.path().join(".ai/project.json"),
        serde_json::to_vec(&serde_json::json!({
            "repositoryId": format!("sha256:{}", "9".repeat(64))
        }))
        .unwrap(),
    )
    .unwrap();
    fs::create_dir_all(root.path().join("docs/reference")).unwrap();
    fs::create_dir_all(root.path().join("docs/work-items")).unwrap();
    for (suffix, status) in [
        ("", "recovered"),
        (".ja", "recovered"),
        (".zh-CN", "implemented"),
    ] {
        fs::write(
            root.path()
                .join(format!("docs/reference/reference-parity{suffix}.md")),
            "# Synthetic parity fixture\n",
        )
        .unwrap();
        fs::write(
            root.path()
                .join(format!("docs/work-items/{WORK_ITEM}{suffix}.md")),
            format!("---\nworkItemId: {WORK_ITEM}\nstatus: {status}\n---\n"),
        )
        .unwrap();
    }
    root
}

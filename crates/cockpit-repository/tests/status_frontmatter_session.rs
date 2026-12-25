#[path = "common/synthetic_documentation_drift.rs"]
mod synthetic_documentation_drift;

use std::{fs, path::Path};
use synthetic_documentation_drift::fixture;

fn check(root: &Path) -> (i32, String) {
    match cockpit_repository::check_documentation_status_consistency(root) {
        Ok(()) => (0, String::new()),
        Err(diagnostic) => (1, diagnostic),
    }
}

#[test]
fn native_status_check_reads_translations_only_after_valid_english_id() {
    let root = fixture();
    let before = fs::read(
        root.path()
            .join("docs/work-items/WI-990101-synthetic-status.ja.md"),
    )
    .unwrap();
    let (exit_code, diagnostic) = check(root.path());
    assert_eq!(exit_code, 1);
    assert_eq!(
        diagnostic,
        "docs/work-items/WI-990101-synthetic-status.md: three-language status mismatch"
    );
    assert_eq!(
        fs::read(
            root.path()
                .join("docs/work-items/WI-990101-synthetic-status.ja.md")
        )
        .unwrap(),
        before,
        "native status checking is read-only"
    );

    let root = fixture();
    let english = root
        .path()
        .join("docs/work-items/WI-990101-synthetic-status.md");
    let text = fs::read_to_string(&english).unwrap();
    fs::write(
        &english,
        text.replace("workItemId: WI-990101-synthetic-status\n", ""),
    )
    .unwrap();
    for suffix in [".zh-CN", ".ja"] {
        fs::write(
            root.path().join(format!(
                "docs/work-items/WI-990101-synthetic-status{suffix}.md"
            )),
            [0xff, 0xfe],
        )
        .unwrap();
    }
    let (exit_code, diagnostic) = check(root.path());
    assert_eq!(exit_code, 0);
    assert!(diagnostic.is_empty());

    let root = fixture();
    let english = root
        .path()
        .join("docs/work-items/WI-990101-synthetic-status.md");
    let text = fs::read_to_string(&english).unwrap();
    fs::write(
        &english,
        text.replace(
            "workItemId: WI-990101-synthetic-status\n",
            "workItemId: not-a-work-item\n",
        ),
    )
    .unwrap();
    for suffix in [".zh-CN", ".ja"] {
        fs::write(
            root.path().join(format!(
                "docs/work-items/WI-990101-synthetic-status{suffix}.md"
            )),
            [0xff, 0xfe],
        )
        .unwrap();
    }
    let (exit_code, diagnostic) = check(root.path());
    assert_eq!(exit_code, 1);
    assert_eq!(
        diagnostic,
        "docs/work-items/WI-990101-synthetic-status.md: invalid workItemId not-a-work-item"
    );

    let root = fixture();
    for suffix in [".zh-CN", ".ja"] {
        fs::remove_file(root.path().join(format!(
            "docs/work-items/WI-990101-synthetic-status{suffix}.md"
        )))
        .unwrap();
    }
    let (exit_code, diagnostic) = check(root.path());
    assert_eq!(exit_code, 1);
    assert_eq!(
        diagnostic,
        concat!(
            "docs/work-items/WI-990101-synthetic-status.zh-CN.md: missing or malformed frontmatter\n",
            "docs/work-items/WI-990101-synthetic-status.ja.md: missing or malformed frontmatter",
        )
    );
}

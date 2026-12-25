#[path = "support/pending_parity_copy.rs"]
mod pending_parity_copy;

use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const LOCALES: [(&str, &str, &str); 3] = [
    ("reference-parity.md", "Implemented", "In progress"),
    ("reference-parity.zh-CN.md", "已实现", "进行中"),
    ("reference-parity.ja.md", "Implemented", "In progress"),
];

fn render(fixture: &Path) -> Output {
    let layout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/ci/fixtures/governance-integrity/parity_layout.json");
    Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__pending-parity-fixture-rows")
        .arg("--fixture")
        .arg(fixture)
        .arg("--layout")
        .arg(layout)
        .args(["--short-id", "WI-901"])
        .output()
        .unwrap()
}

fn fixture() -> tempfile::TempDir {
    let fixture = tempfile::tempdir().unwrap();
    let reference = fixture.path().join("docs/reference");
    fs::create_dir_all(&reference).unwrap();
    for (file, current, _) in LOCALES.into_iter().rev() {
        fs::write(
            reference.join(file),
            format!("before\r\n| WI-901 — rendering fixture | {current} | literal |\r\nafter\r\n"),
        )
        .unwrap();
    }
    fixture
}

#[test]
fn renders_three_locales_in_layout_order_with_exact_markdown() {
    let fixture = fixture();
    let output = render(fixture.path());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());
    let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
    let expected = LOCALES.map(|(file, _, pending)| {
        json!({
            "path": format!("docs/reference/{file}"),
            "row": format!("| WI-901 — rendering fixture | {pending} | literal |"),
            "markdown": "before\nafter\n",
        })
    });
    assert_eq!(actual, json!(expected));
}

#[test]
fn malformed_rows_fail_without_emitting_partial_json() {
    let fixture = fixture();
    let path = fixture.path().join("docs/reference/reference-parity.ja.md");
    let row = "| WI-901 — rendering fixture | Implemented | literal |\n";
    for text in [format!("{row}{row}"), row.replace("Implemented", "Unknown")] {
        fs::write(&path, text).unwrap();
        let output = render(fixture.path());
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("docs/reference/reference-parity.ja.md"),
            "{output:?}"
        );
    }
}

#[test]
fn native_pending_parity_copy_preserves_regular_tree_and_rejects_existing_destination() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source fixture");
    let destination = root.join("copied fixture");
    fs::create_dir_all(source.join("nested path")).unwrap();
    fs::write(source.join("nested path/receipt.json"), b"fixture bytes").unwrap();
    fs::write(source.join(".hidden"), b"hidden evidence").unwrap();
    pending_parity_copy::copy_fixture_tree(&source, &destination).unwrap();
    assert_eq!(
        fs::read(destination.join("nested path/receipt.json")).unwrap(),
        b"fixture bytes"
    );
    assert_eq!(
        fs::read(destination.join(".hidden")).unwrap(),
        b"hidden evidence"
    );
    assert!(pending_parity_copy::copy_fixture_tree(&source, &destination).is_err());
    assert_eq!(
        fs::read(destination.join(".hidden")).unwrap(),
        b"hidden evidence"
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(source.join(".hidden"), source.join("symlink")).unwrap();
        let failed = root.join("refused fixture");
        assert!(pending_parity_copy::copy_fixture_tree(&source, &failed).is_err());
        assert!(!failed.join("symlink").exists());
    }
}

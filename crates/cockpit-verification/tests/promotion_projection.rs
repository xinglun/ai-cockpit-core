use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

const ITEM: &str = "WI-700a-synthetic";

fn references() -> Value {
    json!({
        "workItemId": ITEM,
        "archive": "synthetic/archive.json",
        "verification": "synthetic/verification.json",
        "finalization": "synthetic/finalization.json",
        "close": "synthetic/close.json",
        "recovery": "synthetic/recovery.json",
    })
}

fn fixture(document: &str, parity: &str) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("docs/work-items")).unwrap();
    fs::create_dir_all(root.path().join("docs/reference")).unwrap();
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            root.path()
                .join(format!("docs/work-items/{ITEM}{suffix}.md")),
            document,
        )
        .unwrap();
        fs::write(
            root.path()
                .join(format!("docs/reference/reference-parity{suffix}.md")),
            parity,
        )
        .unwrap();
    }
    root
}

fn project(root: &Path, references: Value) -> Output {
    projection_request(root, "--promotion-projection", references)
}

fn projection_request(root: &Path, mode: &str, request: Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_cockpit-parity-inputs"))
        .arg(root)
        .arg(mode)
        .env("PATH", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    serde_json::to_writer(&mut stdin, &request).unwrap();
    stdin.flush().unwrap();
    drop(stdin);
    child.wait_with_output().unwrap()
}

#[test]
fn projects_all_three_languages_without_writing_documents() {
    let document = "---\r\nstatus: active\r\nlastVerifiedBy: pending\r\nterminalDecision: stale\r\n---\r\nbody\r\n";
    let row = "| WI-700a — example | Pending | details |";
    let root = fixture(document, row);
    let output = project(root.path(), references());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let projected: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(projected.as_object().unwrap().len(), 6);
    let snapshot = projection_request(root.path(), "--promotion-documents", references());
    assert!(snapshot.status.success(), "{snapshot:?}");
    let snapshot: Value = serde_json::from_slice(&snapshot.stdout).unwrap();
    assert_eq!(snapshot.as_object().unwrap().len(), 6);
    for (suffix, status) in [
        ("", "Implemented"),
        (".zh-CN", "已实现"),
        (".ja", "Implemented"),
    ] {
        let path = format!("docs/work-items/{ITEM}{suffix}.md");
        assert_eq!(snapshot[&path]["current"], document.replace("\r\n", "\n"));
        assert_eq!(snapshot[&path]["expected"], projected[&path]);
        assert_eq!(
            projected[&path],
            format!(
                "---\nstatus: implemented\nlastVerifiedBy: {ITEM}\nterminalArchive: synthetic/archive.json\nterminalVerification: synthetic/verification.json\nterminalFinalization: synthetic/finalization.json\nterminalDecision: synthetic/close.json\n---\nbody\n"
            )
        );
        assert_eq!(
            fs::read_to_string(root.path().join(path)).unwrap(),
            document
        );
        let path = format!("docs/reference/reference-parity{suffix}.md");
        assert_eq!(snapshot[&path]["current"], row);
        assert_eq!(snapshot[&path]["expected"], projected[&path]);
        let text = projected[&path].as_str().unwrap();
        assert!(text.starts_with(&format!("| WI-700a — example | {status} |")));
        assert!(text.contains(&format!("../work-items/{ITEM}{suffix}.md")));
        assert!(text.ends_with("recovery `synthetic/recovery.json`. |"));
        assert_eq!(fs::read_to_string(root.path().join(path)).unwrap(), row);
    }
}

#[test]
fn fails_on_incomplete_or_ambiguous_projection_without_partial_output() {
    let document = "---\nstatus: active\nlastVerifiedBy: pending\n---\n";
    let row = "| WI-700a | Pending | details |\n";
    let expected = [
        (
            document.replace("status: active", "status: active\nstatus: active"),
            row.to_owned(),
            Some("frontmatter status must appear exactly once"),
        ),
        (
            document.to_owned(),
            row.repeat(2),
            Some("expected exactly one parity row for WI-700a"),
        ),
        (
            document.to_owned(),
            row.replace("Pending", "Recovered"),
            Some("mixed recovery/retry parity row is missing retry evidence"),
        ),
    ];
    for (document, parity, expected) in expected {
        let root = fixture(&document, &parity);
        let output = project(root.path(), references());
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr).trim_end(),
            expected.unwrap()
        );
    }
    let root = fixture(document, row);
    let output = project(root.path(), Value::Null);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
}

#[test]
fn preserves_the_mixed_row_and_drops_an_obsolete_finalization_field() {
    let document =
        "---\nstatus: active\nlastVerifiedBy: pending\nterminalFinalization: stale\n---\n";
    let row = "| WI-700a | Pending | details |\n";
    let root = fixture(document, row);
    for (suffix, status) in [
        ("", "Recovered"),
        (".zh-CN", "已恢复"),
        (".ja", "Recovered"),
    ] {
        let parity = format!(
            "{row}| {ITEM} | {status} | [Work Item](../work-items/{ITEM}{suffix}.md); `synthetic/archive.json`; `synthetic/verification.json`; `synthetic/close.json`. |\n"
        );
        let relative = format!("docs/reference/reference-parity{suffix}.md");
        fs::write(root.path().join(relative), parity).unwrap();
    }
    let mut references = references();
    references["finalization"] = Value::Null;
    let output = project(root.path(), references);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let projected: Value = serde_json::from_slice(&output.stdout).unwrap();
    for suffix in ["", ".zh-CN", ".ja"] {
        let document = format!("docs/work-items/{ITEM}{suffix}.md");
        assert!(
            !projected[&document]
                .as_str()
                .unwrap()
                .contains("terminalFinalization")
        );
        let parity = format!("docs/reference/reference-parity{suffix}.md");
        assert_eq!(
            projected[&parity].as_str().unwrap(),
            fs::read_to_string(root.path().join(parity)).unwrap()
        );
    }
}

#[test]
fn parity_status_rows_preserve_legacy_locale_tokens_duplicates_and_missing_pages() {
    let repository = tempfile::tempdir().unwrap();
    let reference = repository.path().join("docs/reference");
    std::fs::create_dir_all(&reference).unwrap();
    std::fs::write(
        reference.join("reference-parity.md"),
        "| WI-12 — title | Implemented |\n| WI-12 | Recovered |\n| wi-20-example | Implemented + Recovered |\n| WI-29-İtem | Implemented |\n| WI-19—old | Implemented |\n",
    )
    .unwrap();
    std::fs::write(
        reference.join("reference-parity.zh-CN.md"),
        "| WI-12 | 已实现 |\n| WI-16a-sample | 进行中 → 关闭后实施 |\n",
    )
    .unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-parity-inputs"))
        .arg(repository.path())
        .arg("--status-rows")
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        status,
        serde_json::json!([
            {
                "WI-12": ["implemented", "implemented"],
                "WI-16a-sample": ["conditional"],
                "WI-19": ["implemented"],
                "WI-20-EXAMPLE": ["mixed"],
                "WI-29-İTEM": ["implemented"]
            },
            [
                "docs/reference/reference-parity.md: duplicate parity row for WI-12",
                "docs/reference/reference-parity.ja.md: parity document must be a regular file"
            ]
        ])
    );
}

#[test]
fn bounded_scope_classifier_decides_only_the_existing_docs_only_case() {
    let root = tempfile::tempdir().unwrap();
    let scope = [
        format!("docs/work-items/{ITEM}.md"),
        format!("docs/work-items/{ITEM}.zh-CN.md"),
        format!("docs/work-items/{ITEM}.ja.md"),
        "docs/reference/reference-parity.md".to_owned(),
        "docs/reference/reference-parity.zh-CN.md".to_owned(),
        "docs/reference/reference-parity.ja.md".to_owned(),
    ];
    let extra = |path: &str| {
        scope
            .iter()
            .cloned()
            .chain([path.to_owned()])
            .collect::<Vec<_>>()
    };
    for (input, expected) in [
        (json!(scope), true),
        (json!(extra("docs/work-items/other.md")), true),
        (json!(extra("docs/work-items/a/../outside.md")), false),
        (json!(extra("docs/work-items/*.md")), false),
        (json!(extra("docs/reference/extra.md")), false),
        (json!(scope[1..]), false),
        (Value::Null, false),
    ] {
        let output = projection_request(
            root.path(),
            "--bounded-status-projection",
            json!({"workItemId": ITEM, "scope": input}),
        );
        assert!(output.status.success(), "{input:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            json!(expected),
            "{input:?}"
        );
    }
    assert!(root.path().read_dir().unwrap().next().is_none());
}

#[test]
fn check_report_keeps_the_existing_json_layout_and_unicode_escaping() {
    let root = tempfile::tempdir().unwrap();
    let output = projection_request(
        root.path(),
        "--promotion-check-report",
        json!({
            "excludedBeforePolicyEffectiveAt": 2,
            "reports": [{
                "changedPaths": ["docs/文😀.md"],
                "mode": "check",
                "state": "self_terminal",
                "terminalEvidence": {
                    "archive": "archive",
                    "close": "close",
                    "finalization": null,
                    "verification": "verification"
                },
                "workItemId": ITEM
            }]
        }),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        concat!(
            r#"{
  "checked": 1,
  "excludedBeforePolicyEffectiveAt": 2,
  "reports": [
    {
      "changedPaths": [
        "docs/\u6587\ud83d\ude00.md"
      ],
      "mode": "check",
      "state": "self_terminal",
      "terminalEvidence": {
        "archive": "archive",
        "close": "close",
        "finalization": null,
        "verification": "verification"
      },
      "workItemId": "WI-700a-synthetic"
    }
  ],
  "state": "current"
}"#,
            "\n"
        )
    );
    assert!(root.path().read_dir().unwrap().next().is_none());
}

#[test]
fn item_report_keeps_the_existing_json_layout_and_unicode_escaping() {
    let root = tempfile::tempdir().unwrap();
    let output = projection_request(
        root.path(),
        "--promotion-item-report",
        json!({
            "changedPaths": ["docs/文😀.md"],
            "mode": "check",
            "state": "current",
            "terminalEvidence": {
                "archive": "archive",
                "close": "close",
                "finalization": null,
                "verification": "verification"
            },
            "workItemId": ITEM
        }),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        concat!(
            r#"{
  "changedPaths": [
    "docs/\u6587\ud83d\ude00.md"
  ],
  "mode": "check",
  "state": "current",
  "terminalEvidence": {
    "archive": "archive",
    "close": "close",
    "finalization": null,
    "verification": "verification"
  },
  "workItemId": "WI-700a-synthetic"
}"#,
            "\n"
        )
    );
    assert!(root.path().read_dir().unwrap().next().is_none());
}

#[test]
fn pending_comparison_rejects_a_parity_row_without_its_document_link() {
    let document = format!("---\nstatus: in_progress\nlastVerifiedBy: {ITEM}\n---\nbody\n");
    let row = format!(
        "| {ITEM} | In progress → Implemented after verified close | [Work Item](../work-items/{ITEM}.md); archive `.ai/work-items/archive/{ITEM}.contract.json`; verification `.ai/evidence/{ITEM}.verification.json`; close `.ai/decisions/{ITEM}.close.json` |\n"
    );
    let root = fixture(&document, &row);
    let request = |root| {
        let mut input = references();
        input["finalization"] = Value::Null;
        let output = projection_request(root, "--promotion-documents", input);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let ledger = "docs/reference/reference-parity.md";
    let item = format!("docs/work-items/{ITEM}.md");
    let projection = request(root.path());
    assert_eq!(projection[ledger]["pending_matches"], true);
    assert_eq!(projection[&item]["pending_matches"], true);

    let edited = row.replace("[Work Item]", "[Different link]");
    fs::write(root.path().join(ledger), &edited).unwrap();
    let projection = request(root.path());
    assert_eq!(projection[ledger]["pending_matches"], false);
    assert_eq!(projection[&item]["pending_matches"], true);
    assert_eq!(
        fs::read_to_string(root.path().join(ledger)).unwrap(),
        edited
    );
}

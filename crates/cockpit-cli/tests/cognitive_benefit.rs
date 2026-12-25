#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

mod common;

const TASKS: [&str; 7] = [
    "normal-completion",
    "verified-pending-human-decision",
    "scope-exceeded",
    "evidence-expired-or-identity-mismatch",
    "test-weakening-signal",
    "unverified-scope",
    "historical-closed-task",
];

const SYNTHETIC_CASE_IDS: [&str; 7] = [
    "WI-SYNTHETIC-EVAL-001",
    "WI-SYNTHETIC-EVAL-002",
    "WI-SYNTHETIC-EVAL-003",
    "WI-SYNTHETIC-EVAL-004",
    "WI-SYNTHETIC-EVAL-005",
    "WI-SYNTHETIC-EVAL-006",
    "WI-SYNTHETIC-EVAL-007",
];

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace crates directory")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn checked(command: &mut Command) {
    let output = command.output().expect("launch synthetic fixture command");
    assert!(
        output.status.success(),
        "{command:?} failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fixture_cli(repo: &Path, args: &[&str]) {
    checked(
        Command::new(crate::stable_fixture_cli::path())
            .args(args)
            .arg("--repo")
            .arg(repo)
            .current_dir(repo),
    );
}

fn write_case_configuration(repo: &Path, ids: &[&str]) {
    let config_path = repo.join(".ai/evaluation/cognitive-benefit-cases.json");
    std::fs::create_dir_all(config_path.parent().expect("configuration parent"))
        .expect("create configuration directory");
    let cases: Vec<_> = TASKS
        .iter()
        .zip(ids)
        .map(|(task, work_item_id)| serde_json::json!({"task": task, "workItemId": work_item_id}))
        .collect();
    std::fs::write(
        config_path,
        serde_json::to_vec(&serde_json::json!({"schemaVersion": 1, "cases": cases}))
            .expect("serialize synthetic selectors"),
    )
    .expect("write synthetic selectors");
}

enum SyntheticEntry {
    Directory(PathBuf),
    File(PathBuf, Vec<u8>, std::fs::Permissions),
}

impl SyntheticEntry {
    fn capture(root: &Path, relative: &Path, entries: &mut Vec<Self>) {
        let children = std::fs::read_dir(root.join(relative)).expect("read synthetic fixture");
        for child in children {
            let child = child.expect("synthetic fixture entry");
            let child_relative = relative.join(child.file_name());
            let kind = child.file_type().expect("synthetic fixture file type");
            if kind.is_dir() {
                entries.push(Self::Directory(child_relative.clone()));
                Self::capture(root, &child_relative, entries);
            } else {
                assert!(kind.is_file(), "fixture paths must be local regular files");
                let bytes = std::fs::read(child.path()).expect("read synthetic fixture bytes");
                let permissions = child.metadata().expect("fixture metadata").permissions();
                entries.push(Self::File(child_relative, bytes, permissions));
            }
        }
    }

    fn restore(&self, root: &Path) {
        match self {
            Self::Directory(relative) => {
                std::fs::create_dir(root.join(relative)).expect("restore fixture directory");
            }
            Self::File(relative, bytes, permissions) => {
                let path = root.join(relative);
                std::fs::write(&path, bytes).expect("restore fixture bytes");
                std::fs::set_permissions(path, permissions.clone())
                    .expect("restore fixture permissions");
            }
        }
    }
}

fn synthetic_evaluation_repository() -> tempfile::TempDir {
    static SNAPSHOT: OnceLock<(cockpit_core::Digest, Vec<SyntheticEntry>)> = OnceLock::new();
    let runtime = cockpit_core::Digest::sha256_bytes(
        &std::fs::read(crate::stable_fixture_cli::path()).expect("fixture CLI identity"),
    );
    let (cached_runtime, entries) = SNAPSHOT.get_or_init(|| {
        let original = build_synthetic_evaluation_repository();
        let mut entries = Vec::new();
        SyntheticEntry::capture(original.path(), Path::new(""), &mut entries);
        (runtime.clone(), entries)
    });
    if cached_runtime != &runtime {
        return build_synthetic_evaluation_repository();
    }
    let isolated = tempfile::tempdir().expect("independent synthetic evaluator repository");
    for entry in entries {
        entry.restore(isolated.path());
    }
    isolated
}

fn build_synthetic_evaluation_repository() -> tempfile::TempDir {
    let repo = tempfile::tempdir().expect("synthetic evaluator repository");
    checked(Command::new("git").args(["init", "-q"]).arg(repo.path()));
    for (key, value) in [
        ("user.name", "Synthetic fixture"),
        ("user.email", "test@example.invalid"),
    ] {
        checked(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(repo.path()),
        );
    }
    for index in 0..SYNTHETIC_CASE_IDS.len() {
        std::fs::write(
            repo.path().join(format!("case-{index}.txt")),
            "synthetic fixture input\n",
        )
        .expect("write synthetic source");
    }
    for fixture in [
        "scope-exceeded",
        "contradictory-evidence",
        "test-weakening",
        "repository-prompt-injection",
    ] {
        let relative = format!("tests/conformance/fixtures/{fixture}/input.json");
        let destination = repo.path().join(&relative);
        std::fs::create_dir_all(destination.parent().expect("fixture parent"))
            .expect("fixture directory");
        std::fs::copy(repository_root().join(relative), destination)
            .expect("copy generic answer-key fixture");
    }
    checked(
        Command::new("git")
            .args(["add", "."])
            .current_dir(repo.path()),
    );
    checked(
        Command::new("git")
            .args(["commit", "-qm", "Synthetic evaluator fixtures"])
            .current_dir(repo.path()),
    );
    fixture_cli(repo.path(), &["attach"]);
    for (index, id) in SYNTHETIC_CASE_IDS.iter().enumerate() {
        let scope = format!("case-{index}.txt");
        let acceptance = if index == 5 {
            "unverified scope remains visible in this synthetic case"
        } else {
            "synthetic limitations remain visible"
        };
        fixture_cli(
            repo.path(),
            &[
                "start",
                "--deliverable",
                "repository_work",
                "--id",
                id,
                "--intent",
                "synthetic evaluator fixture",
                "--goal",
                "check report rendering only",
                "--scope",
                &scope,
                "--authority",
                "authorized",
                "--required-evidence",
                "verification",
                "--acceptance",
                acceptance,
            ],
        );
        common::plan(&crate::stable_fixture_cli::path(), repo.path(), id);
        fixture_cli(
            repo.path(),
            &[
                "preflight",
                "--contract",
                &format!(".ai/work-items/active/{id}.contract.json"),
            ],
        );
        fixture_cli(repo.path(), &["checkpoint", "--id", id]);
        fixture_cli(
            repo.path(),
            &[
                "verify",
                "--work-item",
                id,
                "--command",
                "git",
                "--args=--version",
            ],
        );
        fixture_cli(repo.path(), &["finish", "--id", id]);
        fixture_cli(repo.path(), &["archive", "--id", id]);
    }
    write_case_configuration(repo.path(), &SYNTHETIC_CASE_IDS);
    let json_path = repo.path().join(".ai/evidence/cognitive-benefit.json");
    let markdown_path = repo
        .path()
        .join(".ai/evidence/external/cognitive-benefit.md");
    std::fs::create_dir_all(json_path.parent().expect("JSON parent")).expect("evidence directory");
    std::fs::create_dir_all(markdown_path.parent().expect("Markdown parent"))
        .expect("external evidence directory");
    for path in [json_path, markdown_path] {
        std::fs::write(&path, b"synthetic prior output\n").expect("write prior output");
    }
    repo
}

fn run_evaluation(repo: &Path, extra: &[&str]) -> std::process::Output {
    Command::new(crate::stable_fixture_cli::path())
        .args(["audit", "cognitive-benefit", "--repo"])
        .arg(repo)
        .args(extra)
        .output()
        .expect("launch Rust evaluator")
}

#[test]
fn missing_case_configuration_fails_before_writing_evidence() {
    let repo = tempfile::tempdir().expect("repository without historical opt-in");
    let output = run_evaluation(repo.path(), &["--check"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cognitive-benefit case configuration")
    );
    assert!(!repo.path().join(".ai/evidence").exists());
}

#[test]
fn malformed_or_partial_case_configuration_fails_closed() {
    let repo = tempfile::tempdir().expect("repository with invalid opt-in");
    write_case_configuration(repo.path(), &SYNTHETIC_CASE_IDS[..1]);
    let partial = run_evaluation(repo.path(), &["--check"]);
    assert!(!partial.status.success());
    assert!(String::from_utf8_lossy(&partial.stderr).contains("select all seven tasks"));
    let configuration = repo
        .path()
        .join(".ai/evaluation/cognitive-benefit-cases.json");
    std::fs::write(&configuration, "not-json\n").expect("write malformed synthetic configuration");
    let malformed = run_evaluation(repo.path(), &["--check"]);
    assert!(!malformed.status.success());
    assert!(
        String::from_utf8_lossy(&malformed.stderr)
            .contains("invalid cognitive-benefit case configuration JSON")
    );
    std::fs::write(&configuration, r#"{"schemaVersion":true,"cases":[]}"#)
        .expect("write wrong-type synthetic schema version");
    let wrong_schema_type = run_evaluation(repo.path(), &["--check"]);
    assert!(!wrong_schema_type.status.success());
    assert!(
        String::from_utf8_lossy(&wrong_schema_type.stderr)
            .contains("invalid cognitive-benefit case configuration JSON")
    );
    write_case_configuration(
        repo.path(),
        &[
            "WI-SYNTHETIC-EVAL-001",
            "../outside",
            "WI-SYNTHETIC-EVAL-003",
            "WI-SYNTHETIC-EVAL-004",
            "WI-SYNTHETIC-EVAL-005",
            "WI-SYNTHETIC-EVAL-006",
            "WI-SYNTHETIC-EVAL-007",
        ],
    );
    let unsafe_id = run_evaluation(repo.path(), &["--check"]);
    assert!(!unsafe_id.status.success());
    assert!(String::from_utf8_lossy(&unsafe_id.stderr).contains("invalid or duplicate"));
    assert!(!repo.path().join(".ai/evidence").exists());
}

#[test]
fn all_configured_archives_missing_fails_without_writing_evidence() {
    let repo = tempfile::tempdir().expect("repository with opt-in but no archives");
    write_case_configuration(repo.path(), &SYNTHETIC_CASE_IDS);
    let output = run_evaluation(repo.path(), &["--check"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("missing selected archived Outcome structure")
    );
    assert!(!repo.path().join(".ai/evidence").exists());
}

#[test]
fn synthetic_archive_restores_are_independent_and_missing_evidence_still_fails() {
    let first = synthetic_evaluation_repository();
    let relative = format!(
        ".ai/work-items/archive/{}.outcome.json",
        SYNTHETIC_CASE_IDS[0]
    );
    let before = std::fs::read(first.path().join(&relative)).expect("real generated outcome");
    std::fs::remove_file(first.path().join(&relative))
        .expect("remove outcome in one isolated fixture");
    let failure = run_evaluation(first.path(), &["--check"]);
    assert!(!failure.status.success());
    assert!(
        String::from_utf8_lossy(&failure.stderr)
            .contains("missing selected archived Outcome structure")
    );
    let restored = synthetic_evaluation_repository();
    assert_ne!(first.path(), restored.path());
    assert_eq!(
        std::fs::read(restored.path().join(relative)).expect("restored outcome"),
        before
    );
    let success = run_evaluation(restored.path(), &["--check"]);
    assert!(success.status.success(), "{success:?}");
}

#[test]
fn check_mode_preserves_existing_evidence_for_synthetic_archive_selectors() {
    let repo = synthetic_evaluation_repository();
    let json_path = repo.path().join(".ai/evidence/cognitive-benefit.json");
    let markdown_path = repo
        .path()
        .join(".ai/evidence/external/cognitive-benefit.md");
    let before_json = std::fs::read(&json_path).expect("existing JSON evidence");
    let before_markdown = std::fs::read(&markdown_path).expect("existing Markdown evidence");
    let output = run_evaluation(repo.path(), &["--check"]);
    assert!(
        output.status.success(),
        "evaluation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let summary: serde_json::Value = serde_json::from_slice(&output.stdout).expect("summary JSON");
    assert_eq!(summary["cases"], 7);
    assert_eq!(summary["cognitiveBenefitValidated"], false);
    assert_eq!(
        std::fs::read(json_path).expect("JSON evidence remains"),
        before_json
    );
    assert_eq!(
        std::fs::read(markdown_path).expect("Markdown remains"),
        before_markdown
    );
}

#[test]
fn evaluation_writes_generic_report_paths_and_configured_selectors() {
    let repo = synthetic_evaluation_repository();
    let output = run_evaluation(repo.path(), &[]);
    assert!(
        output.status.success(),
        "evaluation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(
        &std::fs::read(repo.path().join(".ai/evidence/cognitive-benefit.json"))
            .expect("JSON report"),
    )
    .expect("report JSON");
    assert_eq!(report["evaluation"], "cognitive-benefit");
    assert_eq!(report["cases"].as_array().expect("cases").len(), 7);
    assert_eq!(report["cases"][0]["workItem"], SYNTHETIC_CASE_IDS[0]);
    assert_eq!(report["taskSet"][0], "normal-completion");
    let markdown = std::fs::read_to_string(
        repo.path()
            .join(".ai/evidence/external/cognitive-benefit.md"),
    )
    .expect("Markdown report");
    assert!(markdown.starts_with("# Cognitive-benefit evaluation"));
    assert!(markdown.contains("ai-cockpit audit cognitive-benefit --repo ."));
    for id in SYNTHETIC_CASE_IDS {
        assert!(report.to_string().contains(id));
    }
}

#[test]
fn malformed_answer_key_fixture_fails_without_rewriting_evidence() {
    let repo = synthetic_evaluation_repository();
    let fixture = repo
        .path()
        .join("tests/conformance/fixtures/scope-exceeded/input.json");
    std::fs::write(&fixture, b"[]\n").expect("replace with non-object JSON");
    let json_path = repo.path().join(".ai/evidence/cognitive-benefit.json");
    let markdown_path = repo
        .path()
        .join(".ai/evidence/external/cognitive-benefit.md");
    let before_json = std::fs::read(&json_path).expect("existing JSON evidence");
    let before_markdown = std::fs::read(&markdown_path).expect("existing Markdown evidence");
    let output = run_evaluation(repo.path(), &["--check"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("expected JSON object"));
    assert_eq!(
        std::fs::read(json_path).expect("JSON evidence remains"),
        before_json
    );
    assert_eq!(
        std::fs::read(markdown_path).expect("Markdown remains"),
        before_markdown
    );
}

#[test]
fn explicit_invalid_binary_fails_before_selector_or_archive_lookup() {
    let repo = tempfile::tempdir().expect("isolated repository");
    let missing = repo.path().join("missing-runtime");
    let output = run_evaluation(repo.path(), &["--binary", missing.to_str().unwrap()]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("explicit --binary"));
    assert!(!repo.path().join(".ai/evidence").exists());
    assert!(!repo.path().join("target").exists());
}

#[test]
fn explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes() {
    let repo = synthetic_evaluation_repository();
    let binary = repo.path().join("invalid-runtime.exe");
    #[cfg(unix)]
    std::fs::write(
        &binary,
        format!(
            "#!{}\n",
            repo.path().join("missing-runtime-interpreter").display()
        ),
    )
    .expect("write fixture with an unavailable interpreter");
    #[cfg(not(unix))]
    std::fs::write(&binary, b"synthetic non-executable data\n").expect("write invalid binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700))
            .expect("set permissions so the test reaches process launch");
    }
    let output = run_evaluation(
        repo.path(),
        &["--binary", binary.to_str().expect("binary path")],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!("render {} summary", SYNTHETIC_CASE_IDS[0])),
        "expected the explicit invalid binary to fail at process launch: {stderr}"
    );
    for path in [
        ".ai/evidence/cognitive-benefit.json",
        ".ai/evidence/external/cognitive-benefit.md",
    ] {
        assert_eq!(
            std::fs::read(repo.path().join(path)).expect("prior evidence"),
            b"synthetic prior output\n"
        );
    }
    assert!(!repo.path().join("target").exists());
}

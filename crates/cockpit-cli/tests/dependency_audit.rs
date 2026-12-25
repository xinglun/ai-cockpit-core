#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn git(directory: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .current_dir(directory)
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn dependency_audit_reports_clean_hit_and_unavailable() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let database = root.join("advisory-db");
    let scanner = root.join("cargo-audit");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dependency_audit_probe.rs");
    let compile = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--edition=2024")
        .arg(fixture)
        .arg("-o")
        .arg(&scanner)
        .output()
        .unwrap();
    assert!(compile.status.success(), "{compile:?}");
    fs::create_dir(&database).unwrap();
    fs::create_dir(database.join("crates")).unwrap();
    fs::write(database.join("crates/fixture.md"), "synthetic advisory").unwrap();
    git(&database, &["init", "-q"]);
    git(&database, &["add", "."]);
    git(
        &database,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    );

    let stale = root.join("stale-db");
    fs::create_dir(&stale).unwrap();
    fs::create_dir(stale.join("crates")).unwrap();
    fs::write(stale.join("crates/fixture.md"), "synthetic stale advisory").unwrap();
    git(&stale, &["init", "-q"]);
    git(&stale, &["add", "."]);
    let commit = Command::new("git")
        .current_dir(&stale)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ])
        .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
        .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
        .output()
        .unwrap();
    assert!(commit.status.success(), "{commit:?}");

    let unusable_scanner = root.join("not-executable");
    fs::write(&unusable_scanner, "scanner placeholder").unwrap();
    fs::set_permissions(&unusable_scanner, fs::Permissions::from_mode(0o644)).unwrap();

    let lock = root.join("Cargo.lock");
    for (mode, db, has_lock, expect, message) in [
        (
            "clean",
            database.clone(),
            true,
            0,
            "dependency audit passed",
        ),
        (
            "hit",
            database.clone(),
            true,
            1,
            "known dependency vulnerabilities",
        ),
        (
            "recheck-clean",
            database.clone(),
            true,
            0,
            "dependency audit passed",
        ),
        (
            "recheck-hit",
            database.clone(),
            true,
            1,
            "known dependency vulnerabilities",
        ),
        (
            "recheck-incomplete",
            database.clone(),
            true,
            2,
            "did not return a complete JSON report",
        ),
        (
            "database-drift",
            database.clone(),
            true,
            2,
            "advisory database changed during scan",
        ),
        (
            "recheck-database-drift",
            database.clone(),
            true,
            2,
            "advisory database changed during scan",
        ),
        (
            "lockfile-drift",
            database.clone(),
            true,
            2,
            "Cargo.lock changed",
        ),
        (
            "recheck-lockfile-drift",
            database.clone(),
            true,
            2,
            "Cargo.lock changed",
        ),
        (
            "lockfile-drift-hit",
            database.clone(),
            true,
            1,
            "known dependency vulnerabilities",
        ),
        (
            "error",
            database.clone(),
            true,
            2,
            "did not return a complete JSON report",
        ),
        (
            "cannot-start",
            database.clone(),
            true,
            2,
            "direct_child=not_spawned; spawn probe:",
        ),
        (
            "inconsistent-report",
            database.clone(),
            true,
            2,
            "inconsistent findings",
        ),
        (
            "exit-mismatch",
            database.clone(),
            true,
            2,
            "exit status disagrees",
        ),
        (
            "clean",
            root.join("missing-db"),
            true,
            3,
            "needs_human_decision",
        ),
        (
            "missing-lock",
            database.clone(),
            false,
            2,
            "cannot read required Cargo.lock",
        ),
        ("clean", stale, true, 3, "advisory database HEAD is stale"),
        (
            "missing-tool",
            database.clone(),
            true,
            2,
            "cannot access AI_COCKPIT_CARGO_AUDIT_BIN",
        ),
        (
            "malformed-lock",
            root.join("missing-db"),
            true,
            2,
            "invalid Cargo.lock",
        ),
        (
            "missing-tool",
            root.join("missing-db"),
            true,
            2,
            "cannot access AI_COCKPIT_CARGO_AUDIT_BIN",
        ),
    ] {
        if has_lock {
            fs::write(
                &lock,
                "version = 4\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
            )
            .unwrap();
        } else {
            fs::remove_file(&lock).unwrap();
        }
        if mode == "malformed-lock" {
            fs::write(&lock, "not valid TOML [").unwrap();
        }
        let original_lock_digest = fs::read(&lock)
            .ok()
            .map(|bytes| cockpit_core::Digest::sha256_bytes(&bytes).to_string());
        let (result, code) = match mode {
            "clean"
            | "recheck-clean"
            | "database-drift"
            | "recheck-database-drift"
            | "lockfile-drift"
            | "recheck-lockfile-drift" => (
                r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":false,"count":0,"list":[]}}"#,
                0,
            ),
            "hit" | "recheck-hit" | "lockfile-drift-hit" => (
                r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":true,"count":1,"list":[{}]}}"#,
                1,
            ),
            "inconsistent-report" => (
                r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":false,"count":1,"list":[]}}"#,
                0,
            ),
            "exit-mismatch" => (
                r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":false,"count":0,"list":[]}}"#,
                2,
            ),
            _ => ("not JSON", 0),
        };
        let attempts = root.join(format!("{mode}-attempts"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        if mode.starts_with("recheck-") {
            command.env("COCKPIT_TEST_AUDIT_EMPTY_FIRST", "1");
        }
        let database_drift = mode.ends_with("database-drift");
        if database_drift {
            command.env("COCKPIT_TEST_AUDIT_DATABASE_DRIFT", "1");
        }
        if mode.contains("lockfile-drift") {
            command.env("COCKPIT_TEST_AUDIT_LOCKFILE_DRIFT", &lock);
        }
        let output = command
            .current_dir(root)
            .arg("__dependency-audit")
            .env(
                "AI_COCKPIT_CARGO_AUDIT_BIN",
                match mode {
                    "missing-tool" => root.join("missing-tool"),
                    "cannot-start" => unusable_scanner.clone(),
                    _ => scanner.clone(),
                },
            )
            .env("AI_COCKPIT_AUDIT_OPERATION", "release")
            .env_remove("AI_COCKPIT_AUDIT_PROVISIONED")
            .env("AI_COCKPIT_RUSTSEC_DB", db)
            .env("COCKPIT_TEST_AUDIT_REPORT", result)
            .env("COCKPIT_TEST_AUDIT_EXIT", code.to_string())
            .env("COCKPIT_TEST_AUDIT_ATTEMPTS", &attempts)
            .output()
            .unwrap();
        if database_drift {
            fs::remove_file(database.join("fixture-drift")).unwrap();
        }
        assert_eq!(output.status.code(), Some(expect), "{mode}: {output:?}");
        if mode.starts_with("recheck-") {
            assert_eq!(fs::read_to_string(&attempts).unwrap(), "scan\nscan\n");
            assert!(String::from_utf8_lossy(&output.stderr).contains("empty_scanner_output"));
        } else if matches!(mode, "hit" | "error" | "inconsistent-report") {
            assert_eq!(fs::read_to_string(&attempts).unwrap(), "scan\n");
        }
        let expected_reason = match mode {
            "database-drift" | "recheck-database-drift" => Some("database_unverifiable"),
            "malformed-lock" | "missing-lock" | "lockfile-drift" | "recheck-lockfile-drift" => {
                Some("lockfile_unavailable")
            }
            "missing-tool" | "cannot-start" => Some("scanner_unavailable"),
            "error" | "inconsistent-report" | "exit-mismatch" | "recheck-incomplete" => {
                Some("report_incomplete")
            }
            _ if expect == 3 && message.contains("stale") => Some("database_stale"),
            _ if expect == 3 => Some("database_missing"),
            _ => None,
        };
        if let Some(reason) = expected_reason {
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["state"], "needs_human_decision");
            assert_eq!(report["reasonCode"], reason);
            assert_eq!(report["operation"], "release");
            assert_eq!(report["scanned"], false);
            assert_eq!(report["mayContinue"], false);
            if mode.ends_with("lockfile-drift") {
                assert!(report["scannerEvidence"]["stdoutBytes"].as_u64().unwrap() > 0);
                if mode.starts_with("recheck-") {
                    assert_eq!(
                        report["automaticRetry"]["lockfileDigest"],
                        report["lockfileDigest"]
                    );
                }
            }
            if mode == "recheck-incomplete" {
                assert_eq!(
                    report["automaticRetry"]["reasonCode"],
                    "empty_scanner_output"
                );
                assert_eq!(
                    report["automaticRetry"]["lockfileDigest"],
                    report["lockfileDigest"]
                );
                assert_eq!(
                    report["automaticRetry"]["firstScannerEvidence"]["stdoutBytes"],
                    0
                );
                assert!(report["scannerEvidence"]["stdoutBytes"].as_u64().unwrap() > 0);
            }
            assert_eq!(report["retry"]["kind"], "repository_command");
            let retry = report["retry"]["argv"].as_array().unwrap();
            assert_eq!(retry[0], env!("CARGO_BIN_EXE_ai-cockpit"));
            assert_eq!(retry[1], "__dependency-audit");
            if reason == "database_missing" {
                let evidence = root.join("first-attempt.json");
                let diagnostics = root.join("first-attempt.stderr");
                fs::write(&evidence, &output.stdout).unwrap();
                fs::write(&diagnostics, &output.stderr).unwrap();
                for (language, guidance) in [
                    ("en", "Keep this attempt paused"),
                    ("zh-CN", "保持本次操作暂停"),
                    ("ja", "今回の処理は保留のまま"),
                ] {
                    let paused = Command::new(retry[0].as_str().unwrap())
                        .arg(retry[1].as_str().unwrap())
                        .current_dir(report["retry"]["cwd"].as_str().unwrap())
                        .env("AI_COCKPIT_CARGO_AUDIT_BIN", &scanner)
                        .env("AI_COCKPIT_RUSTSEC_DB", root.join("missing-db"))
                        .env_remove("AI_COCKPIT_AUDIT_PROVISIONED")
                        .env("AI_COCKPIT_LANGUAGE", language)
                        .output()
                        .unwrap();
                    assert_eq!(paused.status.code(), Some(3), "{paused:?}");
                    let paused_report: serde_json::Value =
                        serde_json::from_slice(&paused.stdout).unwrap();
                    assert_eq!(paused_report["mayContinue"], false);
                    assert_eq!(paused_report["retry"], report["retry"]);
                    assert!(
                        paused_report["keepPaused"]
                            .as_str()
                            .unwrap_or("")
                            .contains(guidance),
                        "{language}: {paused_report}"
                    );
                    let display = String::from_utf8_lossy(&paused.stderr);
                    assert!(display.contains(guidance), "{language}: {display}");
                    assert!(
                        display.contains("ai-cockpit __dependency-audit"),
                        "{display}"
                    );
                }
                let rerun = Command::new(retry[0].as_str().unwrap())
                    .arg(retry[1].as_str().unwrap())
                    .current_dir(report["retry"]["cwd"].as_str().unwrap())
                    .env("AI_COCKPIT_CARGO_AUDIT_BIN", &scanner)
                    .env("AI_COCKPIT_RUSTSEC_DB", &database)
                    .env("COCKPIT_TEST_AUDIT_REPORT", result)
                    .env("COCKPIT_TEST_AUDIT_EXIT", "0")
                    .output()
                    .unwrap();
                assert!(rerun.status.success(), "{rerun:?}");
                assert_eq!(rerun.stdout, b"dependency audit passed\n");
                assert_eq!(fs::read(evidence).unwrap(), output.stdout);
                assert_eq!(fs::read(diagnostics).unwrap(), output.stderr);
            }
            let actions = report["availableActions"].as_array().unwrap();
            assert_eq!(actions.len(), 2);
            assert_eq!(actions[1], "keep_paused");
            let display = String::from_utf8_lossy(&output.stderr);
            assert!(display.contains("Operation paused: release"), "{display}");
            if reason == "lockfile_unavailable" {
                assert_eq!(actions[0], "restore_lockfile_and_retry");
            }
            if matches!(mode, "malformed-lock" | "missing-lock") {
                assert!(report["lockfileDigest"].is_null());
                assert!(report["scannerEvidence"].is_null());
            } else {
                assert_eq!(
                    report["lockfileDigest"].as_str(),
                    original_lock_digest.as_deref()
                );
                assert!(display.contains("Lockfile SHA-256"), "{display}");
            }
            if reason == "report_incomplete" {
                let expected_stdout = format!("{result}\n");
                assert_eq!(
                    report["scannerEvidence"]["stdoutDigest"],
                    cockpit_core::Digest::sha256_bytes(expected_stdout.as_bytes()).to_string()
                );
                assert_eq!(report["scannerEvidence"]["exitCode"], code);
            }
        }
        let text = [output.stdout, output.stderr].concat();
        assert!(String::from_utf8_lossy(&text).contains(message), "{text:?}");
        assert_eq!(lock.is_file(), has_lock);
    }
}

#[test]
fn dependency_audit_rejects_nonregular_selected_lockfile_before_parsing_or_scanning() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let placeholder = root.join("not-a-lockfile.txt");
    let original = b"unrelated placeholder, not Cargo.lock";
    fs::write(&placeholder, original).unwrap();

    for kind in ["link", "directory"] {
        let checkout = root.join(kind);
        fs::create_dir(&checkout).unwrap();
        let selected = checkout.join("Cargo.lock");
        if kind == "link" {
            std::os::unix::fs::symlink(&placeholder, &selected).unwrap();
        } else {
            fs::create_dir(&selected).unwrap();
        }
        let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .current_dir(&checkout)
            .arg("__dependency-audit")
            .env("AI_COCKPIT_AUDIT_OPERATION", "pull_request")
            .env_remove("AI_COCKPIT_AUDIT_PROVISIONED")
            .env(
                "AI_COCKPIT_CARGO_AUDIT_BIN",
                root.join("no-scanner-installed"),
            )
            .env_remove("AI_COCKPIT_RUSTSEC_DB")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2), "{kind}: {result:?}");
        let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(report["reasonCode"], "lockfile_unavailable");
        assert_eq!(report["lockfileDigest"], serde_json::Value::Null);
        assert_eq!(report["scannerEvidence"], serde_json::Value::Null);
        assert_eq!(report["scanState"], "unknown");
        assert_eq!(report["scanned"], false);
        assert_eq!(report["mayContinue"], false);
        let display = String::from_utf8_lossy(&result.stderr);
        assert!(
            display.contains("selected Cargo.lock must be a regular file"),
            "{kind}: {display}"
        );
        assert!(
            !display.contains("invalid Cargo.lock TOML"),
            "{kind}: {display}"
        );
        assert!(
            !display.contains("dependency audit passed"),
            "{kind}: {display}"
        );
        assert_eq!(fs::read(&placeholder).unwrap(), original);
    }
}

#[test]
fn provisioned_audit_rejects_an_unavailable_lockfile_before_tool_setup() {
    let fixture = tempfile::tempdir().unwrap();
    let runtime = env!("CARGO_BIN_EXE_ai-cockpit");
    let result = std::process::Command::new(runtime)
        .arg("__provision-dependency-audit")
        .env("AUDIT_SOURCE", fixture.path())
        .env("AUDIT_RUNTIME", runtime)
        .env("RUNNER_TEMP", fixture.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("selected Cargo.lock must be a regular file")
    );
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["reasonCode"], "lockfile_unavailable");
    assert_eq!(report["lockfileDigest"], serde_json::Value::Null);
    assert_eq!(
        report["availableActions"],
        serde_json::json!(["restore_lockfile_and_retry", "keep_paused"])
    );
    assert_eq!(report["retry"]["kind"], "rerun_same_workflow_job");
    assert_eq!(report["scanned"], false);
    assert_eq!(report["mayContinue"], false);
    assert_eq!(std::fs::read_dir(fixture.path()).unwrap().count(), 0);
}

#[test]
fn failed_hosted_provisioning_explains_how_to_retry_without_a_scan_pass() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("source");
    let runner_temp = fixture.path().join("runner");
    let no_tools = fixture.path().join("tools");
    for directory in [&source, &runner_temp, &no_tools] {
        fs::create_dir(directory).unwrap();
    }
    let lockfile = b"version = 4\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n";
    fs::write(source.join("Cargo.lock"), lockfile).unwrap();
    let runtime = env!("CARGO_BIN_EXE_ai-cockpit");
    let result = Command::new(runtime)
        .arg("__provision-dependency-audit")
        .env("AUDIT_SOURCE", &source)
        .env("AUDIT_RUNTIME", runtime)
        .env("RUNNER_TEMP", &runner_temp)
        .env("AI_COCKPIT_AUDIT_OPERATION", "release")
        .env("AI_COCKPIT_LANGUAGE", "en")
        .env("PATH", no_tools)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["reasonCode"], "scanner_unavailable");
    assert_eq!(report["retry"]["kind"], "rerun_same_workflow_job");
    assert!(
        report["keepPaused"]
            .as_str()
            .unwrap_or("")
            .contains("job log"),
        "{report}"
    );
    assert_eq!(report["scanned"], false);
    assert_eq!(report["mayContinue"], false);
    assert_eq!(
        report["lockfileDigest"],
        cockpit_core::Digest::sha256_bytes(lockfile).to_string()
    );
}

#[test]
fn hosted_provisioning_prerequisites_pause_with_bound_evidence() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("source");
    let runner_temp = fixture.path().join("runner");
    let no_tools = fixture.path().join("tools");
    for directory in [&source, &runner_temp, &no_tools] {
        fs::create_dir(directory).unwrap();
    }
    let lockfile = b"version = 4\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n";
    fs::write(source.join("Cargo.lock"), lockfile).unwrap();
    let digest = cockpit_core::Digest::sha256_bytes(lockfile).to_string();
    let runtime = env!("CARGO_BIN_EXE_ai-cockpit");
    let missing_temp = runner_temp.join("missing");
    let wrong_runtime = source.join("Cargo.lock");
    for (variable, value, detail) in [
        ("AUDIT_SOURCE", None, "audit source is missing"),
        ("AUDIT_RUNTIME", None, "audit Runtime is missing"),
        (
            "AUDIT_RUNTIME",
            Some(wrong_runtime.as_path()),
            "audit Runtime does not match the running executable",
        ),
        ("RUNNER_TEMP", None, "RUNNER_TEMP missing"),
        (
            "RUNNER_TEMP",
            Some(missing_temp.as_path()),
            "prepare isolated dependency audit workspace",
        ),
    ] {
        let mut command = Command::new(runtime);
        command
            .current_dir(&source)
            .arg("__provision-dependency-audit")
            .env("AUDIT_SOURCE", &source)
            .env("AUDIT_RUNTIME", runtime)
            .env("RUNNER_TEMP", &runner_temp)
            .env("AI_COCKPIT_AUDIT_OPERATION", "release")
            .env("AI_COCKPIT_LANGUAGE", "en")
            .env("PATH", &no_tools);
        if let Some(value) = value {
            command.env(variable, value);
        } else {
            command.env_remove(variable);
        }
        let result = command.output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{variable}: {result:?}");
        let report: serde_json::Value = serde_json::from_slice(&result.stdout)
            .unwrap_or_else(|error| panic!("{variable}: {error}: {result:?}"));
        assert_eq!(report["reasonCode"], "provisioning_unavailable");
        assert_eq!(report["state"], "needs_human_decision");
        assert_eq!(report["operation"], "release");
        assert_eq!(report["retry"]["kind"], "rerun_same_workflow_job");
        assert_eq!(
            report["availableActions"],
            serde_json::json!(["restore_provisioning_and_retry", "keep_paused"])
        );
        assert_eq!(report["scanned"], false);
        assert_eq!(report["mayContinue"], false);
        if variable == "AUDIT_SOURCE" {
            assert!(report["repository"].is_null(), "{report}");
            assert!(report["lockfileDigest"].is_null(), "{report}");
        } else {
            assert_eq!(report["repository"], serde_json::json!(source));
            assert_eq!(report["lockfileDigest"], digest);
        }
        assert!(report["reason"].as_str().unwrap().contains(detail));
        assert!(String::from_utf8_lossy(&result.stderr).contains("Keep this attempt paused"));
    }
    assert_eq!(fs::read_dir(runner_temp).unwrap().count(), 0);
}

mod normal_pull_request_route {
    use std::{fs, path::Path, process::Command};

    const LOCK: &str = "version = 4\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n";
    const CLEAN: &str = r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":false,"count":0,"list":[]}}"#;
    const HIT: &str = r#"{"database":{"advisory-count":1},"vulnerabilities":{"found":true,"count":1,"list":[{}]}}"#;

    fn git(workdir: &Path, args: &[&str], date: Option<&str>) {
        let mut command = Command::new("git");
        command
            .current_dir(workdir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_AUTHOR_DATE")
            .env_remove("GIT_COMMITTER_DATE")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args);
        if let Some(date) = date {
            command
                .env("GIT_AUTHOR_DATE", date)
                .env("GIT_COMMITTER_DATE", date);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    fn independent_normal_pull_request_cases_never_report_stale_or_unavailable_as_clean() {
        let sandbox = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(sandbox.path()).unwrap();
        let candidate_db = |name, date| {
            let db = root.join(name);
            fs::create_dir_all(db.join("crates")).unwrap();
            fs::write(db.join("crates/fixture.md"), b"synthetic advisory fixture").unwrap();
            git(&db, &["init", "-q"], None);
            git(&db, &["add", "--", "crates/fixture.md"], None);
            git(&db, &["commit", "-qm", "synthetic advisory fixture"], date);
            db
        };
        let fresh = candidate_db("fresh-db", None);
        let stale = candidate_db("stale-db", Some("2020-01-01T00:00:00Z"));
        let scanner = root.join("synthetic-scanner");
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/dependency_audit_probe.rs");
        let compiled = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args(["--edition=2024", "-D", "warnings"])
            .arg(source)
            .arg("-o")
            .arg(&scanner)
            .output()
            .unwrap();
        assert!(compiled.status.success(), "{compiled:?}");

        for (name, db, scanner, scan_report, scan_exit, expected, reason, action) in [
            ("clean", fresh.clone(), scanner.clone(), CLEAN, 0, 0, "", ""),
            ("hit", fresh.clone(), scanner.clone(), HIT, 1, 1, "", ""),
            (
                "scanner_unavailable",
                fresh,
                root.join("not-installed"),
                CLEAN,
                0,
                2,
                "scanner_unavailable",
                "provision_and_retry",
            ),
            (
                "database_stale",
                stale,
                scanner,
                CLEAN,
                0,
                3,
                "database_stale",
                "refresh_and_retry",
            ),
        ] {
            let case = root.join(name);
            fs::create_dir(&case).unwrap();
            fs::write(case.join("Cargo.lock"), LOCK).unwrap();
            let scans = case.join("audit-scans.log");
            let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
                .current_dir(&case)
                .arg("__dependency-audit")
                .env("AI_COCKPIT_AUDIT_OPERATION", "pull_request")
                .env("AI_COCKPIT_LANGUAGE", "en")
                .env_remove("AI_COCKPIT_AUDIT_PROVISIONED")
                .env("AI_COCKPIT_CARGO_AUDIT_BIN", scanner)
                .env("AI_COCKPIT_RUSTSEC_DB", db)
                .env("COCKPIT_TEST_AUDIT_REPORT", scan_report)
                .env("COCKPIT_TEST_AUDIT_EXIT", scan_exit.to_string())
                .env("COCKPIT_TEST_AUDIT_ATTEMPTS", &scans)
                .env_remove("COCKPIT_TEST_AUDIT_EMPTY_FIRST")
                .env_remove("COCKPIT_TEST_AUDIT_DATABASE_DRIFT")
                .env_remove("COCKPIT_TEST_AUDIT_LOCKFILE_DRIFT")
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(expected), "{name}: {output:?}");
            let stdout = std::str::from_utf8(&output.stdout).unwrap();
            let stderr = std::str::from_utf8(&output.stderr).unwrap();
            match expected {
                0 => {
                    assert_eq!(stdout, "dependency audit passed\n");
                    assert!(stderr.is_empty(), "{stderr}");
                    assert_eq!(fs::read_to_string(scans).unwrap(), "scan\n");
                }
                1 => {
                    let report: serde_json::Value = serde_json::from_str(stdout).unwrap();
                    assert_eq!(report["vulnerabilities"]["count"], 1);
                    assert!(
                        stderr.contains("known dependency vulnerabilities: 1"),
                        "{stderr}"
                    );
                    assert!(!stderr.contains("🟡"), "{stderr}");
                    assert_eq!(fs::read_to_string(scans).unwrap(), "scan\n");
                }
                2 | 3 => {
                    let report: serde_json::Value = serde_json::from_str(stdout).unwrap();
                    assert_eq!(report["reasonCode"], reason);
                    assert_eq!(report["operation"], "pull_request");
                    assert_eq!(report["state"], "needs_human_decision");
                    assert_eq!(report["scanned"], false);
                    assert_eq!(report["scanState"], "unknown");
                    assert_eq!(report["mayContinue"], false);
                    assert_eq!(
                        report["availableActions"],
                        serde_json::json!([action, "keep_paused"])
                    );
                    assert_eq!(report["retry"]["kind"], "repository_command");
                    assert!(report["automaticRetry"].is_null());
                    assert!(report["scannerEvidence"].is_null());
                    assert!(
                        stderr.contains("🟡 Cargo.lock was not scanned to a verified result"),
                        "{stderr}"
                    );
                    assert!(
                        stderr.contains("Operation paused: pull_request"),
                        "{stderr}"
                    );
                    assert!(stderr.contains("Keep this attempt paused"), "{stderr}");
                    assert!(
                        !scans.exists(),
                        "{name} must stop before the actual audit invocation"
                    );
                }
                _ => unreachable!(),
            }
            if expected != 0 {
                assert!(
                    !stdout.contains("dependency audit passed")
                        && !stderr.contains("dependency audit passed")
                );
            }
            println!(
                "{name}: exit {expected}, actual audit invocations {}",
                usize::from(expected <= 1)
            );
        }
    }
}

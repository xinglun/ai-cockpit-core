use cockpit_core::Digest;
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const SECTION: &str =
    "<!-- AI_COCKPIT_ADAPTER_BEGIN provider=codex -->\nmanaged\n<!-- AI_COCKPIT_ADAPTER_END -->\n";

fn record(repo: &Path, name: &str, value: Value) {
    let directory = repo.join(".ai/adapters");
    std::fs::create_dir_all(&directory).expect("create synthetic adapter records");
    std::fs::write(directory.join(name), value.to_string())
        .expect("write synthetic adapter record");
}

fn native_report(repo: &Path, report: &Path) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__repository-gate-report")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start native report command");
    let request = json!({
        "operation": "governance-integrity-repository-final",
        "repository": repo,
        "reportPath": report,
        "documentationPolicyState": "checked",
        "currentRelease": "1.1.4",
        "findings": [],
        "inventory": [],
        "problems": []
    });
    child
        .stdin
        .take()
        .expect("native report stdin")
        .write_all(request.to_string().as_bytes())
        .expect("send native report request");
    child.wait_with_output().expect("collect native report")
}

fn read_report(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("read governance report"))
        .expect("decode governance report")
}

fn finding(code: &str, path: &str) -> Value {
    json!({"workItemId": "repository", "code": code, "path": path, "severity": "error"})
}

#[test]
fn native_report_accepts_a_valid_adapter_with_universal_newlines() {
    let fixture = tempfile::tempdir().expect("synthetic governance fixture");
    let repo = fixture.path();
    let text = format!(
        "unmanaged header\r\n{}unmanaged tail\r",
        SECTION.replace('\n', "\r\n")
    );
    std::fs::write(repo.join("AGENTS.md"), text).expect("write synthetic adapter target");
    record(
        repo,
        "codex.json",
        json!({"target": "AGENTS.md", "installedDigest": Digest::sha256_bytes(SECTION.as_bytes())}),
    );
    let report_path = repo.join("governance.json");
    let output = native_report(repo, &report_path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "governance integrity gate passed: 0 work items\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    let report = read_report(&report_path);
    assert_eq!(report["state"], "passed");
    assert_eq!(report["findings"], json!([]));
}

#[test]
fn native_report_keeps_adapter_failure_diagnostics_and_exit_status() {
    let fixture = tempfile::tempdir().expect("synthetic governance fixture");
    let repo = fixture.path();
    std::fs::write(repo.join("AGENTS.md"), SECTION).expect("write synthetic adapter target");
    std::fs::write(repo.join("plain.md"), "plain document").expect("write plain target");
    std::fs::write(repo.join("duplicate.md"), SECTION.repeat(2)).expect("write duplicate sections");
    record(repo, "bad-record.json", json!([]));
    record(repo, "bad-target.json", json!({"target": 7}));
    record(repo, "missing.json", json!({"target": "missing.md"}));
    record(repo, "plain.json", json!({"target": "plain.md"}));
    record(repo, "duplicate.json", json!({"target": "duplicate.md"}));
    record(
        repo,
        "stale.json",
        json!({"target": "AGENTS.md", "installedDigest": "previous"}),
    );
    let report_path = repo.join("governance.json");
    let output = native_report(repo, &report_path);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let message = format!(
        "expected digest previous, actual digest {}",
        Digest::sha256_bytes(SECTION.as_bytes())
    );
    let mut mismatch = finding("adapter_digest_mismatch", "AGENTS.md");
    mismatch["message"] = json!(message);
    let records = Path::new(".ai").join("adapters");
    let bad_record = records.join("bad-record.json");
    let bad_target = records.join("bad-target.json");
    let expected = vec![
        mismatch,
        finding("invalid_adapter_record", &bad_record.to_string_lossy()),
        finding("invalid_adapter_section", "duplicate.md"),
        finding("invalid_adapter_section", "plain.md"),
        finding("invalid_adapter_target", &bad_target.to_string_lossy()),
        finding("invalid_adapter_target", "missing.md"),
    ];
    let report = read_report(&report_path);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["findings"], json!(expected));
    let stderr = format!(
        "repository: adapter_digest_mismatch: AGENTS.md: {message}\n\
         repository: invalid_adapter_record: {}\n\
         repository: invalid_adapter_section: duplicate.md\n\
         repository: invalid_adapter_section: plain.md\n\
         repository: invalid_adapter_target: {}\n\
         repository: invalid_adapter_target: missing.md\n",
        bad_record.display(),
        bad_target.display()
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), stderr);
}

#[test]
fn attached_governance_entry_includes_adapter_findings_in_its_report() {
    let fixture = tempfile::tempdir().expect("synthetic governance fixture");
    let repo = fixture.path();
    std::fs::write(
        repo.join("cargo-metadata.json"),
        r#"{"packages":[{"version":"1.1.4","source":null}]}"#,
    )
    .expect("write synthetic Cargo metadata");
    record(repo, "codex.json", json!({"target": "missing.md"}));
    std::fs::write(
        repo.join(".ai/project.json"),
        r#"{"repositoryId":"adapter-integrity-fixture"}"#,
    )
    .expect("attach the synthetic governance fixture");
    for relative in cockpit_verification::parity_inputs::PARITY_PAGES {
        let path = repo.join(relative);
        std::fs::create_dir_all(path.parent().expect("parity directory"))
            .expect("create synthetic parity page directory");
        std::fs::write(path, "# Parity\n").expect("write synthetic parity page");
    }
    let report = repo.join("target/governance-integrity-report.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    for key in [
        "GITHUB_ACTIONS",
        "GITHUB_EVENT_NAME",
        "GITHUB_REF",
        "GITHUB_REF_NAME",
        "GITHUB_SHA",
        "GITHUB_EVENT_PATH",
        "GITHUB_BASE_REF",
    ] {
        command.env_remove(key);
    }
    let output = command
        .args([
            "__governance-integrity-source-only",
            "--scope",
            "active-attached",
            "--repo",
        ])
        .arg(repo)
        .args(["--report", "target/governance-integrity-report.json"])
        .output()
        .expect("run the registered native entry on the synthetic repository");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report = read_report(&report);
    assert!(
        report["findings"]
            .as_array()
            .expect("findings")
            .contains(&finding("invalid_adapter_target", "missing.md"))
    );
}

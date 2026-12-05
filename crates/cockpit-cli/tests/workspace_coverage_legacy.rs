#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[path = "common/coverage/fixture.rs"]
mod coverage_fixture;

use coverage_fixture::{Fixture, grouped};

const CLI: &str = env!("CARGO_BIN_EXE_ai-cockpit");

fn passed(output: &Output) {
    assert!(output.status.success(), "{output:?}");
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn run_native(fixture: &Fixture, mode: &str, metadata: Option<Value>) -> (Output, PathBuf) {
    let repo = fixture.directory.path();
    let cargo_home = repo.join("cargo-home");
    fs::create_dir(&cargo_home).unwrap();
    let mut command = Command::new(CLI);
    command
        .args(["__workspace-package-tests", "--repo"])
        .arg(repo)
        .arg("--cargo")
        .arg(repo.join("cargo-probe"))
        .arg("--report")
        .arg(repo.join("report.json"))
        .args([
            "--workers",
            "1",
            "--test-threads",
            "1",
            "--timeout-seconds",
            "900",
        ])
        .env("CARGO_HOME", cargo_home)
        .env("COVERAGE_CASE", mode)
        .env("COVERAGE_NATIVE_CARGO", "1")
        .env("COVERAGE_CALLS", repo.join("calls"))
        .env("COVERAGE_METADATA_CALL", repo.join("metadata-call"));
    for key in [
        "AI_COCKPIT_VERIFICATION_RECEIPT",
        "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
        "AI_COCKPIT_RUNTIME_BIN",
        "AI_COCKPIT_VERIFICATION_REPOSITORY",
        "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256",
        &fixture.runner_variable,
    ] {
        command.env_remove(key);
    }
    if let Some(mut metadata) = metadata {
        let package_b = repo.join("package-b");
        fs::create_dir(&package_b).unwrap();
        let manifest = package_b.join("Cargo.toml");
        fs::write(
            &manifest,
            "[package]\nname = \"package-b\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        metadata["packages"][0]["id"] = json!("package-b");
        metadata["packages"][0]["manifest_path"] = json!(manifest);
        metadata["packages"][2]["id"] = json!("package-a");
        metadata["workspace_members"] = json!(["package-a", "package-b"]);
        let current = repo.join("current-metadata.json");
        fs::write(&current, serde_json::to_vec(&metadata).unwrap()).unwrap();
        command.env("COVERAGE_CURRENT_METADATA", current);
    }
    let output = command.output().unwrap();
    assert_eq!(
        fs::read_to_string(repo.join("metadata-call")).unwrap(),
        "metadata\t--locked\t--format-version\t1\t--no-deps"
    );
    (output, repo.to_path_buf())
}

#[test]
fn native_metadata_child_failure_prevents_all_group_execution() {
    let fixture = Fixture::new();
    let (output, repo) = run_native(&fixture, "metadata-failure", None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = std::str::from_utf8(&output.stderr).unwrap().trim_end();
    assert!(
        stderr.contains("current package inventory is unavailable"),
        "{stderr}"
    );
    assert!(stderr.contains("fixture Cargo metadata failed"), "{stderr}");
    let report = read_json(&repo.join("report.json"));
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "runner_setup");
    assert_eq!(
        report["failureDiagnosticTail"].as_str().unwrap().trim_end(),
        stderr
    );
    assert_eq!(report["planned"], json!([]));
    assert_eq!(report["executed"], json!([]));
    assert_eq!(report["groups"], json!([]));
    assert!(!repo.join("calls").exists());
}

#[test]
fn native_group_commands_and_excluded_targets_match_the_inventory() {
    let fixture = Fixture::new();
    let grouped = grouped(fixture.directory.path());
    let (output, repo) = run_native(&fixture, "grouped", Some(grouped));
    passed(&output);
    let calls = fs::read_to_string(repo.join("calls")).unwrap();
    let targets: Vec<_> = calls
        .lines()
        .map(|row| {
            let args: Vec<_> = row.split('\t').collect();
            let libtest = args.iter().position(|arg| *arg == "--").unwrap();
            (args[2], args[5..libtest].to_vec())
        })
        .collect();
    assert_eq!(
        targets,
        [
            ("package-a", vec!["--lib"]),
            ("package-a", vec!["--bin", "app"]),
            ("package-a", vec!["--test", "integration"]),
            ("package-a", vec!["--example", "sample"]),
            ("package-a", vec!["--bench", "performance"]),
            ("package-b", vec!["--lib"]),
        ]
    );
    let report = read_json(&repo.join("report.json"));
    assert_eq!(report["state"], "passed");
    assert_eq!(report["executed"], json!(["package-a", "package-b"]));
    let groups = report["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 6);
    assert!(groups.iter().all(|group| group["state"] == "passed"));
    let excluded: Vec<_> = report["targetInventory"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|target| target["selected"] == false)
        .map(|target| target["name"].as_str().unwrap())
        .collect();
    assert_eq!(excluded, ["build-script-build", "disabled"]);
}

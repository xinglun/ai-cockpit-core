#![cfg(unix)]

#[path = "common/coverage/local_test_environment.rs"]
mod local_test_environment;

#[cfg(target_os = "linux")]
#[path = "support/manifest_timeout_reap.rs"]
mod manifest_timeout_reap;

#[path = "support/manifest_diagnostic_reports.rs"]
mod manifest_diagnostic_reports;

use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, Output, Stdio};

fn git(root: &std::path::Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git command");
    assert!(
        output.status.success(),
        "git {:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fixture(first: &str, second: &str, changed_path: &str) -> tempfile::TempDir {
    fixture_with_optional_gate(first, second, changed_path, false)
}

fn workspace_package_fixture(test_body: &str) -> tempfile::TempDir {
    let root = fixture("printf unused\\n", "printf unused\\n", "seed.txt");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
        .expect("manifest JSON");
    manifest["gates"] = json!([{
        "category": "workspace",
        "command": [
            "cargo",
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "__workspace-package-tests",
            "--repo",
            ".",
            "--report",
            "target/workspace-package-coverage.json"
        ],
        "dependsOn": [],
        "id": "workspace_package_tests",
        "minimumProfile": "standard",
        "impactInputs": ["**"]
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("workspace package manifest");
    fs::write(
        root.path().join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"fixture-package\"]\n",
    )
    .expect("workspace manifest");
    let package = root.path().join("fixture-package");
    fs::create_dir_all(package.join("src")).expect("package source directory");
    fs::write(
        package.join("Cargo.toml"),
        "[package]\nname = \"fixture-package\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("package manifest");
    fs::write(
        package.join("src/lib.rs"),
        format!("#[cfg(test)] mod tests {{ #[test] fn fixture_case() {{ {test_body} }} }}\n"),
    )
    .expect("package source");
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(root.path())
        .output()
        .expect("generate local fixture lockfile");
    assert!(
        lock.status.success(),
        "generate fixture lock: {}",
        String::from_utf8_lossy(&lock.stderr)
    );
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "add synthetic package fixture"],
    );
    root
}

fn run_workspace_package_local_gate(
    root: &tempfile::TempDir,
    label: &str,
    stage: &str,
) -> (Output, Value, Value, Value) {
    let tool_path = local_gate_tool_path(
        root,
        &[
            "cargo",
            "rustc",
            "cc",
            "ld",
            "ar",
            "id",
            #[cfg(target_os = "macos")]
            "xcrun",
        ],
    );
    assert!(!tool_path.join("bash").exists());
    assert!(!tool_path.join("python3").exists());
    let report_path = root.path().join("target").join(label).join("gates.json");
    let result_path = root.path().join("target").join(label).join("result.json");
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_hosted_context(&mut command);
    local_test_environment::isolate(&mut command);
    command
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest);
    if stage == "merge" {
        command
            .args(["--stage", "merge", "--route-receipt"])
            .arg(source_merge_route(root.path(), stage));
    } else {
        command.args(["--base", "HEAD~1"]);
    }
    let output = command
        .arg("--report")
        .arg(format!("target/{label}/gates.json"))
        .arg("--result")
        .arg(format!("target/{label}/result.json"))
        .args(["--timeout-seconds", "120"])
        .env("PATH", &tool_path)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_TARGET_DIR", root.path().join("target/package-cargo"))
        .current_dir(root.path())
        .output()
        .expect("run Rust local workspace package gate");
    let result = fs::read(&result_path)
        .map(|bytes| serde_json::from_slice(&bytes).expect("local summary JSON"))
        .unwrap_or(Value::Null);
    let report = fs::read(&report_path)
        .map(|bytes| serde_json::from_slice(&bytes).expect("local gate report JSON"))
        .unwrap_or(Value::Null);
    let coverage = fs::read(root.path().join("target/workspace-package-coverage.json"))
        .map(|bytes| serde_json::from_slice(&bytes).expect("workspace coverage JSON"))
        .unwrap_or(Value::Null);
    (output, result, report, coverage)
}

fn fixture_with_optional_gate(
    first: &str,
    second: &str,
    changed_path: &str,
    optional_historical_gate: bool,
) -> tempfile::TempDir {
    let root = tempfile::Builder::new()
        .prefix("cockpit-native-local-gates-")
        .tempdir()
        .expect("fixture directory");
    fs::write(
        root.path().join(".cockpit-test-fixture-root"),
        b"cockpit synthetic fixture workspace v1\n",
    )
    .expect("test fixture workspace marker");
    git(root.path(), &["init", "-q"]);
    git(root.path(), &["config", "user.name", "Gate fixture"]);
    git(
        root.path(),
        &["config", "user.email", "gate-fixture@example.invalid"],
    );
    fs::write(root.path().join(".gitignore"), "/target/\n").expect("gitignore");
    let first_gate_id = if optional_historical_gate {
        "evaluation_cognitive_benefit"
    } else {
        "gate_a"
    };
    let first_command = if optional_historical_gate {
        json!([
            "cargo",
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "__historical-cognitive-benefit",
            "optional"
        ])
    } else {
        json!(["/bin/sh", "-c", first])
    };
    let manifest = json!({
        "gates": [
            {
                "category": "ci",
                "command": first_command,
                "dependsOn": [],
                "id": first_gate_id,
                "minimumProfile": "light",
                "impactInputs": ["fixtures/**"]
            },
            {
                "category": "ci",
                "command": ["/bin/sh", "-c", second],
                "dependsOn": [first_gate_id],
                "id": "gate_b",
                "minimumProfile": "light",
                "impactInputs": ["fixtures/**"]
            }
        ],
        "pathProfiles": {
            "light": ["docs/**"],
            "standard": ["crates/**"],
            "strict": ["Cargo.toml", "tests/ci/**"]
        },
        "profileOrder": ["light", "standard", "strict"],
        "releaseOwnedPatterns": [".github/workflows/release.yml"],
        "schemaVersion": 2,
        "stageFloors": {
            "task": "light",
            "pre_ci": "light",
            "pull_request": "standard",
            "merge": "standard",
            "release": "strict"
        },
        "unknownProfile": "strict"
    });
    fs::create_dir_all(root.path().join("tests/ci")).expect("manifest directory");
    fs::write(
        root.path().join("tests/ci/repository_gate_manifest.json"),
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("manifest");
    fs::write(root.path().join("seed.txt"), "seed\n").expect("seed");
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "base"]);
    let changed = root.path().join(changed_path);
    fs::create_dir_all(changed.parent().expect("change parent")).expect("change directory");
    fs::write(changed, "change\n").expect("change");
    git(root.path(), &["add", changed_path]);
    git(root.path(), &["commit", "-qm", "change"]);
    if optional_historical_gate {
        let tools = local_gate_tool_path(&root, &[]);
        let cargo = tools.join("cargo");
        fs::write(
            &cargo,
            r#"#!/bin/sh
set -eu
test "$#" -eq 11
test "$*" = "run --locked --offline --quiet -p cockpit-cli --bin ai-cockpit -- __historical-cognitive-benefit ${11}"
case "${11}" in optional|required) ;; *) exit 2 ;; esac
exec "$PWD/target/fixture-ai-cockpit" __historical-cognitive-benefit "${11}"
"#,
        )
        .expect("fixture dispatcher for the exact registered Cargo command");
        fs::set_permissions(cargo, fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(
            env!("CARGO_BIN_EXE_ai-cockpit"),
            root.path().join("target/fixture-ai-cockpit"),
        )
        .expect("bind the actual Rust gate binary to the fixture");
    }
    root
}

fn incremental_fixture(first: &str, second: &str) -> tempfile::TempDir {
    let root = fixture(first, second, "seed.txt");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
        .expect("manifest JSON");
    manifest["pathProfiles"]["light"] = json!(["docs/**", "tests/fixtures/**"]);
    manifest["gates"][0]["impactInputs"] = json!(["tests/fixtures/**"]);
    manifest["gates"][1]["impactInputs"] = json!(["other/**"]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("manifest update");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "-qm", "change gate impact input"]);
    let changed = root.path().join("tests/fixtures/change.txt");
    fs::create_dir_all(changed.parent().expect("fixture parent")).expect("fixture directory");
    fs::write(&changed, "incremental change\n").expect("incremental input");
    git(root.path(), &["add", "tests/fixtures/change.txt"]);
    git(root.path(), &["commit", "-qm", "incremental source change"]);
    root
}

fn source_only_documentation_fixture() -> tempfile::TempDir {
    let root = fixture(
        "printf 'unused promotion\\n'",
        "printf 'unused docs\\n'",
        "seed.txt",
    );
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
        .expect("manifest JSON");
    manifest["gates"][0]["id"] = json!("docs_closed_work_item_promotion");
    manifest["gates"][0]["command"] =
        json!(["/bin/sh", "-c", "printf 'promotion should not run\\n'"]);
    manifest["gates"][1]["id"] = json!("docs_acceptance");
    manifest["gates"][1]["dependsOn"] = json!(["docs_closed_work_item_promotion"]);
    manifest["gates"][1]["command"] = json!(["/bin/sh", "-c", "printf 'docs acceptance ran\\n'"]);
    manifest["gates"]
        .as_array_mut()
        .expect("manifest gates")
        .sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("synthetic documentation manifest");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(
        root.path(),
        &["commit", "-qm", "set documentation gate identities"],
    );
    let changed = root.path().join("fixtures/change.txt");
    fs::create_dir_all(changed.parent().expect("fixture parent")).expect("fixture directory");
    fs::write(&changed, "documentation fixture change\n").expect("fixture source input");
    git(root.path(), &["add", "fixtures/change.txt"]);
    git(
        root.path(),
        &["commit", "-qm", "documentation fixture change"],
    );
    root
}

fn run_development(
    root: &tempfile::TempDir,
    label: &str,
    local: bool,
    timeout_seconds: u64,
) -> (Output, Value, Value) {
    let mode = if local {
        DevelopmentMode::Default
    } else {
        DevelopmentMode::Hosted
    };
    run_development_with_path(root, label, mode, Some(timeout_seconds), None)
}

enum DevelopmentMode {
    Default,
    Hosted,
    HostedDraft,
}

fn run_development_with_path(
    root: &tempfile::TempDir,
    label: &str,
    mode: DevelopmentMode,
    timeout_seconds: Option<u64>,
    path: Option<&std::path::Path>,
) -> (Output, Value, Value) {
    let output_dir = root.path().join("target").join(label);
    let result_path = root
        .path()
        .join("target")
        .join(format!("{label}-result.json"));
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command
        .env(
            "COCKPIT_GOVERNANCE_FIXTURE_MANIFEST",
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join("Cargo.toml"),
        )
        .arg("__development-impact")
        .args(["--repo"])
        .arg(root.path())
        .args(["--base", "HEAD~1", "--manifest"])
        .arg(manifest)
        .args(["--binary"])
        .arg(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["--output-dir"])
        .arg(output_dir)
        .args(["--result"])
        .arg(&result_path);
    if let Some(timeout_seconds) = timeout_seconds {
        command.args(["--gate-timeout-seconds", &timeout_seconds.to_string()]);
    }
    clear_governance_hosted_context(&mut command);
    local_test_environment::isolate(&mut command);
    match mode {
        DevelopmentMode::Default => {}
        DevelopmentMode::Hosted => {
            command.env("GITHUB_ACTIONS", "true");
        }
        DevelopmentMode::HostedDraft => {
            command
                .env("GITHUB_ACTIONS", "true")
                .env("GITHUB_EVENT_NAME", "pull_request");
        }
    }
    let fixture_tools = root.path().join("target/local-tools");
    if let Some(path) = path {
        command.env("PATH", path);
    } else if fixture_tools.join("cargo").exists() {
        let path = std::env::var_os("PATH").expect("test PATH");
        command.env(
            "PATH",
            std::env::join_paths(
                std::iter::once(fixture_tools).chain(std::env::split_paths(&path)),
            )
            .expect("add the isolated Cargo dispatcher"),
        );
    }
    let output = command.output().expect("development gate route");
    let result = fs::read(&result_path)
        .map(|bytes| serde_json::from_slice(&bytes).expect("development result JSON"))
        .unwrap_or(Value::Null);
    let gate_report = fs::read(root.path().join("target").join(label).join("gates.json"))
        .map(|bytes| serde_json::from_slice(&bytes).expect("gate report JSON"))
        .unwrap_or(Value::Null);
    (output, result, gate_report)
}

fn clear_governance_hosted_context(command: &mut Command) {
    for name in [
        "GITHUB_ACTIONS",
        "GITHUB_EVENT_NAME",
        "GITHUB_REF",
        "GITHUB_REF_NAME",
        "GITHUB_SHA",
        "GITHUB_EVENT_PATH",
        "GITHUB_BASE_REF",
    ] {
        command.env_remove(name);
    }
}

fn local_gate_tool_path(root: &tempfile::TempDir, extra_tools: &[&str]) -> std::path::PathBuf {
    let tool_path = root.path().join("target/local-tools");
    fs::create_dir_all(&tool_path).expect("isolated local tool path");
    for name in std::iter::once("git").chain(extra_tools.iter().copied()) {
        let link = tool_path.join(name);
        if link.exists() {
            continue;
        }
        let tool = Command::new("which")
            .arg(name)
            .output()
            .expect("locate local tool");
        assert!(tool.status.success(), "missing local test tool {name}");
        let tool = String::from_utf8(tool.stdout).expect("UTF-8 tool path");
        std::os::unix::fs::symlink(tool.trim(), link).expect("expose allowed local tool");
    }
    tool_path
}

fn run_rust_local_gates(
    root: &tempfile::TempDir,
    label: &str,
    base: &str,
    manifest: &std::path::Path,
    timeout_seconds: u64,
    receipts: Option<(&std::path::Path, &std::path::Path)>,
) -> (Output, Value, Value) {
    run_rust_local_gates_with_tools(
        root,
        label,
        base,
        manifest,
        timeout_seconds,
        &["dd", "mkdir", "sleep", "tr"],
        receipts,
    )
}

fn run_rust_local_gates_with_tools(
    root: &tempfile::TempDir,
    label: &str,
    base: &str,
    manifest: &std::path::Path,
    timeout_seconds: u64,
    extra_tools: &[&str],
    receipts: Option<(&std::path::Path, &std::path::Path)>,
) -> (Output, Value, Value) {
    let tool_path = local_gate_tool_path(root, extra_tools);
    let output_dir = root.path().join("target").join(label);
    let report_path = output_dir.join("gates.json");
    let result_path = output_dir.join("result.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .args(["--manifest"])
        .arg(manifest)
        .args(["--base", base, "--report"])
        .arg(format!("target/{label}/gates.json"))
        .arg("--result")
        .arg(format!("target/{label}/result.json"))
        .args(["--timeout-seconds", &timeout_seconds.to_string()])
        .env("PATH", &tool_path)
        .current_dir(root.path());
    if let Some((route, impact)) = receipts {
        command
            .arg("--route-receipt")
            .arg(route)
            .arg("--impact-receipt")
            .arg(impact);
    }
    let output = command.output().expect("run direct Rust local-gates route");
    let result = fs::read(&result_path)
        .map(|bytes| serde_json::from_slice(&bytes).expect("direct local result JSON"))
        .unwrap_or(Value::Null);
    let report = fs::read(&report_path)
        .map(|bytes| serde_json::from_slice(&bytes).expect("direct local gate report JSON"))
        .unwrap_or(Value::Null);
    (output, result, report)
}

fn gate_facts(report: &Value) -> Vec<Value> {
    report["gates"]
        .as_array()
        .expect("gate list")
        .iter()
        .map(|gate| {
            json!({
                "id": gate["id"],
                "state": gate["state"],
                "exitCode": gate["exitCode"],
                "timedOut": gate["timedOut"],
                "failureCode": gate["failureCode"],
                "blockedBy": gate["blockedBy"],
                "notApplicableReason": gate["notApplicableReason"],
                "diagnosticDigest": gate["diagnosticDigest"],
                "diagnosticTruncated": gate["diagnosticTruncated"]
            })
        })
        .collect()
}

fn assert_native_capture_storage(root: &tempfile::TempDir, require_empty: bool) {
    let parent = root.path().join("target/repository-gate-captures");
    let metadata = fs::symlink_metadata(&parent).expect("native capture parent");
    assert!(metadata.is_dir() && !metadata.file_type().is_symlink());
    let entries = fs::read_dir(&parent)
        .expect("native capture parent entries")
        .collect::<Result<Vec<_>, _>>()
        .expect("read native capture entries");
    if require_empty {
        assert!(entries.is_empty(), "completed captures should be removed");
    }
    for entry in entries {
        let directory = entry.path();
        let metadata = fs::symlink_metadata(&directory).expect("capture directory metadata");
        assert!(metadata.is_dir() && !metadata.file_type().is_symlink());
        assert_eq!(metadata.permissions().mode() & 0o077, 0);
        let mut total_bytes = 0u64;
        for file in fs::read_dir(&directory)
            .expect("capture files")
            .collect::<Result<Vec<_>, _>>()
            .expect("read capture files")
        {
            let metadata = fs::symlink_metadata(file.path()).expect("capture file metadata");
            assert!(metadata.is_file() && !metadata.file_type().is_symlink());
            assert_eq!(metadata.permissions().mode() & 0o077, 0);
            let name = file.file_name();
            let name = name.to_str().expect("UTF-8 capture file name");
            assert!(
                name == "native-result.json"
                    || name.ends_with(".stdout")
                    || name.ends_with(".stderr"),
                "unexpected task capture entry: {}",
                file.path().display()
            );
            total_bytes = total_bytes.saturating_add(metadata.len());
        }
        assert!(total_bytes <= 256 * 1024 * 1024);
    }
}

fn run_rust_gate_report(request: &Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__repository-gate-report")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start Rust gate report writer");
    child
        .stdin
        .take()
        .expect("gate report input")
        .write_all(&serde_json::to_vec(request).expect("gate report request JSON"))
        .expect("write gate report request");
    child
        .wait_with_output()
        .expect("wait for Rust gate report writer")
}

#[cfg(target_os = "linux")]
fn hosted_gate_fixture_route(
    root: &tempfile::TempDir,
    label: &str,
    base: &str,
    stage: &str,
) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let route_path = root.path().join(format!("target/{label}/route.json"));
    let route = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["gate-plan", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .args([
            "--base",
            base,
            "--head",
            "HEAD",
            "--stage",
            stage,
            "--risk",
            if stage == "release" { "high" } else { "normal" },
        ])
        .arg("--receipt")
        .arg(&route_path)
        .output()
        .expect("create synthetic hosted route");
    assert!(
        route.status.success(),
        "route creation failed: {}",
        String::from_utf8_lossy(&route.stderr)
    );
    let report_path = root.path().join(format!("target/{label}/report.json"));
    (manifest, route_path, report_path)
}

#[cfg(target_os = "linux")]
fn run_hosted_gate_runner(root: &tempfile::TempDir, label: &str, base: &str) -> (Output, Value) {
    run_hosted_gate_runner_for_stage(root, label, base, "pull_request")
}

#[cfg(target_os = "linux")]
fn run_hosted_gate_runner_for_stage(
    root: &tempfile::TempDir,
    label: &str,
    base: &str,
    stage: &str,
) -> (Output, Value) {
    let (manifest, route, report) = hosted_gate_fixture_route(root, label, base, stage);
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_hosted_context(&mut command);
    let output = command
        .args(["__repository-gate-execute", "--hosted-session", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(manifest)
        .arg("--route-receipt")
        .arg(route)
        .arg("--report")
        .arg(&report)
        .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
        .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
        .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
        .output()
        .expect("run registered Rust hosted gates");
    let report = fs::read(&report)
        .map(|bytes| serde_json::from_slice(&bytes).expect("registered hosted gate report JSON"))
        .unwrap_or(Value::Null);
    (output, report)
}

fn run_registered_parity_gate(root: &tempfile::TempDir, label: &str) -> (Output, Value) {
    #[cfg(target_os = "linux")]
    {
        run_hosted_gate_runner(root, label, "HEAD~1")
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (output, _, report) = run_development(root, label, true, 30);
        (output, report)
    }
}

fn without_gate_report_path(mut result: Value) -> Value {
    if let Some(object) = result.as_object_mut() {
        object.remove("gateReport");
    }
    normalize_generated_paths(&mut result);
    result
}

fn last_json_line(output: &[u8]) -> Value {
    String::from_utf8_lossy(output)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line).ok())
        .expect("final CLI summary JSON")
}

fn normalize_generated_paths(value: &mut Value) {
    match value {
        Value::String(path) => {
            *path = path
                .replace("target/legacy/", "target/route/")
                .replace("target/native/", "target/route/")
                .replace("target/hosted/", "target/route/")
                .replace("target/legacy-rejected/", "target/route-rejected/")
                .replace("target/native-rejected/", "target/route-rejected/");
        }
        Value::Array(values) => values.iter_mut().for_each(normalize_generated_paths),
        Value::Object(values) => values.values_mut().for_each(normalize_generated_paths),
        _ => {}
    }
}

fn without_route_digest_values(mut report: Value) -> Value {
    normalize_route_digest_values(&mut report);
    without_gate_report_path(report)
}

fn normalize_route_digest_values(value: &mut Value) {
    match value {
        Value::Object(values) => {
            if let Some(route) = values.get_mut("route").and_then(Value::as_object_mut) {
                for key in [
                    "baseRevision",
                    "headRevision",
                    "receiptDigest",
                    "impactReceiptDigest",
                ] {
                    if route.contains_key(key) {
                        route.insert(key.into(), Value::String("fixture-binding".into()));
                    }
                }
            }
            values.values_mut().for_each(normalize_route_digest_values);
        }
        Value::Array(values) => values.iter_mut().for_each(normalize_route_digest_values),
        _ => {}
    }
}

fn gate_receipts(root: &tempfile::TempDir, label: &str, report: &Value) -> Value {
    Value::Array(
        report["gates"]
            .as_array()
            .expect("report gate list")
            .iter()
            .map(|gate| {
                let gate_id = gate["id"].as_str().expect("gate ID");
                let path = root
                    .path()
                    .join("target")
                    .join(label)
                    .join("repository-gate-receipts")
                    .join(format!("{gate_id}.json"));
                serde_json::from_slice(&fs::read(path).expect("gate receipt bytes"))
                    .expect("gate receipt JSON")
            })
            .collect(),
    )
}

#[test]
fn rust_gate_report_aggregates_checkpoint_receipt_and_terminal_status() {
    let root = tempfile::tempdir().expect("report fixture directory");
    let report_path = root.path().join("gates.json");
    let route = json!({
        "impactMode": "full",
        "manifestDigest": "sha256:fixture-manifest",
        "receiptDigest": "sha256:fixture-route"
    });
    let gate_result = json!({
        "category": "ci",
        "command": ["cargo", "test", "--locked"],
        "diagnosticPath": "diagnostics/gate_b.log",
        "failureCode": "fixture_failure",
        "id": "gate_b",
        "remediation": "repair fixture gate",
        "state": "failed"
    });
    let request = json!({
        "operation": "checkpoint",
        "reportPath": report_path,
        "artifactRoot": root.path(),
        "route": route,
        "executionOrder": ["gate_a", "gate_b"],
        "gates": [
            {
                "category": "ci",
                "command": ["cargo", "check"],
                "id": "gate_a",
                "state": "passed"
            },
            gate_result
        ],
        "launchedGateIds": ["gate_a", "gate_b"],
        "reusedGateIds": [],
        "checkpointState": "failed",
        "failurePhase": "execution",
        "supplementalFailureRoots": [],
        "gateReceipt": {
            "gateId": "gate_b",
            "result": gate_result
        }
    });
    let output = run_rust_gate_report(&request);
    assert!(
        output.status.success(),
        "Rust report writer stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    #[cfg(unix)]
    assert_eq!(
        fs::metadata(&report_path)
            .expect("checkpoint report metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 terminal report"),
        "repository gate gate_b: failed [fixture_failure]; diagnostic: diagnostics/gate_b.log\n"
    );
    let report: Value = serde_json::from_slice(&fs::read(&report_path).expect("checkpoint report"))
        .expect("checkpoint report JSON");
    assert_eq!(report["state"], "failed");
    assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["failurePhase"], "execution");
    assert_eq!(
        report["failureRoots"],
        json!([{
            "code": "fixture_failure",
            "gateId": "gate_b",
            "remediation": "repair fixture gate",
            "diagnosticPath": "diagnostics/gate_b.log"
        }])
    );
    let receipt_path = root.path().join("repository-gate-receipts/gate_b.json");
    #[cfg(unix)]
    assert_eq!(
        fs::metadata(&receipt_path)
            .expect("gate receipt metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let receipt: Value = serde_json::from_slice(&fs::read(receipt_path).expect("gate receipt"))
        .expect("gate receipt JSON");
    assert_eq!(receipt["kind"], "repository_gate_receipt");
    assert_eq!(receipt["route"], route);
    assert_eq!(receipt["gateId"], "gate_b");
    assert_eq!(receipt["exitCode"], Value::Null);
    assert_eq!(receipt["state"], "failed");
    let final_report_path = root.path().join("final.json");
    let final_request = json!({
        "operation": "final",
        "reportPath": final_report_path,
        "route": {"impactMode": "incremental"},
        "executionOrder": ["gate_a"],
        "gates": [{"id": "gate_a", "state": "passed"}],
        "launchedGateIds": ["gate_a"],
        "reusedGateIds": [],
        "impactMode": "incremental",
        "supplementalFailureRoots": []
    });
    let final_output = run_rust_gate_report(&final_request);
    assert!(
        final_output.status.success(),
        "Rust final report stderr: {}",
        String::from_utf8_lossy(&final_output.stderr)
    );
    let final_report: Value =
        serde_json::from_slice(&fs::read(final_report_path).expect("final report"))
            .expect("final report JSON");
    assert_eq!(final_report["state"], "partial");
    assert!(final_report.get("failureRoots").is_none());
}

#[test]
fn successful_local_development_routes_keep_bound_gate_results() {
    for (changed_path, label) in [
        ("Cargo.toml", "gate"),
        ("fixtures/change.txt", "incremental"),
    ] {
        let first = format!("printf '{label}-a-out\\n'; printf '{label}-a-err\\n' >&2");
        let second = format!("printf '{label}-b-out\\n'; printf '{label}-b-err\\n' >&2");
        let root = fixture(&first, &second, changed_path);
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let (direct_output, direct_result, direct_report) =
            run_rust_local_gates(&root, "direct", "HEAD~1", &manifest, 30, None);
        let tools = root.path().join("target/local-tools");
        let (development_output, development_result, development_report) =
            run_development_with_path(
                &root,
                "native",
                DevelopmentMode::Default,
                Some(30),
                Some(&tools),
            );
        assert_native_capture_storage(&root, true);
        assert_eq!(direct_output.status.code(), Some(0), "{direct_output:?}");
        assert_eq!(
            development_output.status.code(),
            direct_output.status.code(),
            "{development_output:?}"
        );
        assert!(
            development_output.stderr.is_empty(),
            "{development_output:?}"
        );
        let stdout: Value = serde_json::from_slice(&development_output.stdout).unwrap();
        assert_eq!(stdout, development_result);
        assert_eq!(last_json_line(&direct_output.stdout), direct_result);
        assert_eq!(development_result["passed"], true);
        assert_eq!(development_result["passed"], direct_result["passed"]);
        assert_eq!(development_result["impactMode"], "full");
        assert_eq!(
            development_result["impactMode"],
            direct_result["impactMode"]
        );
        assert_eq!(
            development_result["selectedGateIds"],
            json!(["gate_a", "gate_b"])
        );
        assert_eq!(
            development_result["selectedGateIds"],
            direct_result["selectedGateIds"]
        );
        assert_eq!(development_report, direct_report);
        assert_eq!(development_report["state"], "passed");
        assert_eq!(
            development_report["executionOrder"],
            json!(["gate_a", "gate_b"])
        );
        assert_eq!(
            development_report["launchedGateIds"],
            development_report["executionOrder"]
        );
        assert_eq!(development_report["reusedGateIds"], json!([]));
        assert!(development_report.get("failureRoots").is_none());
        let receipts = gate_receipts(&root, "native", &development_report);
        assert_eq!(receipts, gate_receipts(&root, "direct", &direct_report));
        for (index, suffix) in ["a", "b"].into_iter().enumerate() {
            let gate = &development_report["gates"][index];
            assert_eq!(gate["state"], "passed");
            assert_eq!(gate["exitCode"], 0);
            assert_eq!(receipts[index]["route"], development_report["route"]);
            assert!(
                String::from_utf8_lossy(&direct_output.stdout)
                    .contains(&format!("{label}-{suffix}-out"))
            );
            assert!(
                String::from_utf8_lossy(&direct_output.stderr)
                    .contains(&format!("{label}-{suffix}-err"))
            );
        }
        assert!(!tools.join("python3").exists());
    }
}

#[test]
fn local_and_hosted_development_keep_bound_gate_diagnostics() {
    for (changed_path, first, second) in [
        (
            "fixtures/change.txt",
            "dd if=/dev/zero bs=65540 count=1 2>/dev/null | tr '\\000' x; printf '\\nwarning: late marker\\n'",
            "printf 'gate-b-out\\n'",
        ),
        (
            "fixtures/change.txt",
            "printf 'gate-a-out\\n'; printf 'gate-a-err\\n' >&2; exit 7",
            "printf 'gate-b-out\\n'",
        ),
    ] {
        let root = fixture(first, second, changed_path);
        let (hosted_output, hosted_result, hosted_report) =
            run_development(&root, "hosted", false, 30);
        let hosted_receipts = gate_receipts(&root, "hosted", &hosted_report);
        let (native_output, native_result, native_report) =
            run_development(&root, "native", true, 30);
        let native_receipts = gate_receipts(&root, "native", &native_report);
        assert_native_capture_storage(&root, true);
        assert_eq!(
            native_output.status.success(),
            hosted_output.status.success(),
            "native stderr: {}",
            String::from_utf8_lossy(&native_output.stderr)
        );
        assert_eq!(native_output.status.code(), hosted_output.status.code());
        assert_eq!(native_output.stderr, hosted_output.stderr);
        for (label, result, report) in [
            ("native", &native_result, &native_report),
            ("hosted", &hosted_result, &hosted_report),
        ] {
            let path = format!("target/{label}/repository-gate-diagnostics/gate_a.log");
            assert_eq!(report["gates"][0]["diagnosticPath"], path);
            assert!(
                result["diagnostic"].as_str().unwrap().contains(&path),
                "{result}"
            );
        }
        assert_eq!(
            without_gate_report_path(native_result.clone()),
            without_gate_report_path(hosted_result.clone())
        );
        let native_stdout: Value =
            serde_json::from_slice(&native_output.stdout).expect("native summary JSON");
        let hosted_stdout: Value =
            serde_json::from_slice(&hosted_output.stdout).expect("hosted summary JSON");
        assert_eq!(
            without_gate_report_path(native_stdout),
            without_gate_report_path(hosted_stdout)
        );
        assert_eq!(
            without_gate_report_path(native_report.clone()),
            without_gate_report_path(hosted_report.clone())
        );
        assert_eq!(
            without_route_digest_values(native_receipts),
            without_route_digest_values(hosted_receipts)
        );
        assert_eq!(native_result["passed"], hosted_result["passed"]);
        assert_eq!(native_result["impactMode"], hosted_result["impactMode"]);
        assert_eq!(
            native_result["selectedGateIds"],
            hosted_result["selectedGateIds"]
        );
        assert_eq!(native_report["state"], hosted_report["state"]);
        assert_eq!(
            native_report["executionOrder"],
            hosted_report["executionOrder"]
        );
        assert_eq!(
            native_report["launchedGateIds"],
            hosted_report["launchedGateIds"]
        );
        assert_eq!(gate_facts(&native_report), gate_facts(&hosted_report));
        let diagnostic_bytes = |report: &Value| {
            let path = report["gates"][0]["diagnosticPath"].as_str().unwrap();
            fs::read(root.path().join(path)).expect("persisted diagnostic bytes")
        };
        assert_eq!(
            diagnostic_bytes(&hosted_report),
            diagnostic_bytes(&native_report)
        );
    }
}

fn parity_gate_route_fixture() -> (tempfile::TempDir, Value) {
    let root = fixture("printf unused\n", "printf unused\n", "fixtures/change.txt");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for relative in [
        "tests/ci/fixtures/governance-integrity/parity_layout.json",
        "tests/ci/fixtures/governance-integrity/valid.json",
    ] {
        let destination = root.path().join(relative);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(source.join(relative), destination).unwrap();
    }
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    let canonical: Value = serde_json::from_slice(
        &fs::read(source.join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    let mut parity_gate = canonical["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == "docs_parity_regression")
        .unwrap()
        .clone();
    let declared = json!([
        "cargo",
        "run",
        "--locked",
        "--offline",
        "--quiet",
        "-p",
        "cockpit-cli",
        "--bin",
        "ai-cockpit",
        "--",
        "__parity-status-regression"
    ]);
    assert_eq!(parity_gate["command"], declared);
    assert_eq!(parity_gate["dependsOn"], json!(["ci_repository_prechecks"]));
    parity_gate.as_object_mut().unwrap().remove("dependsOn");
    manifest["gates"] = json!([parity_gate]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "fixture source"]);

    let changed = root.path().join("fixtures/change.txt");
    fs::write(&changed, "new fixture marker\n").unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "select fixture regression"]);

    (root, declared)
}

#[test]
fn registered_trilingual_parity_gate_runs_on_native_routes() {
    let (root, declared) = parity_gate_route_fixture();
    let runtime = std::path::Path::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    let empty_path = tempfile::tempdir().expect("empty tool search path");
    let direct = Command::new(runtime)
        .arg("__parity-status-regression")
        .current_dir(root.path())
        .env("PATH", empty_path.path())
        .output()
        .unwrap();
    assert!(direct.status.success(), "{direct:?}");
    assert_eq!(direct.stdout, b"parity status regression passed\n");
    assert!(direct.stderr.is_empty());

    let (native_output, native_result, native_report) = run_development(&root, "native", true, 30);
    assert!(
        native_output.status.success(),
        "{native_output:?} {native_report}"
    );
    assert_eq!(native_result["passed"], true);
    assert_eq!(
        native_report["launchedGateIds"],
        json!(["docs_parity_regression"])
    );
    assert_eq!(native_report["gates"][0]["state"], "passed");
    assert_eq!(native_report["gates"][0]["command"], declared);

    let (output, report) = run_registered_parity_gate(&root, "native/registered-parity");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    #[cfg(target_os = "linux")]
    assert!(String::from_utf8_lossy(&output.stdout).contains("parity status regression passed"));
    assert_eq!(report["executionOrder"], json!(["docs_parity_regression"]));
    assert_eq!(report["launchedGateIds"], report["executionOrder"]);
    assert_eq!(report["gates"][0]["state"], "passed");
    assert_eq!(report["gates"][0]["exitCode"], 0);
    assert_eq!(report["gates"][0]["command"], declared);
}

#[test]
fn registered_parity_gate_reports_missing_evidence_on_native_routes() {
    let (root, declared) = parity_gate_route_fixture();
    let spec = root
        .path()
        .join("tests/ci/fixtures/governance-integrity/valid.json");
    let original = fs::read(&spec).unwrap();
    let mut missing_evidence: Value = serde_json::from_slice(&original).unwrap();
    missing_evidence["mutation"] = json!("missing_evidence");
    fs::write(&spec, serde_json::to_vec_pretty(&missing_evidence).unwrap()).unwrap();
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "omit a synthetic evidence file"],
    );
    let (native_output, _, native_report) = run_development(&root, "native-rejected", true, 30);
    assert_eq!(native_output.status.code(), Some(1), "{native_report}");
    assert_eq!(native_report["gates"][0]["state"], "failed");
    assert_eq!(native_report["gates"][0]["exitCode"], 1);
    let diagnostic = |report: &Value| {
        fs::read(
            root.path()
                .join(report["gates"][0]["diagnosticPath"].as_str().unwrap()),
        )
        .unwrap()
    };
    assert!(String::from_utf8_lossy(&diagnostic(&native_report)).contains(
        "WI-900-release-v9-9-9: missing_evidence: .ai/evidence/WI-900-release-v9-9-9.verification.json"
    ));
    let (output, report) = run_registered_parity_gate(&root, "native/registered-rejected");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(report["launchedGateIds"], json!(["docs_parity_regression"]));
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][0]["exitCode"], 1);
    assert!(String::from_utf8_lossy(&diagnostic(&report)).contains(
        "WI-900-release-v9-9-9: missing_evidence: .ai/evidence/WI-900-release-v9-9-9.verification.json"
    ));
    assert_eq!(report["gates"][0]["command"], declared);
    assert!(report["gates"][0]["diagnosticPath"].is_string());
    fs::write(&spec, original).unwrap();
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "restore ordinary archive evidence"],
    );

    let (output, report) = run_registered_parity_gate(&root, "native/registered-restored");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(report["launchedGateIds"], json!(["docs_parity_regression"]));
    assert_eq!(report["gates"][0]["command"], declared);
    assert_eq!(report["gates"][0]["state"], "passed");
    assert_eq!(report["gates"][0]["exitCode"], 0);
}

#[test]
fn governance_integrity_report_finalizer_sorts_deduplicates_and_writes_consumer_json() {
    let workspace = tempfile::tempdir().unwrap();
    let report_path = workspace.path().join("reports/passed.json");
    let request = json!({
        "operation": "governance-integrity-final",
        "reportPath": report_path,
        "documentationPolicyState": "checked",
        "currentCycleStart": "2026-03-04T08:00:00.100000Z",
        "currentRelease": "1.1.4",
        "findings": [
            {"workItemId": "WI-300-old", "code": "legacy_state", "path": "archive", "severity": "historical"},
            {"workItemId": "WI-300-old", "code": "legacy_state", "path": "archive", "severity": "historical"}
        ],
        "inventory": [
            {"workItemId": "WI-920", "classification": "current_release_cycle", "location": "archive"},
            {"workItemId": "WI-120", "classification": "current_active", "location": "active"}
        ],
        "problems": [
            {"id": "problem-z", "state": "open", "workItemId": "WI-920"},
            {"id": "problem-a", "state": "open", "workItemId": "WI-120"}
        ]
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__repository-gate-report")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "governance integrity gate passed: 2 work items\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(report["state"], "passed");
    assert_eq!(report["schemaVersion"], 1);
    assert_eq!(report["currentCycleStart"], "2026-03-04T08:00:00.100000Z");
    assert_eq!(report["findings"], json!([]));
    assert_eq!(report["legacyWarnings"].as_array().unwrap().len(), 1);
    assert_eq!(report["inventory"][0]["workItemId"], "WI-120");
    assert_eq!(report["problems"][0]["id"], "problem-a");

    let failed_path = workspace.path().join("reports/failed.json");
    let failed_request = json!({
        "operation": "governance-integrity-final",
        "reportPath": failed_path,
        "documentationPolicyState": "invalid",
        "currentCycleStart": null,
        "currentRelease": "1.1.4",
        "findings": [
            {"workItemId": "WI-201", "code": "policy_error", "path": "docs/policy.json", "severity": "error", "message": "invalid policy"},
            {"workItemId": "WI-201", "code": "policy_error", "path": "docs/policy.json", "severity": "error", "message": "invalid policy"},
            {"workItemId": "WI-300-old", "code": "legacy_state", "path": "archive", "severity": "historical"}
        ],
        "inventory": [],
        "problems": []
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__repository-gate-report")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(failed_request.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "WI-201: policy_error: docs/policy.json: invalid policy\n"
    );
    let report: Value = serde_json::from_slice(&fs::read(failed_path).unwrap()).unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(report["legacyWarnings"].as_array().unwrap().len(), 1);

    let setup_attached = |root: &std::path::Path| {
        let write = |relative: &str, value: Value| {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
        };
        write(
            "cargo-metadata.json",
            json!({"packages": [{"source": null, "version": "1.1.4"}]}),
        );
        write(
            ".ai/project.json",
            json!({"repositoryId": "synthetic-report-finalization"}),
        );
        write(
            ".ai/project/documentation-policy.json",
            json!({
                "schemaVersion": 1,
                "repositoryId": "synthetic-report-finalization",
                "defaultProjection": "required",
                "requiredModes": ["docs"],
                "requiredOperations": ["documentation.modify"],
                "preserveExistingRegistrations": true
            }),
        );
        write(
            ".ai/project/capabilities.json",
            json!({
                "repositoryId": "synthetic-report-finalization",
                "operationMappings": {"documentation.modify": ["docs"]}
            }),
        );
        write(
            "docs/reference/pending-parity-registry.json",
            json!({"schemaVersion": 1, "entries": []}),
        );
        for relative in [
            "docs/reference/reference-parity.md",
            "docs/reference/reference-parity.zh-CN.md",
            "docs/reference/reference-parity.ja.md",
        ] {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
    };
    let run_gate = |root: &std::path::Path, report: &std::path::Path| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        clear_governance_hosted_context(&mut command);
        command
            .args([
                "__governance-integrity-source-only",
                "--scope",
                "active-attached",
                "--repo",
            ])
            .arg(root)
            .arg("--report")
            .arg(report)
            .output()
            .unwrap()
    };
    let attached = tempfile::tempdir().unwrap();
    setup_attached(attached.path());
    let attached_report = attached.path().join("target/attached.json");
    let output = run_gate(attached.path(), &attached_report);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let report: Value = serde_json::from_slice(&fs::read(&attached_report).unwrap()).unwrap();
    assert_eq!(report["state"], "passed");
    assert_eq!(report["documentationPolicyState"], "checked");
    assert_eq!(report["schemaVersion"], 1);
    assert_eq!(report["findings"], json!([]));
    assert_eq!(report["inventory"], json!([]));

    let missing_id = "WI-122-no-summary";
    let missing_summary = format!(".ai/work-items/active/{missing_id}.summary.json");
    let contract = attached
        .path()
        .join(format!(".ai/work-items/active/{missing_id}.contract.json"));
    fs::create_dir_all(contract.parent().unwrap()).unwrap();
    fs::write(
        &contract,
        json!({"mode": "code", "scope": ["src/lib.rs"]}).to_string(),
    )
    .unwrap();
    let output = run_gate(attached.path(), &attached_report);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains(&format!("{missing_id}: missing_summary: {missing_summary}")),
        "{output:?}"
    );
    let report: Value = serde_json::from_slice(&fs::read(&attached_report).unwrap()).unwrap();
    assert!(report["findings"].as_array().unwrap().contains(&json!({
        "workItemId": missing_id, "code": "missing_summary", "path": missing_summary, "severity": "error"
    })), "{report}");

    let incomplete = tempfile::tempdir().unwrap();
    setup_attached(incomplete.path());
    fs::remove_file(
        incomplete
            .path()
            .join("docs/reference/reference-parity.ja.md"),
    )
    .unwrap();
    let incomplete_report = incomplete.path().join("target/incomplete.json");
    let output = run_gate(incomplete.path(), &incomplete_report);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("missing_parity_document"),
        "{output:?}"
    );
    let report: Value = serde_json::from_slice(&fs::read(incomplete_report).unwrap()).unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(report["findings"][0]["code"], "missing_parity_document");

    let routed = fixture("printf unused\\n", "printf unused\\n", "seed.txt");
    let manifest_path = routed.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["gates"] = json!([{
        "category": "docs",
        "command": [
            "ai-cockpit", "__governance-integrity-source-only", "--repo", ".",
            "--report", "target/governance-integrity-report.json"
        ],
        "dependsOn": [],
        "id": "docs_governance_integrity",
        "minimumProfile": "light",
        "impactInputs": ["**"]
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let routed_write = |relative: &str, value: Value| {
        let path = routed.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
    };
    routed_write(
        "cargo-metadata.json",
        json!({"packages": [{"source": null, "version": "1.1.4"}]}),
    );
    routed_write(
        ".ai/project.json",
        json!({"repositoryId": "synthetic-routed-governance"}),
    );
    routed_write(
        ".ai/project/documentation-policy.json",
        json!({
            "schemaVersion": 1,
            "repositoryId": "synthetic-routed-governance",
            "defaultProjection": "derived",
            "requiredModes": ["docs"],
            "requiredOperations": ["documentation.modify"],
            "preserveExistingRegistrations": true
        }),
    );
    routed_write(
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": "synthetic-routed-governance",
            "operationMappings": {"documentation.modify": ["docs"]}
        }),
    );
    routed_write(
        "docs/reference/pending-parity-registry.json",
        json!({"schemaVersion": 1, "entries": []}),
    );
    routed_write(
        ".ai/work-items/active/WI-123-routed.contract.json",
        json!({"mode": "code", "scope": ["src/lib.rs"]}),
    );
    routed_write(
        ".ai/work-items/active/WI-123-routed.summary.json",
        json!({"changedPaths": ["src/lib.rs"]}),
    );
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let path = routed.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    git(routed.path(), &["add", "."]);
    git(
        routed.path(),
        &["commit", "-qm", "prepare attached governance fixture"],
    );
    let changed = routed.path().join("docs/reference/change.md");
    fs::write(&changed, "ordinary documentation change\n").unwrap();
    git(routed.path(), &["add", "docs/reference/change.md"]);
    git(
        routed.path(),
        &["commit", "-qm", "select attached governance gate"],
    );

    let tools = local_gate_tool_path(&routed, &[]);
    assert!(!tools.join("python3").exists());
    assert!(!tools.join("cargo").exists());
    let run_local_gate = |label| {
        run_development_with_path(
            &routed,
            label,
            DevelopmentMode::Default,
            Some(60),
            Some(&tools),
        )
    };
    let (output, result, gate_report) = run_local_gate("attached-governance");
    assert_eq!(output.status.code(), Some(0), "{output:?} {gate_report}");
    assert_eq!(result["passed"], true);
    assert_eq!(
        gate_report["launchedGateIds"],
        json!(["docs_governance_integrity"])
    );
    assert_eq!(gate_report["gates"][0]["state"], "passed");
    let routed_report: Value = serde_json::from_slice(
        &fs::read(
            routed
                .path()
                .join("target/governance-integrity-report.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(routed_report["state"], "passed");
    assert_eq!(
        routed_report["inventory"],
        json!([{
            "classification": "current_active",
            "lifecycleState": "active_non_parity",
            "location": "active",
            "workItemId": "WI-123-routed"
        }])
    );
    assert_eq!(routed_report["findings"], json!([]));

    fs::remove_file(routed.path().join("docs/reference/reference-parity.ja.md")).unwrap();
    git(routed.path(), &["add", "."]);
    git(routed.path(), &["commit", "-qm", "remove a parity page"]);
    let (output, result, gate_report) = run_local_gate("attached-governance-failure");
    assert_eq!(output.status.code(), Some(1), "{output:?} {gate_report}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["state"], "failed");
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let routed_report: Value = serde_json::from_slice(
        &fs::read(
            routed
                .path()
                .join("target/governance-integrity-report.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(routed_report["state"], "failed");
    assert_eq!(
        routed_report["findings"][0]["code"],
        "missing_parity_document"
    );
    assert_eq!(
        routed_report["findings"],
        json!([{
            "workItemId": "repository", "code": "missing_parity_document",
            "path": "docs/reference/reference-parity.ja.md", "severity": "error"
        }])
    );

    fs::write(
        routed.path().join("docs/reference/reference-parity.ja.md"),
        "",
    )
    .unwrap();
    let problem_path = ".ai/problems/current.json";
    fs::create_dir_all(routed.path().join(".ai/problems")).unwrap();
    for (label, data, expected_problems, expected_findings) in [
        (
            "attached-resolved-problem",
            r#"{"id":"P-clean","state":"resolved","workItemId":"WI-123-routed"}"#,
            json!([{"id":"P-clean","state":"resolved","workItemId":"WI-123-routed"}]),
            json!([]),
        ),
        (
            "attached-unknown-problem",
            r#"{"workItemId":"WI-123-routed"}"#,
            json!([{"id":"current","state":"unknown","workItemId":"WI-123-routed"}]),
            json!([{"workItemId":"WI-123-routed","code":"unknown_problem","path":problem_path,"severity":"error"}]),
        ),
        (
            "attached-incomplete-problem-record",
            "{unfinished",
            json!([]),
            json!([{"workItemId":"repository","code":"unknown_problem","path":problem_path,"severity":"error"}]),
        ),
        (
            "attached-legacy-problem-fields",
            r#"{"id":7,"state":false,"workItemId":"WI-123-routed"}"#,
            json!([{"id":"7","state":"False","workItemId":"WI-123-routed"}]),
            json!([]),
        ),
        (
            "attached-problem-list-label",
            r#"{"id":["P-group"],"state":"open","workItemId":"WI-123-routed"}"#,
            json!([{"id":"[\"P-group\"]","state":"open","workItemId":"WI-123-routed"}]),
            json!([]),
        ),
    ] {
        fs::write(routed.path().join(problem_path), data).unwrap();
        git(routed.path(), &["add", "."]);
        git(routed.path(), &["commit", "-qm", label]);
        let (output, result, gate_report) = run_local_gate(label);
        let passed = expected_findings.as_array().unwrap().is_empty();
        let exit = i32::from(!passed);
        assert_eq!(output.status.code(), Some(exit), "{output:?} {gate_report}");
        assert_eq!(result["passed"], passed);
        assert_eq!(gate_report["gates"][0]["exitCode"], exit);
        let report: Value = serde_json::from_slice(
            &fs::read(
                routed
                    .path()
                    .join("target/governance-integrity-report.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(report["problems"], expected_problems);
        assert_eq!(report["findings"], expected_findings);
        assert_eq!(report["state"], if passed { "passed" } else { "failed" });
    }
    fs::remove_file(routed.path().join(problem_path)).unwrap();

    let nonregular_problem = routed.path().join(problem_path);
    fs::create_dir(&nonregular_problem).unwrap();
    fs::write(
        nonregular_problem.join("README.md"),
        "A directory, not a problem record.\n",
    )
    .unwrap();
    git(routed.path(), &["add", "."]);
    git(
        routed.path(),
        &["commit", "-qm", "record an invalid problem entry"],
    );
    let (output, result, gate_report) = run_local_gate("nonregular-problem-entry");
    assert_eq!(output.status.code(), Some(1), "{output:?} {gate_report}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let diagnostic = gate_report["gates"][0]["diagnosticPath"].as_str().unwrap();
    let diagnostic = fs::read_to_string(routed.path().join(diagnostic)).unwrap();
    assert!(diagnostic.contains(problem_path), "{diagnostic}");
    assert!(
        diagnostic.contains("governance problem record must be a regular file"),
        "{diagnostic}"
    );
    fs::remove_file(nonregular_problem.join("README.md")).unwrap();
    fs::remove_dir(nonregular_problem).unwrap();

    let registry = routed
        .path()
        .join("docs/reference/pending-parity-registry.json");
    let original_registry = fs::read(&registry).unwrap();
    fs::write(&registry, r#"{"schemaVersion":1,"entries":[{}]}"#).unwrap();
    git(routed.path(), &["add", "."]);
    git(
        routed.path(),
        &["commit", "-qm", "record incomplete parity entry"],
    );
    let (output, result, gate_report) = run_local_gate("incomplete-current-parity-registry");
    assert_eq!(output.status.code(), Some(1), "{output:?} {gate_report}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let report: Value = serde_json::from_slice(
        &fs::read(
            routed
                .path()
                .join("target/governance-integrity-report.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(
        report["findings"].as_array().unwrap().contains(&json!({
            "workItemId": "repository",
            "code": "invalid_pending_parity_registry",
            "path": "docs/reference/pending-parity-registry.json",
            "severity": "error",
        })),
        "{report}"
    );
    fs::write(&registry, original_registry).unwrap();

    let policy_path = ".ai/project/documentation-policy.json";
    let original_policy = fs::read(routed.path().join(policy_path)).unwrap();
    routed_write(
        policy_path,
        json!({"schemaVersion": 1, "repositoryId": "foreign"}),
    );
    git(routed.path(), &["add", "."]);
    git(
        routed.path(),
        &["commit", "-qm", "record invalid documentation policy"],
    );
    let (output, result, gate_report) = run_local_gate("attached-invalid-policy");
    assert_eq!(output.status.code(), Some(1), "{output:?} {gate_report}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let report: Value = serde_json::from_slice(
        &fs::read(
            routed
                .path()
                .join("target/governance-integrity-report.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["documentationPolicyState"], "invalid");
    let findings = report["findings"].as_array().unwrap();
    assert!(
        findings.contains(&json!({
            "workItemId": "repository", "code": "invalid_documentation_policy",
            "path": policy_path, "severity": "error"
        })),
        "{report}"
    );
    assert!(
        findings.iter().any(|finding| {
            finding["workItemId"] == "WI-123-routed"
                && finding["code"] == "missing_work_item_document"
        }),
        "{report}"
    );
    fs::write(routed.path().join(policy_path), original_policy).unwrap();

    let archived_id = "WI-124-closed-v1-1-4";
    let archive = format!(".ai/work-items/archive/{archived_id}");
    let evidence = format!(".ai/evidence/{archived_id}.verification.json");
    let decision = format!(".ai/decisions/{archived_id}.close.json");
    routed_write(
        &format!("{archive}.contract.json"),
        json!({
            "workItemId": archived_id, "repositoryId": "synthetic-routed-governance",
            "mode": "code", "scope": ["src/lib.rs"], "createdAt": "2026-03-01T00:00:00Z"
        }),
    );
    let historical_id = "WI-125-before-current-cycle";
    routed_write(
        &format!(".ai/work-items/archive/{historical_id}.contract.json"),
        json!({
            "workItemId": historical_id, "repositoryId": "synthetic-routed-governance",
            "createdAt": "2026-02-10T09:00:00+09:00"
        }),
    );
    routed_write(
        &format!(".ai/work-items/archive/{historical_id}.archive.json"),
        json!({"state": "archived"}),
    );
    routed_write(
        &format!("{archive}.summary.json"),
        json!({"changedPaths": ["src/lib.rs"]}),
    );
    routed_write(
        &format!("{archive}.outcome.json"),
        json!({"decisionState": "green", "workItemId": archived_id}),
    );
    let digest = |suffix| {
        cockpit_core::Digest::sha256_bytes(
            &fs::read(routed.path().join(format!("{archive}.{suffix}.json"))).unwrap(),
        )
        .as_str()
        .to_owned()
    };
    routed_write(
        &format!("{archive}.archive.json"),
        json!({"state": "archived", "files": {
            "contractDigest": digest("contract"),
            "summaryDigest": digest("summary"),
            "outcomeDigest": digest("outcome"),
        }}),
    );
    let runtime_digest = cockpit_core::Digest::sha256_bytes(b"synthetic fixture Runtime");
    routed_write(
        &evidence,
        json!({"workItemId": archived_id, "repositoryId": "synthetic-routed-governance",
               "passed": true, "runtimeDigest": runtime_digest.as_str(), "runtimeVersion": "1.1.4"}),
    );
    routed_write(
        &decision,
        json!({
            "workItemId": archived_id, "repositoryId": "synthetic-routed-governance",
            "state": "closed", "decisionState": "confirmed", "humanDecision": "approved",
            "structuredDecision": {
                "decision": "approved", "actor": "fixture-human", "authoritySource": "fixture-policy",
                "decidedAt": "2026-03-02T00:00:00Z", "evidenceRefs": [evidence],
                "policyRefs": ["fixture-policy"], "reason": "The fixture is complete.",
            }
        }),
    );
    git(routed.path(), &["add", "."]);
    git(
        routed.path(),
        &["commit", "-qm", "record closed archive fixture"],
    );

    let assert_archive_report =
        |label: &str, exit_code, failure, tool_path: Option<&std::path::Path>| {
            let (output, result, gate_report) = run_development_with_path(
                &routed,
                label,
                DevelopmentMode::Default,
                Some(60),
                tool_path,
            );
            assert_eq!(
                output.status.code(),
                Some(exit_code),
                "{output:?} {gate_report}"
            );
            assert_eq!(result["passed"], exit_code == 0);
            assert_eq!(gate_report["gates"][0]["exitCode"], exit_code);
            let report: Value = serde_json::from_slice(
                &fs::read(
                    routed
                        .path()
                        .join("target/governance-integrity-report.json"),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(report["currentCycleStart"], "2026-03-01T00:00:00Z");
            assert_eq!(
                report["inventory"][1]["classification"],
                "current_release_cycle"
            );
            let expected_lifecycle = if failure == Some("missing_evidence") {
                "archive_incomplete"
            } else {
                "closed"
            };
            assert_eq!(report["inventory"][1]["lifecycleState"], expected_lifecycle);
            assert_eq!(
                report["inventory"][2],
                json!({
                    "workItemId": historical_id, "location": "archive", "classification": "historical",
                    "exemption": "before_current_release_cycle"
                })
            );
            if let Some(code) = failure {
                assert!(
                    report["findings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|finding| finding["code"] == code),
                    "{report}"
                );
            }
        };
    assert_archive_report("closed-archive", 0, None, Some(&tools));

    for (state, exit, finding) in [
        ("resolved", 0, None),
        ("unknown", 1, Some("unknown_problem")),
    ] {
        routed_write(
            problem_path,
            json!({"id": "archive-review", "state": state, "workItemId": archived_id}),
        );
        git(routed.path(), &["add", problem_path]);
        git(
            routed.path(),
            &["commit", "-qm", "record archived work item problem"],
        );
        assert_archive_report(
            &format!("closed-archive-problem-{state}"),
            exit,
            finding,
            Some(&tools),
        );
    }
    git(routed.path(), &["rm", problem_path]);
    git(
        routed.path(),
        &["commit", "-qm", "remove ordinary problem fixture"],
    );

    let undated_id = "WI-126-undated-archive";
    let undated_contract = format!(".ai/work-items/archive/{undated_id}.contract.json");
    routed_write(
        &undated_contract,
        json!({"workItemId": undated_id, "repositoryId": "synthetic-routed-governance"}),
    );
    git(routed.path(), &["add", &undated_contract]);
    git(
        routed.path(),
        &["commit", "-qm", "record an undated archive fixture"],
    );
    let (output, result, gate_report) = run_development_with_path(
        &routed,
        "undated-archive-without-evidence",
        DevelopmentMode::Default,
        Some(60),
        Some(&tools),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let report: Value = serde_json::from_slice(
        &fs::read(
            routed
                .path()
                .join("target/governance-integrity-report.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(report["legacyWarnings"], json!([]));
    assert_eq!(report["inventory"][1]["lifecycleState"], "closed");
    assert_eq!(
        report["inventory"][2]["exemption"],
        "before_current_release_cycle"
    );
    assert_eq!(
        report["inventory"][3],
        json!({"workItemId": undated_id, "location": "archive", "classification": "legacy",
            "lifecycleState": "unknown"}),
    );
    assert_eq!(report["findings"].as_array().map(Vec::len), Some(1));
    let finding = &report["findings"][0];
    assert_eq!(finding["code"], "historical_archive_evidence_unavailable");
    assert_eq!(finding["severity"], "error");
    assert_eq!(finding["workItemId"], undated_id);
    assert_eq!(finding["path"], undated_contract);
    assert!(finding["message"].as_str().is_some_and(|message| {
        message.contains("original Git revision") && message.contains("Runtime version")
    }));

    let mixed_id = "WI-126-unrelated-archive";
    let mixed_contract = format!(".ai/work-items/archive/{mixed_id}.contract.json");
    routed_write(
        &mixed_contract,
        json!({"workItemId": mixed_id, "repositoryId": "synthetic-routed-governance",
            "createdAt": "2025-01-01T00:00:00Z"}),
    );
    git(routed.path(), &["add", &mixed_contract]);
    git(
        routed.path(),
        &[
            "commit",
            "-qm",
            "record a second historical archive with the same short identifier",
        ],
    );
    let (output, result, gate_report) = run_development_with_path(
        &routed,
        "independent-historical-archives-with-a-shared-short-id",
        DevelopmentMode::Default,
        Some(60),
        Some(&tools),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["passed"], false);
    assert_eq!(
        gate_report["launchedGateIds"],
        json!(["docs_governance_integrity"])
    );
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let mixed_report: Value = serde_json::from_slice(
        &fs::read(
            routed
                .path()
                .join("target/governance-integrity-report.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(mixed_report["state"], "failed");
    assert!(
        mixed_report["findings"]
            .as_array()
            .is_some_and(|findings| findings.contains(finding))
    );
    assert!(
        mixed_report["legacyWarnings"]
            .as_array()
            .is_some_and(|warnings| {
                [mixed_id, undated_id].iter().all(|id| {
                    warnings.iter().any(|warning| {
                        warning["workItemId"].as_str() == Some(*id)
                            && warning["code"] == "ambiguous_short_id"
                    })
                })
            })
    );
    let record = mixed_report["inventory"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["workItemId"] == undated_id)
        .expect("missing evidence inventory record in compatibility report");
    assert_eq!(record, &report["inventory"][3]);
    assert!(
        mixed_report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["workItemId"] == mixed_id
                    && finding["code"] == "historical_archive_evidence_unavailable"
            }),
        "{mixed_report}"
    );

    git(routed.path(), &["rm", &mixed_contract, &undated_contract]);
    git(
        routed.path(),
        &["commit", "-qm", "remove undated archive fixture"],
    );

    routed_write(
        &format!("{archive}.summary.json"),
        json!({"changedPaths": []}),
    );
    git(routed.path(), &["add", "."]);
    git(
        routed.path(),
        &["commit", "-qm", "change bound archive bytes"],
    );
    assert_archive_report(
        "closed-archive-digest",
        1,
        Some("archive_digest_mismatch"),
        Some(&tools),
    );
    fs::remove_file(routed.path().join(evidence)).unwrap();
    git(routed.path(), &["add", "."]);
    git(
        routed.path(),
        &["commit", "-qm", "remove closure verification fixture"],
    );
    assert_archive_report(
        "archive-missing-evidence",
        1,
        Some("missing_evidence"),
        Some(&tools),
    );
}

#[test]
fn draft_development_governance_binds_actual_tested_merge() {
    let root = fixture("true", "true", "docs/seed.md");
    let repo = root.path();
    let manifest = repo.join("tests/ci/repository_gate_manifest.json");
    let mut registration: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    registration["gates"] = json!([{
        "id": "docs_governance_integrity",
        "category": "docs",
        "minimumProfile": "light",
        "command": ["ai-cockpit", "__governance-integrity-source-only", "--repo", ".",
                    "--report", "target/governance-integrity-report.json"],
        "impactInputs": ["**"]
    }]);
    fs::write(&manifest, serde_json::to_vec(&registration).unwrap()).unwrap();
    let write = |relative: &str, value: Value| {
        let path = repo.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
    };
    let repository_id = "ordinary-hosted-governance-fixture";
    write(
        "cargo-metadata.json",
        json!({"packages": [{"source": null, "version": "1.1.4"}]}),
    );
    write(".ai/project.json", json!({"repositoryId": repository_id}));
    write(
        ".ai/project/documentation-policy.json",
        json!({
            "schemaVersion": 1, "repositoryId": repository_id, "defaultProjection": "derived",
            "requiredModes": ["docs"], "requiredOperations": ["documentation.modify"],
            "preserveExistingRegistrations": true
        }),
    );
    write(
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": repository_id, "operationMappings": {"documentation.modify": ["docs"]}
        }),
    );
    for relative in cockpit_verification::parity_inputs::PARITY_PAGES {
        let path = repo.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "# Parity\n").unwrap();
    }
    git(repo, &["branch", "-M", "main"]);
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "configure ordinary governance"]);
    let head = || {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let active = "WI-TEST-draft-source";
    let base = head();
    let branch = "fixture/draft";
    let tools = local_gate_tool_path(&root, &[]);
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    git(repo, &["checkout", "-qb", branch]);
    write(
        &format!(".ai/work-items/active/{active}.contract.json"),
        json!({"workItemId": active, "repositoryId": repository_id,
               "mode":"code", "scope":["src/lib.rs"], "createdAt":"2026-03-02T00:00:00Z"}),
    );
    write(
        &format!(".ai/work-items/active/{active}.summary.json"),
        json!({"changedPaths":["src/lib.rs"]}),
    );
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "prepare active draft record"]);
    let source = head();
    git(repo, &["checkout", "-q", "main"]);
    git(
        repo,
        &["merge", "--no-ff", "-qm", "make tested merge", branch],
    );
    let tested = head();
    for (name, draft, event_source, code) in [
        ("draft", true, source.as_str(), 0),
        ("ready", false, source.as_str(), 1),
        ("foreign", true, base.as_str(), 1),
    ] {
        let event = format!("target/development-{name}-event.json");
        write(
            &event,
            json!({
                "number": 42,
                "repository": {"default_branch": "main", "full_name": "fixture/project"},
                "pull_request": {
                    "draft": draft, "number": 42,
                    "base": {"ref": "main", "sha": base},
                    "head": {"ref": branch, "sha": event_source}
                }
            }),
        );
        let output_directory = repo.join(format!("target/development-{name}"));
        let result = repo.join(format!("target/development-{name}.json"));
        let output = Command::new(binary)
            .args(["__development-impact", "--repo"])
            .arg(repo)
            .args(["--base", &base, "--manifest"])
            .arg(&manifest)
            .args([
                "--binary",
                binary,
                "--expected-head",
                &tested,
                "--output-dir",
            ])
            .arg(&output_directory)
            .arg("--result")
            .arg(&result)
            .env("PATH", &tools)
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_EVENT_NAME", "pull_request")
            .env("GITHUB_EVENT_PATH", repo.join(event))
            .env("GITHUB_REF", "refs/pull/42/merge")
            .env("GITHUB_REPOSITORY", "fixture/project")
            .env("GITHUB_BASE_REF", "main")
            .env("GITHUB_HEAD_REF", branch)
            .env("GITHUB_SHA", &tested)
            .env_remove("AI_COCKPIT_GOVERNANCE_TESTED_REVISION")
            .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
            .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{name}: {output:?}");
        let result: Value = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
        assert_eq!(result["complete"], false);
        assert_eq!(result["passed"], code == 0);
        if code == 0 {
            let report: Value = serde_json::from_slice(
                &fs::read(repo.join("target/governance-integrity-report.json")).unwrap(),
            )
            .unwrap();
            assert_eq!(report["inventory"][0]["workItemId"], active);
            assert_eq!(
                report["inventory"][0]["lifecycleState"],
                "active_non_parity"
            );
        } else {
            let diagnostic = fs::read_to_string(
                output_directory.join("repository-gate-diagnostics/docs_governance_integrity.log"),
            )
            .unwrap();
            assert!(
                diagnostic.contains("hosted archive event and tested commits are inconsistent"),
                "{diagnostic}"
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn hosted_pr_and_push_governance_read_archive_timing_per_work_item() {
    let root = fixture("true", "true", "docs/seed.md");
    let repo = root.path();
    let manifest = repo.join("tests/ci/repository_gate_manifest.json");
    let mut registration: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    registration["gates"] = json!([{
        "id": "docs_governance_integrity",
        "category": "docs",
        "minimumProfile": "light",
        "command": ["ai-cockpit", "__governance-integrity-source-only", "--repo", ".",
                    "--report", "target/governance-integrity-report.json"],
        "impactInputs": ["**"]
    }]);
    fs::write(&manifest, serde_json::to_vec(&registration).unwrap()).unwrap();
    let write = |relative: &str, value: Value| {
        let path = repo.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
    };
    let repository_id = "ordinary-hosted-governance-fixture";
    write(
        "cargo-metadata.json",
        json!({"packages": [{"source": null, "version": "1.1.4"}]}),
    );
    write(".ai/project.json", json!({"repositoryId": repository_id}));
    write(
        ".ai/project/documentation-policy.json",
        json!({
            "schemaVersion": 1, "repositoryId": repository_id, "defaultProjection": "derived",
            "requiredModes": ["docs"], "requiredOperations": ["documentation.modify"],
            "preserveExistingRegistrations": true
        }),
    );
    write(
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": repository_id, "operationMappings": {"documentation.modify": ["docs"]}
        }),
    );
    for relative in cockpit_verification::parity_inputs::PARITY_PAGES {
        let path = repo.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "# Parity\n").unwrap();
    }
    git(repo, &["branch", "-M", "main"]);
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "configure ordinary governance"]);
    let head = || {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(repo)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let first = "WI-124-ordinary-v1-1-4";
    let second = "WI-125-ordinary-v1-1-4";
    let third = "WI-126-ordinary-v1-1-4";
    let active = "WI-127-ordinary-active";
    let orphan = "WI-128-ordinary-orphan";
    let undated = "WI-129-undated-archive";
    let unrelated = "WI-129-unrelated-archive";
    let registry = "docs/reference/pending-parity-registry.json";
    let waiting = |id: &str, number: u64, revision: &str| {
        json!({
            "workItemId": id, "provider": "github",
            "pullRequest": {"number": number, "url": format!("https://github.com/fixture/project/pull/{number}")},
            "baseRevision": revision, "headRevision": revision, "registryBaseRevision": revision,
            "createdAt": "2026-03-01T00:00:00Z", "repositoryId": repository_id, "state": "in_progress",
            "expectedRecords": {
                "contract": format!(".ai/work-items/archive/{id}.contract.json"),
                "finalize": format!(".ai/decisions/{id}.finalize.json"),
                "verification": format!(".ai/evidence/{id}.verification.json")
            },
            "parityRows": {},
        })
    };
    let write_verification = |id: &str| {
        write(
            &format!(".ai/evidence/{id}.verification.json"),
            json!({
                "workItemId": id, "repositoryId": repository_id, "passed": true,
                "runtimeVersion": "1.1.4",
                "runtimeDigest": cockpit_core::Digest::sha256_bytes(b"ordinary fixture runtime").to_string()
            }),
        );
    };
    let write_archive = |id: &str, with_verification: bool| {
        let archive = format!(".ai/work-items/archive/{id}");
        write(
            &format!("{archive}.contract.json"),
            json!({
                "workItemId": id, "repositoryId": repository_id, "mode": "code",
                "scope": ["src/lib.rs"], "createdAt": "2026-03-01T00:00:00Z"
            }),
        );
        write(
            &format!("{archive}.summary.json"),
            json!({"changedPaths": ["src/lib.rs"]}),
        );
        write(
            &format!("{archive}.outcome.json"),
            json!({"workItemId": id, "decisionState": "green"}),
        );
        let digest = |kind| {
            cockpit_core::Digest::sha256_bytes(
                &fs::read(repo.join(format!("{archive}.{kind}.json"))).unwrap(),
            )
            .to_string()
        };
        write(
            &format!("{archive}.archive.json"),
            json!({"state": "archived", "files": {
                "contractDigest": digest("contract"), "summaryDigest": digest("summary"),
                "outcomeDigest": digest("outcome")
            }}),
        );
        if with_verification {
            write_verification(id);
        }
    };
    let write_close = |id: &str| {
        write(
            &format!(".ai/decisions/{id}.close.json"),
            json!({
                "workItemId": id, "repositoryId": repository_id, "state": "closed",
                "decisionState": "confirmed", "humanDecision": "approved",
                "structuredDecision": {
                    "decision": "approved", "actor": "fixture reviewer", "authoritySource": "fixture-policy",
                    "decidedAt": "2026-03-02T00:00:00Z",
                    "evidenceRefs": [format!(".ai/evidence/{id}.verification.json")],
                    "policyRefs": ["fixture-policy"], "reason": "Ordinary fixture review completed."
                }
            }),
        );
    };
    let tools = local_gate_tool_path(&root, &[]);
    assert!(!tools.join("python3").exists());
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let active_contract = format!(".ai/work-items/active/{active}.contract.json");
    let active_summary = format!(".ai/work-items/active/{active}.summary.json");
    let active_problem = ".ai/problems/ordinary-review.json";
    let write_active = || {
        write(
            &active_contract,
            json!({
                "workItemId": active, "repositoryId": repository_id, "mode": "code",
                "scope": ["src/lib.rs"], "createdAt": "2026-03-02T00:00:00Z"
            }),
        );
        write(&active_summary, json!({"changedPaths": ["src/lib.rs"]}));
    };
    let bind_active = |provider: &str, pull_request: &str| {
        write_active();
        let mut contract: Value =
            serde_json::from_slice(&fs::read(repo.join(&active_contract)).unwrap()).unwrap();
        contract["resourceContext"] = json!({
            "branch": "fixture/active-resource",
            "worktree": "/worktrees/ordinary-active",
            "baseBranch": "main",
            "baseRemote": "origin",
            "provider": provider,
            "pullRequest": pull_request,
        });
        write(&active_contract, contract);
    };
    let missing_close = "missing_terminal_decision";
    let both_missing = [(first, missing_close), (second, missing_close)];
    let both_open = [(first, "closure_missing"), (second, "closure_missing")];
    let both_closed = [(first, "closed"), (second, "closed")];
    let mixed = [
        (first, "closed"),
        (second, "closed"),
        (active, "active_non_parity"),
    ];
    for (label, expected_states, expected_findings) in [
        ("active-only", &[(active, "active_non_parity")][..], &[][..]),
        (
            "active-problem",
            &[(active, "active_non_parity")][..],
            &[(active, "unknown_problem")][..],
        ),
        ("attached-empty", &[][..], &[][..]),
        ("introduce", &[(first, "awaiting_merge_close")][..], &[][..]),
        (
            "second-archive",
            &[(first, "closure_missing"), (second, "awaiting_merge_close")][..],
            &[(first, missing_close)][..],
        ),
        ("review", &both_open[..], &both_missing[..]),
        ("direct-review", &both_open[..], &both_missing[..]),
        ("close", &both_closed[..], &[][..]),
        ("mixed", &mixed[..], &[][..]),
        ("mixed-bound-active", &mixed[..], &[][..]),
        ("mixed-provisional-active", &mixed[..], &[][..]),
        (
            "mixed-bound-active-invalid-registration",
            &mixed[..],
            &[(active, "invalid_pending_parity_registration")][..],
        ),
        (
            "reconcile-registry",
            &mixed[..],
            &[
                (first, "stale_pending_parity_registration"),
                (active, "invalid_pending_parity_registration"),
                (orphan, "pending_parity_work_item_missing"),
            ][..],
        ),
        (
            "closed-verification-missing",
            &mixed[..],
            &[(second, "missing_evidence")][..],
        ),
        (
            "verification-not-recorded",
            &[
                (first, "closed"),
                (second, "closed"),
                (third, "awaiting_merge_close"),
                (active, "active_non_parity"),
            ][..],
            &[
                (third, "missing_evidence"),
                (third, "invalid_pending_parity_registration"),
            ][..],
        ),
        (
            "mixed-unconfirmed-history",
            &[(undated, "unknown")][..],
            &[
                (undated, "historical_archive_evidence_unavailable"),
                ("repository", "governance_checks_incomplete"),
            ][..],
        ),
    ] {
        let base = head();
        let branch = format!("fixture/{label}");
        let direct = label == "direct-review";
        if !direct {
            git(repo, &["checkout", "-qb", &branch]);
        }
        match label {
            "active-only" => write_active(),
            "active-problem" => write(
                active_problem,
                json!({"id": "ordinary-review", "state": "unknown", "workItemId": active}),
            ),
            "attached-empty" => {
                for relative in [&*active_contract, &*active_summary, active_problem] {
                    fs::remove_file(repo.join(relative)).unwrap();
                }
            }
            "introduce" => write_archive(first, true),
            "second-archive" => write_archive(second, true),
            "review" | "direct-review" => fs::write(
                repo.join("docs/seed.md"),
                format!("{label} documentation update\n"),
            )
            .unwrap(),
            "close" => {
                write_close(first);
                write_close(second);
            }
            "mixed" => write_active(),
            "mixed-bound-active" => {
                bind_active("github", "https://github.com/fixture/project/pull/42");
            }
            "mixed-provisional-active" => {
                bind_active("unknown", "pending");
            }
            "mixed-bound-active-invalid-registration" => {
                bind_active("github", "https://github.com/fixture/project/pull/42");
                write(
                    registry,
                    json!({"schemaVersion": 1, "entries": [waiting(active, 42, &base)]}),
                );
            }
            "reconcile-registry" => write(
                registry,
                json!({"schemaVersion": 1, "entries": [
                    waiting(first, 41, &base),
                    waiting(active, 42, &base),
                    waiting(orphan, 43, &base),
                ]}),
            ),
            "closed-verification-missing" => {
                write(registry, json!({"schemaVersion": 1, "entries": []}));
                fs::remove_file(repo.join(format!(".ai/evidence/{second}.verification.json")))
                    .unwrap();
            }
            "verification-not-recorded" => {
                write_verification(second);
                write_archive(third, false);
                write(
                    registry,
                    json!({"schemaVersion": 1, "entries": [waiting(third, 44, &base)]}),
                );
            }
            "mixed-unconfirmed-history" => {
                write(
                    &format!(".ai/work-items/archive/{undated}.contract.json"),
                    json!({"workItemId": undated, "repositoryId": repository_id}),
                );
                write(
                    &format!(".ai/work-items/archive/{unrelated}.contract.json"),
                    json!({"workItemId": unrelated, "repositoryId": repository_id,
                        "createdAt": "2025-01-01T00:00:00Z"}),
                );
            }
            _ => unreachable!(),
        }
        git(repo, &["add", "."]);
        git(repo, &["commit", "-qm", label]);
        let source = head();
        if !direct {
            git(repo, &["checkout", "-q", "main"]);
            git(
                repo,
                &[
                    "merge",
                    "--no-ff",
                    "-qm",
                    "test ordinary integration",
                    &branch,
                ],
            );
        }
        let tested = head();
        let events = [
            ("pull_request", "main"),
            ("push", "main"),
            ("pull_request", "develop"),
        ];
        for (event, target) in events {
            if event == "pull_request" && direct
                || target == "develop" && !matches!(label, "introduce" | "close")
            {
                continue;
            }
            let required_close = [(first, "closure_missing")];
            let required_finding = [(first, missing_close)];
            let (expected_states, expected_findings) =
                if target == "develop" && label == "introduce" {
                    (&required_close[..], &required_finding[..])
                } else {
                    (expected_states, expected_findings)
                };
            let code = i32::from(!expected_findings.is_empty());
            let gate_state = if code == 0 { "passed" } else { "failed" };
            let repository = json!({"default_branch": "main", "full_name": "fixture/project"});
            let (stage, route_head, event_ref, payload) = if event == "pull_request" {
                (
                    "pull_request",
                    &source,
                    "refs/pull/42/merge",
                    json!({
                        "number": 42, "repository": repository,
                        "pull_request": {"number": 42,
                            "base": {"ref": target, "sha": base}, "head": {"ref": branch, "sha": source}}
                    }),
                )
            } else {
                (
                    "merge",
                    &tested,
                    "refs/heads/main",
                    json!({
                        "repository": repository, "ref": "refs/heads/main", "before": base,
                        "after": tested, "created": false, "deleted": false, "forced": false
                    }),
                )
            };
            let fixture = format!("{label}-{event}-{target}");
            let event_rel = format!("target/{fixture}-event.json");
            write(&event_rel, payload);
            let route = repo.join(format!("target/{fixture}-route.json"));
            let plan = Command::new(binary)
                .args(["gate-plan", "--repo"])
                .arg(repo)
                .arg("--manifest")
                .arg(&manifest)
                .args([
                    "--base",
                    &base,
                    "--head",
                    route_head,
                    "--stage",
                    stage,
                    "--receipt",
                ])
                .arg(&route)
                .output()
                .unwrap();
            assert!(plan.status.success(), "{plan:?}");
            let gate_report = repo.join(format!("target/{fixture}-gate-report.json"));
            let report = repo.join("target/governance-integrity-report.json");
            if report.exists() {
                fs::remove_file(&report).unwrap();
            }
            let output = Command::new(binary)
                .args(["__repository-gate-execute", "--hosted-session", "--repo"])
                .arg(repo)
                .arg("--manifest")
                .arg(&manifest)
                .arg("--route-receipt")
                .arg(&route)
                .arg("--report")
                .arg(&gate_report)
                .env("PATH", &tools)
                .env("GITHUB_ACTIONS", "true")
                .env("GITHUB_EVENT_NAME", event)
                .env("GITHUB_EVENT_PATH", repo.join(event_rel))
                .env("GITHUB_REF", event_ref)
                .env("GITHUB_REPOSITORY", "fixture/project")
                .env("GITHUB_BASE_REF", target)
                .env("GITHUB_HEAD_REF", &branch)
                .env("GITHUB_SHA", &tested)
                .env("AI_COCKPIT_GOVERNANCE_TESTED_REVISION", &tested)
                .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
                .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(code), "{fixture}: {output:?}");
            let governance: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
            assert_eq!(governance["state"], gate_state);
            let rows = governance["inventory"].as_array().unwrap();
            assert_eq!(rows.len(), expected_states.len(), "{fixture}");
            for (id, state) in expected_states {
                let row = rows
                    .iter()
                    .find(|row| row["workItemId"].as_str() == Some(*id))
                    .unwrap();
                assert_eq!(
                    row["lifecycleState"].as_str(),
                    Some(*state),
                    "{fixture}: {id}"
                );
            }
            let findings = governance["findings"].as_array().unwrap();
            assert_eq!(
                findings.len(),
                expected_findings.len(),
                "{fixture}: {findings:?}"
            );
            for (id, code) in expected_findings {
                assert!(
                    findings.iter().any(|finding| {
                        finding["workItemId"].as_str() == Some(*id)
                            && finding["code"].as_str() == Some(*code)
                    }),
                    "{fixture}: {id}: {code}: {findings:?}"
                );
            }
            let report: Value = serde_json::from_slice(&fs::read(gate_report).unwrap()).unwrap();
            assert_eq!(
                report["launchedGateIds"],
                json!(["docs_governance_integrity"])
            );
            assert_eq!(report["state"], gate_state);
        }
    }
}

#[test]
fn source_only_governance_integrity_uses_native_gate_execution() {
    let root = fixture("printf unused\\n", "printf unused\\n", "seed.txt");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    let declared = json!([
        "ai-cockpit",
        "__governance-integrity-source-only",
        "--repo",
        ".",
        "--report",
        "target/governance-integrity-report.json"
    ]);
    manifest["gates"] = json!([{
        "category": "docs",
        "command": declared.clone(),
        "dependsOn": [],
        "id": "docs_governance_integrity",
        "minimumProfile": "light",
        "impactInputs": ["**"]
    }]);
    fs::create_dir_all(root.path().join(".ai")).unwrap();
    fs::write(
        root.path().join(".ai/README.md"),
        "Source-only fixture guide.\n",
    )
    .unwrap();
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        root.path().join("cargo-metadata.json"),
        r#"{"packages":[{"source":null,"version":"1.1.4"}]}"#,
    )
    .unwrap();
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    git(
        root.path(),
        &[
            "add",
            ".ai/README.md",
            "tests/ci/repository_gate_manifest.json",
            "cargo-metadata.json",
            "docs/reference",
        ],
    );
    git(
        root.path(),
        &["commit", "-qm", "prepare source-only governance fixture"],
    );
    let changed = root.path().join("fixtures/change.txt");
    fs::create_dir_all(changed.parent().unwrap()).unwrap();
    fs::write(&changed, "source-only governance input\n").unwrap();
    git(root.path(), &["add", "fixtures/change.txt"]);
    git(
        root.path(),
        &["commit", "-qm", "select source-only governance gate"],
    );

    let path = local_gate_tool_path(&root, &[]);
    #[cfg(target_os = "linux")]
    let check_hosted_report = |label: &str, exit_code: i32, state: &str| {
        let binary = env!("CARGO_BIN_EXE_ai-cockpit");
        let route = root.path().join(format!("target/{label}-route.json"));
        let plan = Command::new(binary)
            .args(["gate-plan", "--repo"])
            .arg(root.path())
            .arg("--manifest")
            .arg(&manifest_path)
            .args([
                "--base",
                "HEAD~1",
                "--head",
                "HEAD",
                "--stage",
                "pull_request",
            ])
            .arg("--receipt")
            .arg(&route)
            .output()
            .unwrap();
        assert!(plan.status.success(), "{plan:?}");
        let plan: Value = serde_json::from_slice(&fs::read(&route).unwrap()).unwrap();
        let governance_report = root.path().join("target/governance-integrity-report.json");
        let local_bytes = fs::read(&governance_report).unwrap();
        fs::remove_file(&governance_report).unwrap();
        let report = root.path().join(format!("target/{label}-report.json"));
        let hosted = Command::new(binary)
            .args(["__repository-gate-execute", "--hosted-session", "--repo"])
            .arg(root.path())
            .arg("--manifest")
            .arg(&manifest_path)
            .arg("--route-receipt")
            .arg(&route)
            .arg("--report")
            .arg(&report)
            .env("PATH", &path)
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_EVENT_NAME", "pull_request")
            .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
            .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
            .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
            .output()
            .unwrap();
        assert_eq!(hosted.status.code(), Some(exit_code), "{hosted:?}");
        let hosted_report: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
        assert_eq!(hosted_report["state"], state);
        assert_eq!(
            hosted_report["route"]["receiptDigest"],
            plan["receiptDigest"]
        );
        assert_eq!(
            hosted_report["launchedGateIds"],
            json!(["docs_governance_integrity"])
        );
        assert_eq!(hosted_report["gates"][0]["command"], declared);
        assert_eq!(hosted_report["gates"][0]["state"], state);
        assert_eq!(hosted_report["gates"][0]["exitCode"], exit_code);
        assert_eq!(fs::read(governance_report).unwrap(), local_bytes);
    };
    let (output, result, gate_report) = run_development_with_path(
        &root,
        "source-only-governance",
        DevelopmentMode::Default,
        Some(60),
        Some(&path),
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(result["passed"], true);
    assert_eq!(gate_report["gates"][0]["id"], "docs_governance_integrity");
    assert_eq!(gate_report["gates"][0]["command"], declared);
    assert_eq!(gate_report["gates"][0]["state"], "passed");
    assert_eq!(
        serde_json::from_slice::<Value>(
            &fs::read(root.path().join("target/governance-integrity-report.json")).unwrap()
        )
        .unwrap(),
        json!({
            "documentationPolicyState": "not_applicable_unattached",
            "currentCycleStart": null,
            "currentRelease": "1.1.4",
            "findings": [],
            "inventory": [],
            "legacyWarnings": [],
            "problems": [],
            "schemaVersion": 1,
            "state": "passed"
        })
    );
    #[cfg(target_os = "linux")]
    check_hosted_report("source-only-hosted", 0, "passed");

    git(
        root.path(),
        &["rm", "docs/reference/reference-parity.ja.md"],
    );
    git(
        root.path(),
        &["commit", "-qm", "remove a synthetic parity page"],
    );
    let (output, result, gate_report) = run_development_with_path(
        &root,
        "source-only-governance-missing-page",
        DevelopmentMode::Default,
        Some(60),
        Some(&path),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["id"], "docs_governance_integrity");
    assert_eq!(gate_report["gates"][0]["command"], declared);
    assert_eq!(gate_report["gates"][0]["state"], "failed");
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let diagnostic_path = gate_report["gates"][0]["diagnosticPath"]
        .as_str()
        .expect("failed governance diagnostic path");
    let diagnostic = fs::read(root.path().join(diagnostic_path)).unwrap();
    assert!(
        String::from_utf8_lossy(&diagnostic)
            .contains("repository: missing_parity_document: docs/reference/reference-parity.ja.md")
    );
    assert_eq!(
        serde_json::from_slice::<Value>(
            &fs::read(root.path().join("target/governance-integrity-report.json")).unwrap()
        )
        .unwrap(),
        json!({
            "documentationPolicyState": "not_applicable_unattached",
            "currentCycleStart": null,
            "currentRelease": "1.1.4",
            "findings": [{
                "workItemId": "repository",
                "code": "missing_parity_document",
                "path": "docs/reference/reference-parity.ja.md",
                "severity": "error"
            }],
            "inventory": [],
            "legacyWarnings": [],
            "problems": [],
            "schemaVersion": 1,
            "state": "failed"
        })
    );
    #[cfg(target_os = "linux")]
    check_hosted_report("source-only-hosted-missing-page", 1, "failed");

    fs::write(
        root.path().join("docs/reference/reference-parity.md"),
        "| WI-123-unregistered | Implemented |\n",
    )
    .unwrap();
    fs::write(
        root.path().join("docs/reference/reference-parity.ja.md"),
        "",
    )
    .unwrap();
    fs::write(
        root.path()
            .join("docs/reference/pending-parity-registry.json"),
        "{\"schemaVersion\":1,\"entries\":[]}\n",
    )
    .unwrap();
    git(root.path(), &["add", "docs/reference"]);
    git(
        root.path(),
        &["commit", "-qm", "add an unregistered source-only row"],
    );
    let (output, result, gate_report) = run_development_with_path(
        &root,
        "source-only-governance-unregistered-row",
        DevelopmentMode::Default,
        Some(60),
        Some(&path),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["state"], "failed");
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    assert_eq!(
        serde_json::from_slice::<Value>(
            &fs::read(root.path().join("target/governance-integrity-report.json")).unwrap()
        )
        .unwrap(),
        json!({
            "documentationPolicyState": "not_applicable_unattached",
            "currentCycleStart": null,
            "currentRelease": "1.1.4",
            "findings": [{
                "workItemId": "WI-123-unregistered",
                "code": "missing_work_item",
                "path": "docs/reference/reference-parity.md",
                "severity": "error"
            }],
            "inventory": [],
            "legacyWarnings": [],
            "problems": [],
            "schemaVersion": 1,
            "state": "failed"
        })
    );
    fs::write(root.path().join("docs/reference/reference-parity.md"), "").unwrap();
    fs::create_dir(root.path().join(".ai/project")).unwrap();
    fs::write(
        root.path().join(".ai/project/README.md"),
        "Incomplete attachment fixture.\n",
    )
    .unwrap();
    git(root.path(), &["add", ".ai/project", "docs/reference"]);
    git(
        root.path(),
        &["commit", "-qm", "record incomplete attachment"],
    );
    let (output, result, gate_report) = run_development_with_path(
        &root,
        "incomplete-attachment-governance",
        DevelopmentMode::Default,
        Some(60),
        Some(&path),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(result["passed"], false);
    assert_eq!(gate_report["gates"][0]["state"], "failed");
    assert_eq!(gate_report["gates"][0]["exitCode"], 1);
    let report: Value = serde_json::from_slice(
        &fs::read(root.path().join("target/governance-integrity-report.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["documentationPolicyState"], "invalid");
    assert_eq!(
        report["findings"],
        json!([{
            "workItemId": "repository",
            "code": "invalid_documentation_policy",
            "path": ".ai/project/documentation-policy.json",
            "severity": "error",
        }])
    );
    #[cfg(target_os = "linux")]
    check_hosted_report("incomplete-attachment-hosted", 1, "failed");

    let status = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(status.status.success());
    assert!(status.stdout.is_empty(), "{status:?}");
}

#[test]
fn source_only_governance_report_agrees_across_development_entries() {
    let root = fixture("printf unused", "printf unused", "fixtures/change.txt");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["gates"] = json!([{
        "id": "docs_governance_integrity",
        "category": "docs",
        "command": ["ai-cockpit", "__governance-integrity-source-only", "--repo", ".",
                    "--report", "target/governance-integrity-report.json"],
        "minimumProfile": "light",
        "impactInputs": ["**"]
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        root.path().join("cargo-metadata.json"),
        br#"{"packages":[{"version":"1.2.3","source":null}]}"#,
    )
    .unwrap();
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "register the governance gate"],
    );
    let directory = root.path().join("docs/reference");
    fs::create_dir_all(&directory).unwrap();
    for page in cockpit_verification::parity_inputs::PARITY_PAGES {
        fs::write(root.path().join(page), "# Parity guide\n").unwrap();
    }
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "add the parity pages"]);

    let tools = local_gate_tool_path(&root, &[]);
    assert!(!tools.join("python3").exists());
    assert!(!tools.join("cargo").exists());
    let registry = directory.join("pending-parity-registry.json");
    let report_path = root.path().join("target/governance-integrity-report.json");
    for (case, registry_bytes, finding) in [
        ("present", None, None),
        (
            "missing",
            None,
            Some(("repository", "missing_parity_document", "docs/reference/reference-parity.ja.md")),
        ),
        (
            "orphan",
            Some(br#"{
                "schemaVersion": 1,
                "entries": [{
                    "workItemId": "WI-923-ordinary-orphan",
                    "provider": "github",
                    "pullRequest": {"number": 42, "url": "https://github.com/example/project/pull/42"},
                    "baseRevision": null, "headRevision": null, "registryBaseRevision": null,
                    "createdAt": null, "expectedRecords": null, "parityRows": null,
                    "repositoryId": null, "state": null
                }]
            }"#.as_slice()),
            Some(("WI-923-ordinary-orphan", "pending_parity_work_item_missing",
                "docs/reference/pending-parity-registry.json")),
        ),
        (
            "malformed",
            Some(b"{\n".as_slice()),
            Some(("repository", "invalid_pending_parity_registry",
                "docs/reference/pending-parity-registry.json")),
        ),
    ] {
        if case == "missing" {
            fs::remove_file(root.path().join(cockpit_verification::parity_inputs::PARITY_PAGES[2]))
                .unwrap();
        }
        if let Some(registry_bytes) = registry_bytes {
            fs::write(root.path().join(cockpit_verification::parity_inputs::PARITY_PAGES[2]), "")
                .unwrap();
            fs::write(&registry, registry_bytes).unwrap();
        }
        if case != "present" {
            git(root.path(), &["add", "docs/reference"]);
            git(root.path(), &["commit", "-qm", &format!("prepare {case} governance input")]);
        }

        let expected = i32::from(finding.is_some());
        let (hosted, _, hosted_gates) = run_development(&root, &format!("hosted-{case}"), false, 60);
        assert_eq!(hosted.status.code(), Some(expected), "{hosted:?} {hosted_gates}");
        let hosted_report = fs::read(&report_path).unwrap();
        fs::remove_file(&report_path).unwrap();

        let (native, _, native_gates) = run_development_with_path(
            &root,
            &format!("native-{case}"),
            DevelopmentMode::Default,
            Some(60),
            Some(&tools),
        );
        assert_eq!(
            native.status.code(),
            Some(expected),
            "{native:?} {native_gates}: {}",
            native_gates["gates"][0]["diagnosticPath"]
                .as_str()
                .and_then(|path| fs::read_to_string(root.path().join(path)).ok())
                .unwrap_or_default()
        );
        assert_eq!(fs::read(&report_path).unwrap(), hosted_report);
        if let Some((id, code, path)) = finding {
            let report: Value = serde_json::from_slice(&hosted_report).unwrap();
            assert_eq!(
                report["findings"],
                json!([{"workItemId": id, "code": code, "path": path, "severity": "error"}])
            );
            let diagnostic = native_gates["gates"][0]["diagnosticPath"].as_str().unwrap();
            let text = fs::read_to_string(root.path().join(diagnostic)).unwrap();
            assert!(text.contains(&format!("{id}: {code}: {path}")), "{text}");
        }
    }
}

#[test]
fn registered_pending_parity_gate_checks_history_and_requires_its_fixture() {
    let root = fixture("printf unused\n", "printf unused\n", "fixtures/change.txt");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for relative in [
        "tests/ci/fixtures/governance-integrity/parity_layout.json",
        "tests/ci/fixtures/governance-integrity/awaiting-merge-close.json",
    ] {
        let destination = root.path().join(relative);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(source.join(relative), destination).unwrap();
    }
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["gates"] = json!([{
        "id": "docs_pending_parity_registry_regression",
        "category": "docs",
        "command": cockpit_verification::gate_plan::PENDING_PARITY_REGRESSION_COMMAND,
        "minimumProfile": "light",
        "impactInputs": ["**"]
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "pending parity fixture source"],
    );
    fs::write(root.path().join("fixtures/change.txt"), "source input\n").unwrap();
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "select pending parity gate"],
    );

    let tools = local_gate_tool_path(&root, &[]);
    let cargo = tools.join("cargo");
    let real_cargo = Command::new("which").arg("cargo").output().unwrap();
    assert!(real_cargo.status.success());
    let real_cargo = std::path::Path::new(std::str::from_utf8(&real_cargo.stdout).unwrap().trim());
    fs::create_dir(tools.join("real")).unwrap();
    std::os::unix::fs::symlink(real_cargo, tools.join("real/cargo")).unwrap();
    fs::write(&cargo, r#"#!/bin/sh
set -eu
test "$1 $2 $3 $4 $5 $6 $7 $8 $9 ${10}" = 'test --locked --offline --quiet -p cockpit-cli --test governance_integrity_fixture_tool -- --pending-parity-regression'
shift 10
source=$(pwd -P)
exec "$source/target/local-tools/real/cargo" test --locked --offline --quiet --manifest-path "$COCKPIT_GOVERNANCE_FIXTURE_MANIFEST" -p cockpit-cli --test governance_integrity_fixture_tool -- --pending-parity-regression --fixture-source "$source" "$@"
"#).unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();

    let (legacy, _, legacy_report) = run_development(&root, "legacy", false, 60);
    let (native, _, native_report) = run_development(&root, "native", true, 60);
    for (output, report) in [(&legacy, &legacy_report), (&native, &native_report)] {
        assert!(output.status.success(), "{output:?} {report}");
        assert_eq!(
            report["launchedGateIds"],
            json!(["docs_pending_parity_registry_regression"])
        );
        assert_eq!(report["gates"][0]["state"], "passed");
    }
    assert_eq!(
        without_gate_report_path(native_report),
        without_gate_report_path(legacy_report)
    );

    fs::remove_file(
        root.path()
            .join("tests/ci/fixtures/governance-integrity/awaiting-merge-close.json"),
    )
    .unwrap();
    git(root.path(), &["add", "-u"]);
    git(
        root.path(),
        &["commit", "-qm", "remove required pending parity fixture"],
    );
    for (native, label) in [(true, "native-probe"), (false, "hosted-probe")] {
        let (output, _, report) = run_development(&root, label, native, 60);
        assert_eq!(output.status.code(), Some(1), "{output:?} {report}");
        assert_eq!(
            report["gates"][0]["state"], "failed",
            "{label}: {output:?} {report}"
        );
        let diagnostic = root
            .path()
            .join(report["gates"][0]["diagnosticPath"].as_str().unwrap());
        let diagnostic = fs::read_to_string(diagnostic).unwrap();
        assert!(
            diagnostic.contains("resolve fixture spec"),
            "{label}: {diagnostic}"
        );
    }
}

#[test]
fn local_workspace_package_gate_uses_internal_runner_without_shell_or_python() {
    let root = workspace_package_fixture("assert_eq!(2 + 2, 4);");
    let manifest: Value = serde_json::from_slice(
        &fs::read(root.path().join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        manifest["gates"][0]["command"],
        json!([
            "cargo",
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "__workspace-package-tests",
            "--repo",
            ".",
            "--report",
            "target/workspace-package-coverage.json"
        ])
    );
    let (output, summary, report, coverage) =
        run_workspace_package_local_gate(&root, "workspace-package-native", "merge");
    assert!(
        output.status.success(),
        "exit {:?}; stdout: {}; stderr: {}; summary: {}; report: {}; coverage: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        serde_json::to_string_pretty(&summary).unwrap_or_default(),
        serde_json::to_string_pretty(&report).unwrap_or_default(),
        serde_json::to_string_pretty(&coverage).unwrap_or_default()
    );
    assert_eq!(summary["passed"], true);
    assert_eq!(report["state"], "passed");
    assert_eq!(
        report["launchedGateIds"],
        json!(["workspace_package_tests"])
    );
    assert_eq!(coverage["state"], "passed");
    assert_eq!(coverage["complete"], true);
    assert_eq!(coverage["planned"], json!(["fixture-package"]));
    assert_eq!(coverage["executed"], json!(["fixture-package"]));
}

#[test]
fn local_workspace_package_gate_accepts_the_existing_rust_rewritten_manifest() {
    let root = workspace_package_fixture("assert_eq!(3 * 3, 9);");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
        .expect("manifest JSON");
    manifest["gates"][0]["command"] = json!([
        env!("CARGO_BIN_EXE_ai-cockpit"),
        "__workspace-package-tests",
        "--repo",
        root.path().display().to_string(),
        "--report",
        root.path()
            .join("target/workspace-package-coverage.json")
            .display()
            .to_string()
    ]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("Rust rewritten manifest");
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "add native package route fixture"],
    );
    let (output, summary, report, coverage) =
        run_workspace_package_local_gate(&root, "workspace-package-rewritten", "task");
    assert!(
        output.status.success(),
        "exit {:?}; stdout: {}; stderr: {}; summary: {}; report: {}; coverage: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        serde_json::to_string_pretty(&summary).unwrap_or_default(),
        serde_json::to_string_pretty(&report).unwrap_or_default(),
        serde_json::to_string_pretty(&coverage).unwrap_or_default()
    );
    assert_eq!(summary["passed"], true);
    assert_eq!(report["state"], "passed");
    assert_eq!(coverage["state"], "passed");
    assert_eq!(coverage["planned"], json!(["fixture-package"]));
    assert_eq!(coverage["executed"], json!(["fixture-package"]));
}

#[test]
fn local_workspace_package_gate_rejects_noncanonical_commands() {
    let root = workspace_package_fixture("assert_eq!(4, 4);");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
        .expect("manifest JSON");
    manifest["gates"][0]["command"] = json!(["/bin/true"]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("manifest JSON"),
    )
    .expect("noncanonical manifest");
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "add invalid package route fixture"],
    );
    let (output, summary, report, coverage) =
        run_workspace_package_local_gate(&root, "workspace-package-invalid", "task");
    assert!(!output.status.success());
    assert_eq!(summary["passed"], false);
    assert_eq!(report["state"], "failed");
    assert_eq!(coverage, Value::Null);
}

#[test]
fn local_workspace_package_gate_preserves_package_failure_evidence() {
    let root = workspace_package_fixture("assert_eq!(5, 6);");
    let (output, summary, report, coverage) =
        run_workspace_package_local_gate(&root, "workspace-package-failed", "merge");
    assert!(!output.status.success());
    assert_eq!(summary["passed"], false);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(coverage["state"], "failed");
    assert_eq!(coverage["complete"], false);
    assert_eq!(coverage["failedPackage"], "fixture-package");
    assert!(coverage["failureDiagnosticTail"].as_str().is_some());
}

#[test]
fn reference_inventory_missing_repository_is_not_corpus_absence() {
    let sandbox = tempfile::tempdir().expect("isolated repository fixture");
    let missing = sandbox.path().join("nonexistent");
    let native = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__reference-inventory", "optional", "--repo"])
        .arg(&missing)
        .output()
        .expect("run native reference inventory");
    assert_eq!(native.status.code(), Some(1), "{native:?}");
    assert!(native.stdout.is_empty(), "{native:?}");
    assert!(
        String::from_utf8_lossy(&native.stderr).contains("reference inventory repository"),
        "{native:?}"
    );
}

#[test]
fn historical_gate_applicability_reports_real_absence_and_rejects_incomplete_corpus() {
    let root = fixture("", "", "Cargo.toml");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut definition: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let source_manifest: Value = serde_json::from_slice(
        &fs::read(source.join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    let id = "conformance_reference_file_inventory";
    let mut gate = source_manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == id)
        .unwrap()
        .clone();
    gate["dependsOn"] = json!([]);
    gate["impactInputs"] = json!(["**"]);
    definition["gates"] = json!([gate]);
    fs::write(&manifest, serde_json::to_vec(&definition).unwrap()).unwrap();
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

    for (label, expected_exit, expected_gate_exit, expected_state) in [
        ("absent", 0, 3, "not_applicable"),
        ("partial", 1, 1, "failed"),
        ("corrupt", 1, 1, "failed"),
    ] {
        let inputs = root.path().join("tests/conformance");
        if label == "partial" {
            fs::create_dir_all(&inputs).unwrap();
            fs::write(
                inputs.join("reference-source.lock"),
                "corrupt fixture lock\n",
            )
            .unwrap();
        }
        if label == "corrupt" {
            fs::write(inputs.join("v1-reference.lock"), "corrupt fixture lock\n").unwrap();
        }
        if label != "absent" {
            git(root.path(), &["add", "-f", "tests/conformance"]);
            git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
        }
        let (output, _, report) =
            run_rust_local_gates_with_tools(&root, label, "HEAD~1", &manifest, 30, &[], None);
        assert_eq!(
            output.status.code(),
            Some(expected_exit),
            "{output:?} {report}"
        );
        assert_eq!(report["launchedGateIds"], json!([id]));
        let recorded = &report["gates"][0];
        assert_eq!(recorded["command"], definition["gates"][0]["command"]);
        assert_eq!(recorded["exitCode"], expected_gate_exit);
        assert_eq!(recorded["state"], expected_state);
        if label == "absent" {
            assert_eq!(recorded["coverageClaimed"], false);
            assert_eq!(recorded["historicalEvaluation"]["state"], "unavailable");
        } else {
            assert_ne!(recorded["coverageClaimed"], true);
            let diagnostic = fs::read(
                root.path()
                    .join(recorded["diagnosticPath"].as_str().unwrap()),
            )
            .unwrap();
            if label == "partial" {
                let details: Value = serde_json::from_slice(&diagnostic).unwrap();
                assert_eq!(
                    details["missingInputs"],
                    json!(["tests/conformance/v1-reference.lock"])
                );
                assert_eq!(details["coverageClaimed"], false);
            } else {
                assert!(
                    String::from_utf8_lossy(&diagnostic)
                        .contains("No source-comparison coverage is asserted")
                );
            }
        }
        eprintln!(
            "{label}: runner exit {expected_exit}, gate exit {expected_gate_exit}, {expected_state}"
        );
    }
}

#[test]
fn clean_source_reference_inventory_preserves_legacy_outcomes() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source_manifest: Value = serde_json::from_slice(
        &fs::read(source.join("tests/ci/repository_gate_manifest.json")).expect("source manifest"),
    )
    .expect("source manifest JSON");
    let gate = source_manifest["gates"]
        .as_array()
        .expect("source gates")
        .iter()
        .find(|gate| gate["id"] == "conformance_reference_file_inventory")
        .expect("reference inventory gate");
    assert_eq!(
        gate["command"],
        json!([
            "cargo",
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "__reference-inventory",
            "optional"
        ])
    );

    for (mode, lock_count, unsafe_input) in [
        ("optional", 0, false),
        ("optional", 1, false),
        ("optional", 2, false),
        ("required", 0, false),
        ("required", 1, false),
        ("required", 2, false),
        ("optional", 0, true),
    ] {
        let root = tempfile::tempdir().expect("inventory fixture");
        let conformance = root.path().join("tests/conformance");
        fs::create_dir_all(&conformance).expect("conformance directory");
        let locks = ["reference-source.lock", "v1-reference.lock"];
        for name in locks.into_iter().take(lock_count) {
            fs::write(conformance.join(name), "ordinary test input\n").expect("write lock");
        }
        if unsafe_input {
            fs::create_dir(conformance.join(locks[0])).expect("non-regular corpus input");
        }

        let command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .current_dir(root.path())
            .args(["__reference-inventory", mode])
            .output()
            .expect("native inventory command");
        let unavailable = mode == "optional" && lock_count == 0 && !unsafe_input;
        assert_eq!(
            command.status.code(),
            Some(if unavailable { 3 } else { 1 }),
            "{mode}, {lock_count} locks, unsafe={unsafe_input}: {command:?}"
        );
        if lock_count == 2 {
            assert!(command.stdout.is_empty());
            assert_eq!(
                String::from_utf8(command.stderr).expect("inventory diagnostic UTF-8"),
                concat!(
                    "BLOCKED: the historical external-reference inventory was intentionally omitted from this clean source copy.\n",
                    "No source-comparison coverage is asserted. Configure and review a permitted, non-company reference corpus before re-enabling this gate.\n"
                )
            );
        } else {
            assert!(command.stderr.is_empty());
            let receipt: Value = serde_json::from_slice(&command.stdout).expect("inventory JSON");
            assert_eq!(receipt["coverageClaimed"], false);
            assert_eq!(receipt["mode"], mode);
            assert_eq!(
                receipt["state"],
                if unavailable { "unavailable" } else { "failed" }
            );
            let reason = match (unavailable, unsafe_input) {
                (true, _) => "optional_historical_corpus_not_configured",
                (_, true) => "historical_corpus_unreadable",
                _ => "historical_corpus_required_or_incomplete",
            };
            assert_eq!(receipt["reason"], reason);
            if unsafe_input {
                assert_eq!(
                    receipt["detail"],
                    "unsafe corpus file: tests/conformance/reference-source.lock"
                );
                assert!(receipt.get("missingInputs").is_none());
            } else {
                let missing: Vec<_> = locks
                    .iter()
                    .skip(lock_count)
                    .map(|name| format!("tests/conformance/{name}"))
                    .collect();
                assert_eq!(receipt["missingInputs"], json!(missing));
            }
        }
    }
}

#[test]
fn historical_applicability_shared_public_source_missing_history_reports_match_local_runner() {
    let tasks = [
        "normal-completion",
        "verified-pending-human-decision",
        "scope-exceeded",
        "evidence-expired-or-identity-mismatch",
        "test-weakening-signal",
        "unverified-scope",
        "historical-closed-task",
    ];
    for (mode, configured, expected_state, gate_exit, runner_exit) in [
        ("optional", false, "not_applicable", 3, 0),
        ("required", false, "failed", 1, 1),
        ("optional", true, "not_applicable", 3, 0),
        ("required", true, "failed", 1, 1),
    ] {
        let root = fixture_with_optional_gate("", "", "Cargo.toml", true);
        let config = ".ai/evaluation/cognitive-benefit-cases.json";
        let expected_missing = if configured {
            let config_file = root.path().join(config);
            fs::create_dir_all(config_file.parent().expect("config parent"))
                .expect("isolated case configuration directory");
            let cases = tasks.iter().enumerate().rev().map(|(index, task)| {
                json!({"task": task, "workItemId": format!("WI-SYNTHETIC-{index}")})
            }).collect::<Vec<_>>();
            fs::write(
                config_file,
                json!({"schemaVersion": 1, "cases": cases}).to_string(),
            )
            .expect("write synthetic case selectors");
            git(root.path(), &["add", "-f", config]);
            json!(
                tasks
                    .iter()
                    .enumerate()
                    .flat_map(|(index, _)| {
                        ["outcome", "contract"].map(move |kind| {
                            format!(".ai/work-items/archive/WI-SYNTHETIC-{index}.{kind}.json")
                        })
                    })
                    .collect::<Vec<_>>()
            )
        } else {
            json!([config])
        };
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut definition: Value =
            serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
                .expect("manifest JSON");
        definition["gates"][0]["command"][11] = json!(mode);
        definition["gates"]
            .as_array_mut()
            .expect("gate definitions")
            .truncate(1);
        fs::write(
            &manifest,
            serde_json::to_vec_pretty(&definition).expect("encode manifest"),
        )
        .expect("write fixture manifest");
        git(
            root.path(),
            &["add", "tests/ci/repository_gate_manifest.json"],
        );
        git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

        let (old, _, old_report) = run_development(&root, "legacy", false, 30);
        let (new, _, new_report) = run_rust_local_gates_with_tools(
            &root,
            "native",
            "HEAD~1",
            &manifest,
            30,
            &["dd", "mkdir", "sleep", "tr", "python3"],
            None,
        );
        assert_eq!(old.status.code(), Some(runner_exit), "{old:?}");
        assert_eq!(new.status.code(), old.status.code(), "{new:?}");
        let order = json!(["evaluation_cognitive_benefit"]);
        assert_eq!(old_report["executionOrder"], order);
        assert_eq!(new_report["executionOrder"], order);
        assert_eq!(new_report["launchedGateIds"], order);
        assert_eq!(gate_facts(&new_report), gate_facts(&old_report));
        let old_gate = &old_report["gates"][0];
        let new_gate = &new_report["gates"][0];
        assert_eq!(new_gate["state"], expected_state);
        assert_eq!(new_gate["exitCode"], gate_exit);
        let check_missing = |details: &Value| {
            assert_eq!(details["coverageClaimed"], false);
            assert_eq!(details["missingInputs"], expected_missing);
        };
        if mode == "optional" {
            assert_eq!(new_gate["coverageClaimed"], false);
            assert_eq!(
                new_gate["historicalEvaluation"],
                old_gate["historicalEvaluation"]
            );
            check_missing(&new_gate["historicalEvaluation"]);
        } else {
            let read_diagnostic = |gate: &Value| {
                let path = gate["diagnosticPath"]
                    .as_str()
                    .expect("failure diagnostic path");
                fs::read(root.path().join(path)).expect("read missing-input diagnostic")
            };
            let diagnostic = read_diagnostic(new_gate);
            assert_eq!(diagnostic, read_diagnostic(old_gate));
            let details: Value = serde_json::from_slice(&diagnostic).expect("diagnostic JSON");
            assert_eq!(details["state"], "failed");
            assert_eq!(
                details["reason"],
                "historical_corpus_required_or_incomplete"
            );
            check_missing(&details);
        }
        eprintln!("{mode}: runner exit {runner_exit}, gate exit {gate_exit}, {expected_state}");
    }
}

#[test]
fn historical_applicability_shared_malformed_config_and_partial_corrupt_history_fail_in_both_local_runners()
 {
    let tasks = [
        "normal-completion",
        "verified-pending-human-decision",
        "scope-exceeded",
        "evidence-expired-or-identity-mismatch",
        "test-weakening-signal",
        "unverified-scope",
        "historical-closed-task",
    ];
    for scenario in ["malformed-config", "partial-archive", "symlink-parent"] {
        let root = fixture_with_optional_gate("", "", "Cargo.toml", true);
        let config = ".ai/evaluation/cognitive-benefit-cases.json";
        let config_file = root.path().join(config);
        match scenario {
            "malformed-config" => {
                fs::create_dir_all(config_file.parent().expect("config parent"))
                    .expect("isolated synthetic configuration directory");
                fs::write(&config_file, "not-json\n")
                    .expect("write malformed synthetic configuration");
                git(root.path(), &["add", "-f", config]);
            }
            "partial-archive" => {
                fs::create_dir_all(config_file.parent().expect("config parent"))
                    .expect("isolated synthetic configuration directory");
                let cases = tasks
                    .iter()
                    .enumerate()
                    .map(|(index, task)| {
                        json!({
                            "task": task,
                            "workItemId": format!("WI-SYNTHETIC-GATE-{index}")
                        })
                    })
                    .collect::<Vec<_>>();
                fs::write(
                    &config_file,
                    json!({"schemaVersion": 1, "cases": cases}).to_string(),
                )
                .expect("write synthetic selectors");
                let archive = root
                    .path()
                    .join(".ai/work-items/archive/WI-SYNTHETIC-GATE-0.outcome.json");
                fs::create_dir_all(archive.parent().expect("synthetic archive parent"))
                    .expect("create synthetic archive directory");
                fs::write(&archive, "corrupt synthetic archive\n")
                    .expect("write invalid synthetic archive input");
                git(
                    root.path(),
                    &[
                        "add",
                        "-f",
                        config,
                        ".ai/work-items/archive/WI-SYNTHETIC-GATE-0.outcome.json",
                    ],
                );
            }
            "symlink-parent" => {
                fs::create_dir(root.path().join("outside"))
                    .expect("create empty synthetic directory");
                std::os::unix::fs::symlink(root.path().join("outside"), root.path().join(".ai"))
                    .expect("create synthetic symlink parent");
                git(root.path(), &["add", "-f", ".ai"]);
            }
            _ => unreachable!(),
        }
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut definition: Value =
            serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
                .expect("manifest JSON");
        definition["gates"]
            .as_array_mut()
            .expect("gate definitions")
            .truncate(1);
        definition["gates"][0]["impactInputs"] = json!(["**"]);
        fs::write(
            &manifest,
            serde_json::to_vec_pretty(&definition).expect("encode manifest"),
        )
        .expect("write synthetic gate manifest");
        git(
            root.path(),
            &["add", "tests/ci/repository_gate_manifest.json"],
        );
        git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

        let (legacy, _, legacy_report) = run_development(&root, "legacy", false, 30);
        let (native, _, native_report) = run_rust_local_gates_with_tools(
            &root,
            "native",
            "HEAD~1",
            &manifest,
            30,
            &["dd", "mkdir", "sleep", "tr", "python3"],
            None,
        );
        assert_eq!(legacy.status.code(), Some(1), "{legacy:?}");
        assert_eq!(native.status.code(), legacy.status.code(), "{native:?}");
        assert_eq!(
            legacy_report["executionOrder"],
            json!(["evaluation_cognitive_benefit"])
        );
        assert_eq!(
            native_report["executionOrder"],
            legacy_report["executionOrder"]
        );
        assert_eq!(
            native_report["launchedGateIds"],
            json!(["evaluation_cognitive_benefit"])
        );
        assert_eq!(gate_facts(&native_report), gate_facts(&legacy_report));
        let legacy_gate = &legacy_report["gates"][0];
        let native_gate = &native_report["gates"][0];
        assert_eq!(native_gate["state"], "failed");
        assert_eq!(native_gate["exitCode"], 1);
        assert_ne!(native_gate["coverageClaimed"], json!(true));
        assert!(native_gate["notApplicableReason"].is_null());
        let read_diagnostic = |gate: &Value| {
            let path = gate["diagnosticPath"]
                .as_str()
                .expect("failure diagnostic path");
            fs::read(root.path().join(path)).expect("read synthetic diagnostic")
        };
        let old_diagnostic = read_diagnostic(legacy_gate);
        let new_diagnostic = read_diagnostic(native_gate);
        assert_eq!(new_diagnostic, old_diagnostic);
        let details: Value = serde_json::from_slice(&new_diagnostic).expect("diagnostic JSON");
        assert_eq!(details["state"], "failed");
        assert_eq!(details["coverageClaimed"], false);
        assert_eq!(
            details["reason"],
            if scenario == "partial-archive" {
                "historical_corpus_required_or_incomplete"
            } else {
                "historical_corpus_unreadable"
            }
        );
        if scenario == "partial-archive" {
            assert_eq!(
                details["missingInputs"]
                    .as_array()
                    .expect("missing archive paths")
                    .len(),
                13
            );
        }
    }
}

#[test]
fn historical_applicability_shared_retains_corpus_and_receipt_boundaries() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let root = tempfile::tempdir().expect("isolated historical corpus");
    let config_path = ".ai/evaluation/cognitive-benefit-cases.json";
    let config = root.path().join(config_path);
    let evaluator = |mode: &str| {
        Command::new(binary)
            .args(["__historical-cognitive-benefit", mode, "--repo"])
            .arg(root.path())
            .output()
            .expect("run cognitive benefit evaluator")
    };
    assert!(!config.exists());
    let expected = json!({
        "schemaVersion": 1, "mode": "optional", "evaluation": "cognitive-benefit",
        "state": "unavailable", "reason": "optional_historical_corpus_not_configured",
        "coverageClaimed": false, "missingInputs": [config_path],
    });
    let baseline = evaluator("optional");
    assert_eq!(baseline.status.code(), Some(3));
    assert!(baseline.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&baseline.stdout).unwrap(),
        expected
    );
    let gate = json!({
        "id": "evaluation_cognitive_benefit", "category": "evaluation", "minimumProfile": "light",
        "command": ["cargo", "run", "--locked", "--offline", "--quiet", "-p", "cockpit-cli",
            "--bin", "ai-cockpit", "--", "__historical-cognitive-benefit", "optional"]
    });
    let verify = |gate: &Value, code: i32, reported: &Value, stderr: &str| {
        let mut child = Command::new(binary)
            .args(["__verify-historical-unavailable", "--repo"])
            .arg(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start independent historical receipt verification");
        serde_json::to_writer(
            child.stdin.take().unwrap(),
            &json!({"gate":gate,"exitCode":code,"stdout":reported.to_string(),"stderr":stderr}),
        )
        .expect("send captured output");
        let output = child.wait_with_output().expect("verify historical receipt");
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(
        verify(&gate, 3, &expected, ""),
        json!({
            "state": "not_applicable", "notApplicableReason": "optional_historical_corpus_not_configured",
            "coverageClaimed": false, "historicalEvaluation": expected,
        })
    );
    for (field, value) in [
        ("id", json!("workspace_package_tests")),
        ("command", json!(["echo", "wrong"])),
    ] {
        let mut modified = gate.clone();
        modified[field] = value;
        assert!(verify(&modified, 3, &expected, "").is_null());
    }
    let mut required = gate.clone();
    required["command"][11] = json!("required");
    assert!(verify(&required, 3, &expected, "").is_null());
    for (field, value) in [("coverageClaimed", json!(true)), ("extra", json!(true))] {
        let mut modified = expected.clone();
        modified[field] = value;
        assert!(verify(&gate, 3, &modified, "").is_null());
    }
    assert!(verify(&gate, 3, &json!({"state":"unavailable"}), "").is_null());
    assert!(verify(&gate, 1, &expected, "").is_null());
    assert!(verify(&gate, 3, &expected, "warning").is_null());

    for (id, evaluation, missing) in [
        (
            "conformance_historical_coordination_compatibility",
            "coordination-compatibility",
            &["target/legacy-runtime/release/ai-cockpit"][..],
        ),
        (
            "conformance_evidence_stage_runtime_compatibility",
            "evidence-stage-compatibility",
            &[
                "target/evidence-stage-predecessor/ai-cockpit",
                "target/evidence-stage-predecessor/provenance.json",
            ][..],
        ),
    ] {
        let command = json!({
            "id": id, "category": "conformance", "minimumProfile": "standard",
            "command": ["cargo", "run", "--locked", "--offline", "--quiet", "-p", "cockpit-cli",
                "--bin", "ai-cockpit", "--", "__historical-compatibility", evaluation, "optional"]
        });
        let receipt = json!({
            "schemaVersion": 1, "mode": "optional", "evaluation": evaluation,
            "state": "unavailable", "reason": "optional_historical_corpus_not_configured",
            "coverageClaimed": false, "missingInputs": missing,
        });
        assert_eq!(
            verify(&command, 3, &receipt, ""),
            json!({
                "state": "not_applicable", "notApplicableReason": "optional_historical_corpus_not_configured",
                "coverageClaimed": false, "historicalEvaluation": receipt,
            })
        );
        let present = root.path().join(missing[0]);
        fs::create_dir_all(present.parent().expect("frozen comparison input parent")).unwrap();
        fs::write(present, "synthetic present input").unwrap();
        assert!(verify(&command, 3, &receipt, "").is_null());
    }

    fs::create_dir_all(config.parent().expect("configuration parent"))
        .expect("create isolated case configuration directory");
    let tasks = [
        "normal-completion",
        "verified-pending-human-decision",
        "scope-exceeded",
        "evidence-expired-or-identity-mismatch",
        "test-weakening-signal",
        "unverified-scope",
        "historical-closed-task",
    ];
    for cases in [
        json!([{"task":tasks[0],"workItemId":"WI-SYNTHETIC-0"}]),
        json!(tasks.iter().enumerate().map(|(i,task)| json!({
            "task":task, "workItemId": if i==1 {"../escape".into()} else {format!("WI-SYNTHETIC-{i}")}
        })).collect::<Vec<_>>()),
    ] {
        fs::write(&config, json!({"schemaVersion": 1, "cases": cases}).to_string())
            .expect("write invalid case selectors");
        let output = evaluator("optional");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let diagnostic: Value = serde_json::from_slice(&output.stdout).expect("rejection JSON");
        assert_eq!(diagnostic["state"], "failed");
        assert_eq!(diagnostic["reason"], "historical_corpus_unreadable");
        assert_eq!(diagnostic["coverageClaimed"], false);
    }

    let cases = tasks
        .iter()
        .enumerate()
        .map(|(i, task)| {
            json!({
                "task":task,"workItemId":format!("WI-SYNTHETIC-{i}")
            })
        })
        .collect::<Vec<_>>();
    fs::write(
        &config,
        json!({"schemaVersion":1,"cases":cases}).to_string(),
    )
    .unwrap();
    let archive = root.path().join(".ai/work-items/archive");
    fs::create_dir_all(&archive).unwrap();
    for i in 0..tasks.len() {
        for kind in ["contract", "outcome"] {
            fs::write(
                archive.join(format!("WI-SYNTHETIC-{i}.{kind}.json")),
                "corrupt fixture",
            )
            .unwrap();
        }
    }
    fs::write(archive.join("WI-SYNTHETIC-0.outcome.json"), "{}").unwrap();
    let strict = root.path().join("target/release/ai-cockpit");
    fs::create_dir_all(strict.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(binary, strict).unwrap();
    let corrupt = evaluator("optional");
    assert_eq!(corrupt.status.code(), Some(1), "{corrupt:?}");
    assert!(corrupt.stdout.is_empty(), "{corrupt:?}");
    assert!(
        String::from_utf8_lossy(&corrupt.stderr)
            .contains("WI-SYNTHETIC-0.outcome.json is not an OutcomeV2/task report pair"),
        "{corrupt:?}"
    );
    assert!(verify(&gate, 3, &expected, "").is_null());
}

#[test]
fn historical_applicability_shared_native_cli_rejects_invalid_arguments_before_io() {
    for arguments in [
        &["__historical-cognitive-benefit"][..],
        &[
            "__historical-compatibility",
            "coordination-compatibility",
            "optional",
        ][..],
        &["__historical-cognitive-benefit", "ordinary-invalid-mode"][..],
        &[
            "__historical-cognitive-benefit",
            "optional",
            "--ordinary-invalid-option",
        ][..],
    ] {
        let repo = tempfile::tempdir().expect("empty parser fixture");
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(arguments)
            .args(["--repo"])
            .arg(repo.path())
            .output()
            .expect("launch historical evaluation argument parser");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(repo.path().read_dir().unwrap().next().is_none());
    }
}

#[test]
fn local_and_hosted_development_preserve_optional_gate_and_dependency_results() {
    let root = fixture_with_optional_gate(
        "printf 'unused\\n'",
        "printf 'dependent must not launch\\n'",
        "Cargo.toml",
        true,
    );
    let (hosted_output, hosted_result, hosted_report) = run_development(&root, "hosted", false, 30);
    let hosted_receipts = gate_receipts(&root, "hosted", &hosted_report);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (native_output, native_result, native_report) =
        run_rust_local_gates(&root, "native", "HEAD~1", &manifest, 30, None);
    let native_receipts = gate_receipts(&root, "native", &native_report);
    assert_native_capture_storage(&root, true);
    assert!(!hosted_output.status.success());
    assert!(!native_output.status.success());
    assert_eq!(native_output.status.code(), hosted_output.status.code());
    assert_eq!(native_output.stderr, hosted_output.stderr);
    let native_stdout = last_json_line(&native_output.stdout);
    let hosted_stdout: Value =
        serde_json::from_slice(&hosted_output.stdout).expect("hosted summary JSON");
    assert_eq!(
        without_gate_report_path(native_stdout),
        without_gate_report_path(native_result.clone())
    );
    assert_eq!(native_result["passed"], hosted_result["passed"]);
    assert_eq!(native_result["passed"], false);
    assert_eq!(
        native_result["impactMode"],
        hosted_report["route"]["impactMode"]
    );
    assert_eq!(
        native_result["selectedGateIds"],
        hosted_report["executionOrder"]
    );
    assert!(native_result["diagnostic"].as_str().is_some());
    assert_eq!(hosted_stdout["passed"], native_result["passed"]);
    assert_eq!(
        without_gate_report_path(native_report.clone()),
        without_gate_report_path(hosted_report.clone())
    );
    assert_eq!(native_report["state"], hosted_report["state"]);
    assert_eq!(gate_facts(&native_report), gate_facts(&hosted_report));
    assert_eq!(native_report["gates"][0]["state"], "not_applicable");
    assert_eq!(native_report["gates"][0]["coverageClaimed"], false);
    assert_eq!(native_report["gates"][1]["state"], "blocked");
    assert_eq!(
        native_report["gates"][1]["blockedBy"][0],
        "evaluation_cognitive_benefit"
    );
    assert_eq!(
        without_route_digest_values(native_receipts),
        without_route_digest_values(hosted_receipts)
    );
}

#[test]
fn local_and_hosted_development_preserve_timeout_and_cleanup() {
    let root = fixture(
        "mkdir -p target; : > target/gate-started; sleep 2; printf late > target/gate-too-late",
        "printf 'dependent must not launch\\n'",
        "Cargo.toml",
    );
    let (hosted_output, _, hosted_report) = run_development(&root, "hosted", false, 1);
    let hosted_receipts = gate_receipts(&root, "hosted", &hosted_report);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (native_output, native_result, native_report) =
        run_rust_local_gates(&root, "native", "HEAD~1", &manifest, 1, None);
    let native_receipts = gate_receipts(&root, "native", &native_report);
    assert_native_capture_storage(&root, true);
    assert!(!hosted_output.status.success());
    assert!(!native_output.status.success());
    assert_eq!(native_output.status.code(), hosted_output.status.code());
    assert_eq!(native_output.stderr, hosted_output.stderr);
    assert_eq!(
        without_gate_report_path(last_json_line(&native_output.stdout)),
        without_gate_report_path(native_result.clone())
    );
    assert_eq!(native_result["passed"], false);
    assert_eq!(native_result["gateReportState"], "failed");
    assert!(native_result["diagnostic"].as_str().is_some());
    assert_eq!(
        without_gate_report_path(native_report.clone()),
        without_gate_report_path(hosted_report.clone())
    );
    assert_eq!(hosted_report["state"], "failed");
    assert_eq!(hosted_report["gates"][0]["timedOut"], true);
    assert_eq!(hosted_report["gates"][0]["failureCode"], "gate_timeout");
    assert_eq!(hosted_report["gates"][1]["state"], "blocked");
    assert_eq!(gate_facts(&native_report), gate_facts(&hosted_report));
    assert_eq!(
        without_route_digest_values(native_receipts),
        without_route_digest_values(hosted_receipts)
    );
    if let Some(relative) = hosted_report["gates"][0]["diagnosticPath"].as_str() {
        assert_eq!(
            fs::read(root.path().join(relative)).expect("hosted timeout diagnostic"),
            fs::read(
                root.path().join(
                    native_report["gates"][0]["diagnosticPath"]
                        .as_str()
                        .expect("native timeout diagnostic path"),
                ),
            )
            .expect("native timeout diagnostic")
        );
    }
    std::thread::sleep(std::time::Duration::from_millis(2200));
    assert!(!root.path().join("target/gate-too-late").exists());
}

#[test]
fn native_local_subsecond_timeout_blocks_dependents_and_cleans_up() {
    let root = fixture(
        "printf started; sleep 0.8; printf late > target/gate-too-late",
        "printf 'dependent must not launch' > target/dependent-started",
        "Cargo.toml",
    );
    let tools = local_gate_tool_path(&root, &["sleep"]);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    for (label, seconds, expected) in [
        ("short", "0.25", 1),
        ("long", "2", 0),
        ("out-of-range", "901", 2),
    ] {
        let report_path = format!("target/{label}/gates.json");
        let binary = env!("CARGO_BIN_EXE_ai-cockpit");
        let output = Command::new(binary)
            .args(["__development-impact", "--repo"])
            .arg(root.path())
            .args(["--manifest"])
            .arg(&manifest)
            .args(["--base", "HEAD~1", "--binary", binary])
            .args(["--gate-timeout-seconds", seconds])
            .args(["--output-dir", &format!("target/{label}")])
            .args(["--result", &format!("target/{label}-result.json")])
            .env("PATH", &tools)
            .env_remove("GITHUB_ACTIONS")
            .current_dir(root.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        if expected == 2 {
            assert!(String::from_utf8_lossy(&output.stderr).contains("at most 900 seconds"));
            assert!(!root.path().join(&report_path).exists());
            continue;
        }
        let report: Value =
            serde_json::from_slice(&fs::read(root.path().join(report_path)).unwrap()).unwrap();
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        if expected == 1 {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
            assert_eq!(report["gates"][0]["timedOut"], true);
            assert_eq!(report["gates"][0]["failureCode"], "gate_timeout");
            assert_eq!(report["gates"][0]["state"], "failed");
            assert_eq!(report["gates"][1]["state"], "blocked");
            let receipts = gate_receipts(&root, label, &report);
            assert_eq!(receipts[0]["state"], "failed");
            assert_eq!(receipts[0]["gateId"], "gate_a");
            assert_eq!(receipts[0]["exitCode"], report["gates"][0]["exitCode"]);
            assert_eq!(
                receipts[0]["route"]["receiptDigest"],
                report["route"]["receiptDigest"]
            );
            std::thread::sleep(std::time::Duration::from_secs(1));
            assert!(!root.path().join("target/gate-too-late").exists());
            assert!(!root.path().join("target/dependent-started").exists());
            assert_native_capture_storage(&root, true);
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
            assert_eq!(report["gates"][0]["state"], "passed");
            assert_eq!(report["gates"][1]["state"], "passed");
            assert!(root.path().join("target/gate-too-late").exists());
            assert!(root.path().join("target/dependent-started").exists());
        }
    }
}

#[test]
fn development_impact_relay_preserves_interruption_and_cleanup() {
    let mut reports = Vec::new();
    for direct in [false, true] {
        let label = if direct {
            "development-cancel"
        } else {
            "local-gates-cancel"
        };
        let root = fixture(
            "mkdir -p target; : > target/gate-started; sleep 30; printf late > target/gate-too-late",
            "printf 'dependent must not launch\\n'",
            "Cargo.toml",
        );
        let output_dir = root.path().join("target").join(label);
        fs::create_dir_all(&output_dir).expect("runner output directory");
        let route = output_dir.join("route.json");
        let impact = output_dir.join("impact.json");
        let report_path = output_dir.join("gates.json");
        let binary = env!("CARGO_BIN_EXE_ai-cockpit");
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let tool_path = local_gate_tool_path(&root, &["mkdir", "sleep"]);
        let mut command = Command::new(binary);
        command.current_dir(root.path()).env("PATH", tool_path);
        if direct {
            command
                .args(["__development-impact", "--repo"])
                .arg(root.path())
                .args(["--manifest"])
                .arg(&manifest)
                .args(["--base", "HEAD~1", "--binary", binary, "--output-dir"])
                .arg(&output_dir)
                .arg("--result")
                .arg(output_dir.join("result.json"))
                .args(["--gate-timeout-seconds", "60"]);
        } else {
            let route_status = Command::new(binary)
                .args(["gate-plan", "--repo"])
                .arg(root.path())
                .args(["--manifest"])
                .arg(&manifest)
                .args(["--base", "HEAD~1", "--stage", "pre_ci", "--receipt"])
                .arg(&route)
                .status()
                .expect("create local route receipt");
            assert!(route_status.success());
            let impact_status = Command::new(binary)
                .args(["impact-plan", "--repo"])
                .arg(root.path())
                .args(["--manifest"])
                .arg(&manifest)
                .args(["--route-receipt"])
                .arg(&route)
                .args(["--receipt"])
                .arg(&impact)
                .status()
                .expect("create local impact receipt");
            assert!(impact_status.success());
            command
                .args(["local-gates", "--repo"])
                .arg(root.path())
                .arg("--manifest")
                .arg(&manifest)
                .arg("--route-receipt")
                .arg(&route)
                .arg("--impact-receipt")
                .arg(&impact)
                .arg("--report")
                .arg(&report_path)
                .args(["--timeout-seconds", "60"]);
        }
        command.process_group(0);
        let mut child = command
            .spawn()
            .expect("start cancellable development route");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !root.path().join("target/gate-started").exists() {
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                panic!("gate did not start before cancellation deadline");
            }
            if let Some(status) = child.try_wait().expect("poll development route") {
                panic!("development route exited before gate started: {status}");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let group = format!("-{}", child.id());
        let owner = child.id().to_string();
        let interrupted = Command::new("/bin/kill")
            .args(["-INT", "--", owner.as_str()])
            .status()
            .expect("signal isolated gate owner");
        assert!(interrupted.success(), "interrupt gate owner: {interrupted}");
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(child.wait_with_output()).expect("send exit"));
        let output = match receiver.recv_timeout(std::time::Duration::from_secs(15)) {
            Ok(result) => result.expect("wait for cancelled route"),
            Err(error) => {
                let _ = Command::new("/bin/kill")
                    .args(["-KILL", "--", group.as_str()])
                    .status();
                panic!("cancelled route did not finish: {error}");
            }
        };
        assert_eq!(output.status.code(), Some(130));
        if direct {
            let result: Value =
                serde_json::from_slice(&fs::read(output_dir.join("result.json")).unwrap()).unwrap();
            assert_eq!(result["gateReportState"], "interrupted");
            assert_eq!(result["passed"], false);
        }
        let report: Value =
            serde_json::from_slice(&fs::read(&report_path).expect("interrupted gate report"))
                .expect("interrupted gate report JSON");
        assert_eq!(report["state"], "interrupted");
        assert_eq!(report["gates"][0]["state"], "interrupted");
        assert_eq!(report["gates"][0]["exitCode"], 130);
        assert_native_capture_storage(&root, true);
        reports.push(report);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!root.path().join("target/gate-too-late").exists());
    }
    assert_eq!(reports[0]["state"], reports[1]["state"]);
    assert_eq!(
        without_route_digest_values(reports[0].clone()),
        without_route_digest_values(reports[1].clone())
    );
    assert_eq!(reports[0]["executionOrder"], reports[1]["executionOrder"]);
    assert_eq!(reports[0]["launchedGateIds"], reports[1]["launchedGateIds"]);
    assert_eq!(gate_facts(&reports[0]), gate_facts(&reports[1]));
}

#[test]
fn native_development_entry_dispatches_without_python_and_preserves_failure() {
    for (args, expected, gate_exit) in [
        (&["--version"][..], 0, 0),
        (
            &["rev-parse", "--verify", "refs/heads/absent-fixture"][..],
            1,
            128,
        ),
    ] {
        let root = fixture("exit 99", "exit 99", "Cargo.toml");
        let path = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let first_command: Vec<_> = std::iter::once("git").chain(args.iter().copied()).collect();
        manifest["gates"][0]["command"] = json!(first_command);
        manifest["gates"][1]["command"] = json!(["git", "rev-parse", "HEAD"]);
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        git(root.path(), &["add", "."]);
        git(
            root.path(),
            &["commit", "-qm", "use interpreter-free fixture commands"],
        );
        let (local, _, local_report) =
            run_rust_local_gates_with_tools(&root, "local", "HEAD~1", &path, 30, &[], None);
        let tools = local_gate_tool_path(&root, &[]);
        let (output, result, report) = run_development_with_path(
            &root,
            "native",
            DevelopmentMode::Default,
            None,
            Some(&tools),
        );
        assert_eq!(
            local.status.code(),
            Some(expected),
            "{local:?} {local_report}"
        );
        assert_eq!(output.status.code(), Some(expected), "{output:?} {result}");
        assert_eq!(report["route"]["impactMode"], "full");
        assert_eq!(report["gates"][0]["exitCode"], gate_exit);
        assert_eq!(gate_facts(&report), gate_facts(&local_report));
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        assert_eq!(report["executionOrder"], local_report["executionOrder"]);
        assert_eq!(report["launchedGateIds"], local_report["launchedGateIds"]);
        if expected == 0 {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
            assert_eq!(report["gates"][1]["state"], "blocked");
            assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
        }
        assert_eq!(
            without_route_digest_values(gate_receipts(&root, "native", &report)),
            without_route_digest_values(gate_receipts(&root, "local", &local_report))
        );
        if expected == 0 {
            fs::write(
                root.path().join("first-party-policy-fixture.sh"),
                "#!/bin/sh\nexit 0\n",
            )
            .unwrap();
            git(root.path(), &["add", "."]);
            git(
                root.path(),
                &["commit", "-qm", "add forbidden fixture source"],
            );
            let (rejected, result, report) = run_development_with_path(
                &root,
                "guard",
                DevelopmentMode::Default,
                Some(30),
                Some(&tools),
            );
            assert_eq!(rejected.status.code(), Some(1), "{rejected:?} {result}");
            assert_eq!(report["failurePhase"], "preflight");
            assert_eq!(report["launchedGateIds"], json!([]));
            assert!(
                result["diagnostic"]
                    .as_str()
                    .unwrap()
                    .contains("first-party-policy-fixture.sh"),
                "{result}"
            );
        }
    }
}

#[test]
fn development_default_route_projects_warning_failure_and_blocked_gate_results() {
    let root = fixture(
        "printf 'warning: synthetic marker\\n'",
        "printf dependent\\n > target/dependent-started",
        "Cargo.toml",
    );
    let tools = local_gate_tool_path(&root, &[]);
    let (output, result, report) = run_development_with_path(
        &root,
        "default-warning",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );

    assert_eq!(output.status.code(), Some(1), "{output:?} {result}");
    assert_eq!(result["passed"], false, "{result}");
    assert_eq!(result["gateReportState"], "failed", "{result}");
    assert_eq!(result["selectedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(report["gates"][0]["state"], "failed", "{report}");
    assert_eq!(
        report["gates"][0]["failureCode"],
        "quality_gate_failed:gate_a"
    );
    assert_eq!(report["gates"][1]["state"], "blocked", "{report}");
    assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn development_default_route_projects_unavailable_command_and_blocked_gate_results() {
    let root = fixture(
        "exit 0",
        "printf dependent\\n > target/dependent-started",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut definition: Value =
        serde_json::from_slice(&fs::read(&manifest).expect("manifest")).expect("manifest JSON");
    definition["gates"][0]["command"] = json!(["./missing-fixture-executable"]);
    fs::write(
        &manifest,
        serde_json::to_vec_pretty(&definition).expect("manifest JSON"),
    )
    .expect("write missing-command manifest");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
    let tools = local_gate_tool_path(&root, &[]);

    let (output, result, report) = run_development_with_path(
        &root,
        "default-launch-failure",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );

    assert_eq!(output.status.code(), Some(1), "{output:?} {result}");
    assert_eq!(result["passed"], false, "{result}");
    assert_eq!(result["gateReportState"], "failed", "{result}");
    assert_eq!(result["selectedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(
        report["gates"][0]["failureCode"],
        "gate_launch_failed:gate_a"
    );
    assert_eq!(
        report["gates"][0]["launchError"],
        "gate command could not be started"
    );
    assert_eq!(report["gates"][1]["state"], "blocked", "{report}");
    assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn development_default_route_keeps_optional_historical_unavailable_nonfatal() {
    let root = fixture_with_optional_gate("", "", "Cargo.toml", true);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut definition: Value =
        serde_json::from_slice(&fs::read(&manifest).expect("manifest")).expect("manifest JSON");
    definition["gates"]
        .as_array_mut()
        .expect("gates")
        .truncate(1);
    fs::write(
        &manifest,
        serde_json::to_vec_pretty(&definition).expect("manifest JSON"),
    )
    .expect("write one-gate manifest");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
    let tools = root.path().join("target/local-tools");

    let (output, result, report) = run_development_with_path(
        &root,
        "default-unavailable",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );

    assert_eq!(output.status.code(), Some(0), "{output:?} {result}");
    assert_eq!(result["passed"], true, "{result}");
    assert_eq!(result["gateReportState"], "passed", "{result}");
    assert_eq!(report["gates"][0]["id"], "evaluation_cognitive_benefit");
    assert_eq!(report["gates"][0]["state"], "not_applicable", "{report}");
    assert_eq!(
        report["gates"][0]["historicalEvaluation"]["state"],
        "unavailable"
    );
    assert_eq!(report["gates"][0]["coverageClaimed"], false);
}

#[test]
fn development_incremental_dispatch_keeps_selection_boundaries() {
    for (scenario, expected) in [
        ("subset", 0),
        ("blocked", 1),
        ("all", 0),
        ("all-failed", 1),
        ("empty-selection", 1),
        ("empty", 1),
    ] {
        let root = incremental_fixture("exit 99", "exit 99");
        let path = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        manifest["gates"][0]["command"] = if matches!(scenario, "blocked" | "all-failed") {
            json!(["git", "rev-parse", "--verify", "refs/heads/absent-fixture"])
        } else {
            json!(["git", "--version"])
        };
        manifest["gates"][1]["command"] = json!(["git", "rev-parse", "HEAD"]);
        manifest["gates"][1]["impactInputs"] = json!(["tests/fixtures/**"]);
        if !matches!(scenario, "all" | "all-failed") {
            manifest["gates"].as_array_mut().unwrap().push(json!({
                "category": "ci",
                "command": ["git", "status", "--short"],
                "dependsOn": [],
                "id": "unselected",
                "minimumProfile": "light",
                "impactInputs": ["other/**"]
            }));
        }
        if scenario == "empty-selection" {
            for gate in manifest["gates"].as_array_mut().unwrap() {
                gate["minimumProfile"] = json!("strict");
            }
        }
        if scenario == "empty" {
            manifest["gates"] = json!([]);
        }
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "-qm", "declare fixture gates"]);
        fs::write(
            root.path().join("tests/fixtures/change.txt"),
            "second change\n",
        )
        .unwrap();
        git(root.path(), &["add", "."]);
        git(
            root.path(),
            &["commit", "-qm", "change only a mapped input"],
        );

        let tools = local_gate_tool_path(&root, &[]);
        let (native, result, report) = run_development_with_path(
            &root,
            "native",
            DevelopmentMode::Default,
            Some(30),
            Some(tools.as_path()),
        );
        assert_eq!(native.status.code(), Some(expected), "{native:?} {result}");
        if scenario == "empty" {
            assert!(report.is_null());
            assert!(
                result["diagnostic"]
                    .as_str()
                    .unwrap()
                    .contains("gates must not be empty"),
                "{result}"
            );
            continue;
        }

        let run = root.path().join("target/native");
        let route_path = run.join("route.json");
        let impact_path = run.join("impact.json");
        let (replayed, _, replayed_report) = run_rust_local_gates_with_tools(
            &root,
            "replay",
            "HEAD~1",
            &path,
            30,
            &[],
            Some((&route_path, &impact_path)),
        );
        assert_eq!(
            replayed.status.code(),
            Some(expected),
            "{replayed:?} {replayed_report}"
        );
        if scenario == "empty-selection" {
            let plan: Value = serde_json::from_slice(&fs::read(&impact_path).unwrap()).unwrap();
            assert_eq!(plan["selectedGateIds"], json!([]));
            assert_eq!(report["failurePhase"], "preflight");
            assert_eq!(report["launchedGateIds"], json!([]));
            assert_eq!(report, replayed_report);
            continue;
        }

        assert_eq!(report["route"]["impactMode"], "incremental");
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        assert_eq!(gate_facts(&report), gate_facts(&replayed_report));
        assert_eq!(report["route"], replayed_report["route"]);
        assert_eq!(
            gate_receipts(&root, "native", &report),
            gate_receipts(&root, "replay", &replayed_report)
        );
        if matches!(scenario, "blocked" | "all-failed") {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
            assert_eq!(report["gates"][1]["state"], "blocked");
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
        }
        assert!(run.join("native-gate-summary.json").is_file());
        let route: Value = serde_json::from_slice(&fs::read(&route_path).unwrap()).unwrap();
        let impact: Value = serde_json::from_slice(&fs::read(&impact_path).unwrap()).unwrap();
        assert_eq!(impact["mode"], "incremental");
        assert_eq!(
            report["route"]["requiredGateIds"],
            impact["selectedGateIds"]
        );
        assert_eq!(
            report["route"]["fullRequiredGateIds"],
            route["requiredGateIds"]
        );
        assert_eq!(
            report["state"],
            if expected == 0 { "partial" } else { "failed" }
        );
        let receipts = gate_receipts(&root, "native", &report);
        for (gate, receipt) in report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .zip(receipts.as_array().unwrap())
        {
            assert_eq!(receipt["route"], report["route"]);
            assert_eq!(receipt["route"]["receiptDigest"], route["receiptDigest"]);
            assert_eq!(
                receipt["route"]["impactReceiptDigest"],
                impact["receiptDigest"]
            );
            assert_eq!(receipt["command"], gate["command"]);
            assert_eq!(receipt["state"], gate["state"]);
        }
        if scenario == "all-failed" {
            let actual = &report["gates"][0];
            let expected = &replayed_report["gates"][0];
            for key in ["diagnosticDigest", "diagnosticTruncated"] {
                assert_eq!(actual[key], expected[key], "{key}");
            }
            let diagnostic_bytes = |gate: &Value| {
                fs::read(root.path().join(gate["diagnosticPath"].as_str().unwrap())).unwrap()
            };
            assert_eq!(diagnostic_bytes(actual), diagnostic_bytes(expected));
            assert!(!diagnostic_bytes(actual).is_empty());
        }
        if scenario == "all" {
            let (hosted, _, hosted_report) =
                run_development_with_path(&root, "hosted", DevelopmentMode::Hosted, None, None);
            assert!(hosted.status.success(), "{hosted:?}");
            assert!(
                root.path()
                    .join("target/hosted/native-gate-summary.json")
                    .is_file()
            );
            assert_eq!(gate_facts(&hosted_report), gate_facts(&replayed_report));
            assert_eq!(hosted_report["route"]["impactMode"], "incremental");
            assert_eq!(impact["selectedGateIds"], route["requiredGateIds"]);
            let mut mismatched = impact;
            mismatched["executionOrder"] = json!(["gate_b", "gate_a"]);
            fs::write(&impact_path, serde_json::to_vec(&mismatched).unwrap()).unwrap();
            let (direct, _, rejected) = run_rust_local_gates(
                &root,
                "rejected-all",
                "HEAD~1",
                &path,
                30,
                Some((&run.join("route.json"), &impact_path)),
            );
            assert_eq!(direct.status.code(), Some(1), "{direct:?} {rejected}");
            assert_eq!(rejected["launchedGateIds"], json!([]));
            assert!(
                rejected["failureRoots"][0]["detail"]
                    .as_str()
                    .unwrap()
                    .contains("validate impact selection"),
                "{rejected}"
            );
        }
    }
}

#[test]
fn rust_local_entry_runs_gates_without_python_on_path() {
    for (root, label, expected_mode, base) in [
        (
            fixture(
                "printf 'direct-a-out\\n'; printf 'direct-a-err\\n' >&2",
                "printf 'direct-b-out\\n'; printf 'direct-b-err\\n' >&2",
                "Cargo.toml",
            ),
            "full",
            "full",
            "HEAD~1",
        ),
        (
            incremental_fixture(
                "printf 'direct-a-out\\n'",
                "printf 'unused-dependent-gate\\n'",
            ),
            "incremental",
            "incremental",
            "HEAD~1",
        ),
    ] {
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let tools = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
        let (development, development_result, development_report) = run_development_with_path(
            &root,
            "development",
            DevelopmentMode::Default,
            Some(30),
            Some(&tools),
        );
        let development_receipts = gate_receipts(&root, "development", &development_report);
        let (output, summary, report) =
            run_rust_local_gates(&root, "direct", base, &manifest, 30, None);
        let direct_receipts = gate_receipts(&root, "direct", &report);
        assert!(
            output.status.success(),
            "local-gates stdout: {}; stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(development.status.success(), "{development:?}");
        assert_eq!(summary["passed"], true);
        assert_eq!(summary["impactMode"], expected_mode);
        assert_eq!(
            summary["impactMode"],
            development_report["route"]["impactMode"]
        );
        assert_eq!(
            summary["selectedGateIds"],
            development_result["selectedGateIds"]
        );
        assert_eq!(report["state"], development_report["state"]);
        assert_eq!(
            report["executionOrder"],
            development_report["executionOrder"]
        );
        assert_eq!(
            report["launchedGateIds"],
            development_report["launchedGateIds"]
        );
        assert_eq!(gate_facts(&report), gate_facts(&development_report));
        assert_eq!(
            without_route_digest_values(direct_receipts),
            without_route_digest_values(development_receipts)
        );
        let names = fs::read_dir(tools)
            .expect("minimal local PATH")
            .map(|entry| entry.expect("local tool entry").file_name())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            names,
            ["dd", "git", "mkdir", "sleep", "tr"]
                .into_iter()
                .map(Into::into)
                .collect()
        );
        assert!(!String::from_utf8_lossy(&output.stderr).contains("python"));
        if label == "incremental" {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
            assert!(String::from_utf8_lossy(&output.stdout).contains("direct-a-out"));
            assert!(String::from_utf8_lossy(&output.stderr).contains("direct-a-err"));
        }
    }
}

#[test]
fn local_gate_report_rejects_a_checkout_that_advanced_since_its_expected_head() {
    let root = fixture("exit 99", "exit 99", "Cargo.toml");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["gates"][0]["command"] = json!(["git", "--version"]);
    manifest["gates"][1]["command"] = json!(["git", "rev-parse", "HEAD"]);
    fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "use local Git commands"]);

    let revision = |reference: &str| {
        let output = Command::new("git")
            .args(["rev-parse", reference])
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let expected_head = revision("HEAD");
    let base = revision("HEAD~1");
    let tools = local_gate_tool_path(&root, &[]);
    let run = |label: &str| {
        let report = format!("target/{label}/gates.json");
        let summary = format!("target/{label}/result.json");
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["local-gates", "--repo"])
            .arg(root.path())
            .arg("--manifest")
            .arg(&manifest_path)
            .args(["--base", &base, "--expected-head", &expected_head])
            .args([
                "--report",
                &report,
                "--result",
                &summary,
                "--timeout-seconds",
                "30",
            ])
            .env("PATH", &tools)
            .current_dir(root.path())
            .output()
            .unwrap();
        let read = |relative: &str| -> Value {
            serde_json::from_slice(&fs::read(root.path().join(relative)).unwrap()).unwrap()
        };
        (output, read(&report), read(&summary))
    };

    let (passed, report, summary) = run("current-head");
    assert_eq!(passed.status.code(), Some(0), "{passed:?} {summary}");
    assert_eq!(report["state"], "passed");
    assert_eq!(summary["coverage"], "development_partial");
    assert_eq!(summary["complete"], false);
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(summary["headRevision"], expected_head);
    assert_eq!(summary["passed"], true);

    fs::write(root.path().join("Cargo.toml"), "# next fixture revision\n").unwrap();
    git(root.path(), &["add", "Cargo.toml"]);
    git(root.path(), &["commit", "-qm", "advance fixture checkout"]);
    let current_head = revision("HEAD");
    assert_ne!(current_head, expected_head);

    let (rejected, report, summary) = run("stale-head");
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?} {summary}");
    assert_eq!(summary["headRevision"], current_head);
    assert_eq!(summary["passed"], false);
    assert_eq!(
        summary["diagnostic"],
        "local gate checkout does not match the requested HEAD"
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert_eq!(report["gates"], json!([]));
}

#[test]
fn rust_local_entry_matches_development_warning_and_failure_results_without_python() {
    for (first, gate_exit) in [
        ("printf 'warning: synthetic marker\\n'", 1),
        ("printf 'synthetic failure\\n'; exit 7", 7),
    ] {
        let root = fixture(first, "printf 'dependent must not run\\n'", "Cargo.toml");
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let tools = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
        let (development_output, development_summary, development_report) =
            run_development_with_path(
                &root,
                "development",
                DevelopmentMode::Default,
                Some(30),
                Some(&tools),
            );
        let development_receipts = gate_receipts(&root, "development", &development_report);
        let (output, summary, report) =
            run_rust_local_gates(&root, "direct", "HEAD~1", &manifest, 30, None);
        let direct_receipts = gate_receipts(&root, "direct", &report);
        assert_eq!(
            development_output.status.code(),
            Some(1),
            "{development_output:?}"
        );
        assert_eq!(
            output.status.code(),
            development_output.status.code(),
            "{output:?}"
        );
        assert_eq!(development_summary["passed"], false);
        assert_eq!(summary["passed"], false);
        assert_eq!(
            summary["impactMode"],
            development_report["route"]["impactMode"]
        );
        assert_eq!(summary["impactMode"], "full");
        assert_eq!(report["state"], development_report["state"]);
        assert_eq!(report["state"], "failed");
        assert_eq!(
            report["executionOrder"],
            development_report["executionOrder"]
        );
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        assert_eq!(
            report["launchedGateIds"],
            development_report["launchedGateIds"]
        );
        assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
        assert_eq!(gate_facts(&report), gate_facts(&development_report));
        assert_eq!(
            without_route_digest_values(direct_receipts),
            without_route_digest_values(development_receipts)
        );
        assert_eq!(report["gates"][0]["state"], "failed");
        assert_eq!(report["gates"][0]["exitCode"], gate_exit);
        assert_eq!(
            report["gates"][0]["failureCode"],
            "quality_gate_failed:gate_a"
        );
        assert_eq!(report["gates"][1]["state"], "blocked");
        assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
        assert!(!tools.join("python3").exists());
        if gate_exit == 1 {
            assert!(String::from_utf8_lossy(&output.stdout).contains("warning: synthetic marker"));
        }
    }
}

#[test]
fn rust_local_entry_orders_dependencies_before_listed_dependents() {
    let root = fixture(
        "exit 1",
        "printf unexpected > target/dependent-started; exit 99",
        "docs/change.md",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut source: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let gates = source["gates"].as_array_mut().unwrap();
    gates[0]["id"] = json!("fixture_b_failure");
    gates[1]["id"] = json!("fixture_a_dependent");
    gates[1]["dependsOn"] = json!(["fixture_b_failure"]);
    gates.swap(0, 1);
    fs::write(&manifest, serde_json::to_vec(&source).unwrap()).unwrap();
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

    let (output, _, report) =
        run_rust_local_gates(&root, "dependency-order", "HEAD~1", &manifest, 30, None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(report["state"], "failed");
    assert_eq!(
        report["executionOrder"],
        json!(["fixture_b_failure", "fixture_a_dependent"])
    );
    assert_eq!(report["launchedGateIds"], json!(["fixture_b_failure"]));
    assert_eq!(report["gates"][0]["id"], "fixture_b_failure");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][1]["id"], "fixture_a_dependent");
    assert_eq!(report["gates"][1]["state"], "blocked");
    assert_eq!(
        report["gates"][1]["blockedBy"],
        json!(["fixture_b_failure"])
    );
    assert_eq!(report["gates"][1]["failureCode"], "prerequisite_failed");
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn rust_local_entry_escalates_profile_for_failed_prerequisite() {
    let root = fixture(
        "exit 7",
        "printf unexpected > target/dependent-started",
        "crates/change",
    );
    let baseline = root.path().join("tests/ci/repository_gate_manifest.json");
    let manifest = root.path().join("target/escalation-input.json");
    let mut source: Value = serde_json::from_slice(&fs::read(baseline).unwrap()).unwrap();
    source["unknownProfile"] = json!("standard");
    source["gates"][0]["minimumProfile"] = json!("strict");
    source["gates"][1]["minimumProfile"] = json!("standard");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(&manifest, serde_json::to_vec(&source).unwrap()).unwrap();

    let path = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .args([
            "--base",
            "HEAD~1",
            "--stage",
            "pre_ci",
            "--profile",
            "standard",
            "--report",
            "target/escalation/gates.json",
            "--timeout-seconds",
            "30",
        ])
        .env("PATH", path)
        .current_dir(root.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(
        &fs::read(root.path().join("target/escalation/gates.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["route"]["selectedProfile"], "strict", "{report}");
    assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
    assert_eq!(report["gates"][0]["id"], "gate_a");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][1]["id"], "gate_b");
    assert_eq!(report["gates"][1]["state"], "blocked");
    assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn rust_local_entry_reports_missing_executable_and_blocks_its_dependent() {
    let root = fixture(
        "exit 0",
        "printf unexpected > target/dependent-started",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut source: Value = serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
        .expect("valid JSON");
    source["gates"][0]["command"] = json!(["./missing-fixture-executable"]);
    fs::write(
        &manifest,
        serde_json::to_vec(&source).expect("encode manifest"),
    )
    .expect("write manifest with missing executable");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
    let (output, summary, report) = run_rust_local_gates_with_tools(
        &root,
        "launch-failure",
        "HEAD~1",
        &manifest,
        30,
        &[],
        None,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(summary["passed"], false, "{summary}");
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
    let failed = &report["gates"][0];
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(failed["failureCode"], "gate_launch_failed:gate_a");
    assert_eq!(failed["launchError"], "gate command could not be started");
    assert_eq!(failed["exitCode"], Value::Null);
    let blocked = &report["gates"][1];
    assert_eq!(blocked["state"], "blocked", "{blocked}");
    assert_eq!(blocked["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
    let roots = report["failureRoots"].as_array().expect("failure roots");
    assert_eq!(roots.len(), 1, "{report}");
    assert_eq!(roots[0]["code"], failed["failureCode"]);
    assert!(!root.path().join("target/local-tools/python3").exists());
}

#[test]
fn rust_local_entry_bounds_diagnostics_and_deduplicates_shared_failure_roots() {
    use sha2::{Digest, Sha256};

    let root = fixture(
        r#"printf '%s\n' '{"diagnostic":{"field":"state"},"state":"failed"}' 'lifecycle_transition_stale alpha'
printf '%40000s\n' 'end-of-alpha'
exit 7"#,
        "printf unexpected > target/dependent-started",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut source: Value = serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
        .expect("valid JSON");
    let mut independent = source["gates"][0].clone();
    independent["id"] = json!("gate_c");
    independent["command"] = json!([
        "/bin/sh",
        "-c",
        "printf 'lifecycle_transition_stale beta\\n'; exit 9"
    ]);
    source["gates"]
        .as_array_mut()
        .expect("registered gates")
        .push(independent);
    fs::write(
        &manifest,
        serde_json::to_vec(&source).expect("encode manifest"),
    )
    .expect("write independent failure fixture");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

    let (output, summary, report) = run_rust_local_gates_with_tools(
        &root,
        "shared-failure",
        "HEAD~1",
        &manifest,
        30,
        &[],
        None,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(summary["passed"], false, "{summary}");
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_c"]));
    let first = &report["gates"][0];
    let dependent = &report["gates"][1];
    let second = &report["gates"][2];
    assert_eq!(first["exitCode"], 7);
    assert_eq!(second["exitCode"], 9);
    assert_eq!(first["state"], "failed");
    assert_eq!(second["state"], "failed");
    assert_eq!(dependent["state"], "blocked");
    assert_eq!(dependent["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
    assert_eq!(first["diagnostic"], json!({"field": "state"}));
    assert_eq!(first["diagnosticTruncated"], true);
    assert_eq!(second["diagnosticTruncated"], false);
    for (gate, marker) in [(first, "alpha"), (second, "beta")] {
        assert_eq!(gate["failureCode"], "lifecycle_transition_stale");
        let path = gate["diagnosticPath"].as_str().expect("diagnostic path");
        let bytes = fs::read(root.path().join(path)).expect("persisted diagnostics");
        assert!(String::from_utf8_lossy(&bytes).contains(marker));
        assert_eq!(
            gate["diagnosticDigest"],
            format!("sha256:{:x}", Sha256::digest(&bytes))
        );
    }
    let first_log = fs::read_to_string(
        root.path().join(
            first["diagnosticPath"]
                .as_str()
                .expect("first diagnostic path"),
        ),
    )
    .expect("bounded diagnostic text");
    assert!(first_log.ends_with("\n[diagnostic truncated]\n"));
    assert!(!first_log.contains("end-of-alpha"));
    assert_ne!(first["diagnosticPath"], second["diagnosticPath"]);
    assert_ne!(first["diagnosticDigest"], second["diagnosticDigest"]);
    let roots = report["failureRoots"].as_array().expect("failure roots");
    assert_eq!(roots.len(), 1, "{report}");
    assert_eq!(roots[0]["code"], "lifecycle_transition_stale");
    assert_eq!(roots[0]["gateId"], "gate_a");
    assert_eq!(roots[0]["diagnosticPath"], first["diagnosticPath"]);
    assert!(!root.path().join("target/local-tools/python3").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_manifest_runner_reruns_gates_and_keeps_promotion_receipt() {
    for promotion in [false, true] {
        let root = fixture(
            "printf 'run\\n' >> target/resume-attempts",
            "printf 'run\\n' >> target/resume-repair-attempts; test -f target/resume-ready",
            "Cargo.toml",
        );
        let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
        let gates = manifest["gates"].as_array_mut().unwrap();
        let (first, rest) = if promotion {
            fs::create_dir_all(root.path().join(".ai")).unwrap();
            fs::write(root.path().join(".ai/project.json"), "{}").unwrap();
            gates[0]["id"] = json!("docs_closed_work_item_promotion");
            gates[1]["id"] = json!("docs_acceptance");
            gates[1]["dependsOn"] = json!(["docs_closed_work_item_promotion"]);
            gates[1]["command"] = json!([
                "python3",
                "-c",
                "import json; from pathlib import Path; p = Path('target/merge-fixture/repository-gate-receipts/docs_closed_work_item_promotion.json'); receipt = json.loads(p.read_bytes()); assert receipt['gateId'] == 'docs_closed_work_item_promotion'; assert receipt['state'] == 'passed'; assert Path('target/resume-ready').is_file()"
            ]);
            gates.swap(0, 1);
            ("docs_closed_work_item_promotion", vec!["docs_acceptance"])
        } else {
            gates.push(json!({
                "id": "gate_c", "category": "ci", "minimumProfile": "light",
                "impactInputs": ["fixtures/**"], "dependsOn": ["gate_b"],
                "command": ["/bin/sh", "-c", "printf 'run\\n' >> target/resume-dependent-attempts"]
            }));
            ("gate_a", vec!["gate_b", "gate_c"])
        };
        fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        git(
            root.path(),
            &["add", "tests/ci/repository_gate_manifest.json"],
        );
        git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
        let stage = if promotion { "merge" } else { "pull_request" };
        let route = source_merge_route(root.path(), stage);
        let directory = route.parent().unwrap();
        let first_path = directory.join("first.json");
        let next_path = directory.join("next.json");
        let run = |report_path: &std::path::Path, retired_option: bool| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            command
                .args(["__repository-gate-execute", "--hosted-session", "--repo"])
                .arg(root.path())
                .arg("--manifest")
                .arg(&manifest_path)
                .arg("--route-receipt")
                .arg(&route)
                .arg("--report")
                .arg(report_path)
                .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
                .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
                .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
                .current_dir(root.path());
            if retired_option {
                command.arg("--resume-report").arg(&first_path);
            }
            command.output().unwrap()
        };
        let read_report = |report_path: &std::path::Path, output: &std::process::Output| {
            let report: Value = serde_json::from_slice(
                &fs::read(report_path).unwrap_or_else(|error| panic!("{error}: {output:?}")),
            )
            .unwrap();
            report
        };

        let output = run(&first_path, false);
        let failed = read_report(&first_path, &output);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["gates"][0]["state"], "passed");
        assert_eq!(failed["gates"][1]["state"], "failed");
        if !promotion {
            assert_eq!(failed["gates"][2]["state"], "blocked");
        }
        let attempts = root.path().join("target/resume-attempts");
        assert_eq!(fs::read(&attempts).unwrap(), b"run\n");
        fs::write(root.path().join("target/resume-ready"), b"ready").unwrap();

        let rejected = run(&next_path, true);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("--resume-report"));
        assert!(!next_path.exists());
        assert_eq!(fs::read(&attempts).unwrap(), b"run\n");

        let output = run(&next_path, false);
        let resumed = read_report(&next_path, &output);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(resumed["state"], "passed");
        assert_eq!(resumed["reusedGateIds"], json!([]));
        assert_eq!(
            resumed["launchedGateIds"],
            json!(std::iter::once(first).chain(rest).collect::<Vec<_>>())
        );
        assert_eq!(
            resumed["route"]["receiptDigest"],
            failed["route"]["receiptDigest"]
        );
        assert_eq!(fs::read(&attempts).unwrap(), b"run\nrun\n");

        if !promotion {
            let repair_attempts = root.path().join("target/resume-repair-attempts");
            let dependent_attempts = root.path().join("target/resume-dependent-attempts");
            let ready = root.path().join("target/resume-ready");
            assert_eq!(fs::read(&repair_attempts).unwrap(), b"run\nrun\n");
            assert_eq!(fs::read(&dependent_attempts).unwrap(), b"run\n");
            for marker in [&attempts, &repair_attempts, &dependent_attempts, &ready] {
                fs::remove_file(marker).unwrap();
            }

            let (output, _, native_failed) =
                run_rust_local_gates(&root, "native-first", "HEAD~1", &manifest_path, 30, None);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert_eq!(native_failed["state"], failed["state"]);
            assert_eq!(
                native_failed["launchedGateIds"], failed["launchedGateIds"],
                "{native_failed}"
            );
            assert_eq!(native_failed["reusedGateIds"], json!([]));
            for index in 0..3 {
                assert_eq!(
                    native_failed["gates"][index]["state"],
                    failed["gates"][index]["state"]
                );
            }
            assert_eq!(fs::read(&attempts).unwrap(), b"run\n");
            assert_eq!(fs::read(&repair_attempts).unwrap(), b"run\n");
            assert!(!dependent_attempts.exists());
            fs::write(&ready, b"ready").unwrap();

            let (output, summary, native_passed) =
                run_rust_local_gates(&root, "native-retry", "HEAD~1", &manifest_path, 30, None);
            assert_eq!(output.status.code(), Some(0), "{output:?}");
            assert_eq!(summary["passed"], true);
            assert_eq!(native_passed["state"], resumed["state"]);
            assert_eq!(
                native_passed["launchedGateIds"],
                json!(["gate_a", "gate_b", "gate_c"])
            );
            assert_eq!(native_passed["reusedGateIds"], json!([]));
            assert_eq!(
                native_passed["route"]["receiptDigest"],
                native_failed["route"]["receiptDigest"]
            );
            for index in 0..3 {
                assert_eq!(
                    native_passed["gates"][index]["state"],
                    resumed["gates"][index]["state"]
                );
            }
            assert_eq!(fs::read(attempts).unwrap(), b"run\nrun\n");
            assert_eq!(fs::read(repair_attempts).unwrap(), b"run\nrun\n");
            assert_eq!(fs::read(dependent_attempts).unwrap(), b"run\n");
        }
    }
}

#[test]
fn rust_local_entry_reruns_ordinary_gates_after_a_local_failure() {
    let root = fixture(
        "printf 'attempt\n' >> target/gate-attempts; test -f target/local-repair-ready",
        "printf ran > target/local-dependent-ran",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (first, _, failed) =
        run_rust_local_gates(&root, "first-attempt", "HEAD~1", &manifest, 30, None);
    assert_eq!(first.status.code(), Some(1), "{first:?}");
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["launchedGateIds"], json!(["gate_a"]));
    assert_eq!(failed["reusedGateIds"], json!([]));
    assert_eq!(failed["gates"][1]["state"], "blocked");
    assert!(!root.path().join("target/local-dependent-ran").exists());

    fs::write(root.path().join("target/local-repair-ready"), b"ready").unwrap();
    let (second, _, passed) =
        run_rust_local_gates(&root, "next-attempt", "HEAD~1", &manifest, 30, None);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    assert_eq!(passed["state"], "passed");
    assert_eq!(passed["launchedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(passed["reusedGateIds"], json!([]));
    assert_eq!(
        passed["route"]["receiptDigest"],
        failed["route"]["receiptDigest"]
    );
    assert_eq!(
        fs::read(root.path().join("target/gate-attempts")).unwrap(),
        b"attempt\nattempt\n"
    );
    assert!(root.path().join("target/local-dependent-ran").is_file());
}

#[test]
fn rust_local_entry_rejects_missing_route_receipt_before_launch() {
    let root = fixture(
        "printf 'unexpected launch\\n'; printf launched > target/gate-started",
        "printf 'dependent must not run\\n'",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let route = root.path().join("target/missing-route.json");
    let impact = root.path().join("target/missing-impact.json");
    let (output, summary, report) = run_rust_local_gates(
        &root,
        "missing",
        "HEAD~1",
        &manifest,
        30,
        Some((&route, &impact)),
    );
    assert!(!output.status.success());
    assert_eq!(summary["passed"], false);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(
        report["gates"]
            .as_array()
            .expect("preflight gate list")
            .is_empty()
    );
    assert!(!root.path().join("target/gate-started").exists());
}

#[test]
fn rust_local_entry_preserves_source_only_documentation_skip() {
    let root = source_only_documentation_fixture();
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let tools = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
    let (development, development_result, development_report) = run_development_with_path(
        &root,
        "development",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );
    let (output, summary, report) =
        run_rust_local_gates(&root, "direct", "HEAD~1", &manifest, 30, None);
    assert!(
        development.status.success(),
        "development exit {:?}; stdout: {}; stderr: {}; result: {}; report: {}",
        development.status.code(),
        String::from_utf8_lossy(&development.stdout),
        String::from_utf8_lossy(&development.stderr),
        development_result,
        development_report
    );
    assert!(
        output.status.success(),
        "direct exit {:?}; stdout: {}; stderr: {}; summary: {}; report: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        serde_json::to_string_pretty(&summary).unwrap_or_default(),
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    assert_eq!(summary["impactMode"], "full");
    assert_eq!(report["state"], development_report["state"]);
    assert_eq!(gate_facts(&report), gate_facts(&development_report));
    assert_eq!(report["gates"][0]["state"], "not_applicable");
    assert_eq!(
        report["gates"][0]["notApplicableReason"],
        "unattached_source_no_terminal_records"
    );
    assert_eq!(report["gates"][1]["state"], "passed");
    assert_eq!(report["launchedGateIds"], json!(["docs_acceptance"]));
    assert!(String::from_utf8_lossy(&output.stdout).contains("docs acceptance ran"));
}

#[test]
fn rust_local_entry_cancels_gate_process_group_without_python() {
    assert_local_gate_interruption("-INT");
}

#[test]
fn rust_local_entry_reports_sigterm_interruption_without_python() {
    assert_local_gate_interruption("-TERM");
}

fn assert_local_gate_interruption(signal: &str) {
    let root = fixture(
        "printf started > target/gate-started; sleep 30; printf late > target/gate-too-late",
        "printf 'dependent must not run\\n'",
        "Cargo.toml",
    );
    let tool_path = local_gate_tool_path(&root, &["sleep"]);
    let report_path = root.path().join("target/direct-cancel/gates.json");
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .args(["--manifest"])
        .arg(&manifest)
        .args(["--base", "HEAD~1", "--report"])
        .arg("target/direct-cancel/gates.json")
        .arg("--result")
        .arg("target/direct-cancel/result.json")
        .args(["--timeout-seconds", "60"])
        .env("PATH", &tool_path)
        .current_dir(root.path())
        .process_group(0);
    let mut child = command.spawn().expect("start direct Rust local route");
    let group = format!("-{}", child.id());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !root.path().join("target/gate-started").exists() {
        if std::time::Instant::now() >= deadline {
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", group.as_str()])
                .status();
            panic!("direct Rust gate did not start before the cancellation deadline");
        }
        if let Some(status) = child.try_wait().expect("poll direct local route") {
            panic!("direct Rust route exited before gate start: {status}");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let interrupted = Command::new("/bin/kill")
        .args([signal, "--", group.as_str()])
        .status()
        .expect("interrupt direct local route");
    assert!(interrupted.success());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        sender
            .send(child.wait_with_output())
            .expect("send route exit")
    });
    let output = match receiver.recv_timeout(std::time::Duration::from_secs(15)) {
        Ok(result) => result.expect("wait for direct cancellation"),
        Err(error) => {
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", group.as_str()])
                .status();
            panic!("direct Rust cancellation did not complete: {error}");
        }
    };
    assert_eq!(output.status.code(), Some(130));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("python"));
    let report: Value =
        serde_json::from_slice(&fs::read(report_path).expect("direct interrupted gate report"))
            .expect("interrupted gate report JSON");
    assert_eq!(report["state"], "interrupted");
    assert_eq!(report["gates"][0]["state"], "interrupted");
    assert_eq!(report["gates"][0]["exitCode"], 130);
    assert_eq!(report["gates"][0]["failureCode"], "gate_interrupted");
    assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
    assert_native_capture_storage(&root, true);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!root.path().join("target/gate-too-late").exists());
}

#[test]
fn rust_local_entry_rejects_new_first_party_script_before_gate_launch() {
    let root = fixture(
        "/usr/bin/touch target/gate-started",
        "/usr/bin/touch target/dependent-gate-started",
        "Cargo.toml",
    );
    fs::write(
        root.path().join("tests/ci/new_helper.sh"),
        "#!/bin/sh\nprintf synthetic\n",
    )
    .expect("new synthetic script");
    git(root.path(), &["add", "tests/ci/new_helper.sh"]);
    git(
        root.path(),
        &["commit", "-qm", "add prohibited synthetic script"],
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (output, summary, report) =
        run_rust_local_gates(&root, "script-policy", "HEAD~2", &manifest, 30, None);
    assert!(!output.status.success());
    assert_eq!(summary["passed"], false);
    assert!(
        summary["diagnostic"]
            .as_str()
            .unwrap()
            .contains("tests/ci/new_helper.sh")
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(!root.path().join("target/gate-started").exists());
    assert!(!root.path().join("target/dependent-gate-started").exists());

    fs::write(
        root.path().join("retained.rs"),
        "fn retained() {} // inherited\n",
    )
    .unwrap();
    git(root.path(), &["add", "retained.rs"]);
    git(root.path(), &["commit", "-qm", "add retained Rust source"]);
    let (output, summary, report) =
        run_rust_local_gates(&root, "comment-policy", "HEAD", &manifest, 30, None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(summary["passed"], false);
    assert!(
        summary["diagnostic"]
            .as_str()
            .unwrap()
            .contains("retained.rs:1")
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(!root.path().join("target/gate-started").exists());
    assert!(!root.path().join("target/dependent-gate-started").exists());
}

#[test]
fn registered_source_policy_allows_documentation_and_declarative_files() {
    let allowed = fixture(
        "mkdir -p target && touch target/gate-started",
        "mkdir -p target && touch target/dependent-gate-started",
        "seed.txt",
    );
    fs::create_dir_all(allowed.path().join("docs")).unwrap();
    fs::write(allowed.path().join("docs/example.md"), "document\n").unwrap();
    fs::write(allowed.path().join("tests/ci/settings.json"), "{}\n").unwrap();
    fs::write(
        allowed.path().join("literal.rs"),
        r##"const URL: &str = "https://example.invalid";
const MARKERS: &str = r#"// literal /* literal */"#;
"##,
    )
    .unwrap();
    fs::create_dir_all(allowed.path().join("config")).unwrap();
    fs::write(
        allowed.path().join("config/settings.toml"),
        "enabled = true\n",
    )
    .unwrap();
    git(allowed.path(), &["add", "."]);
    git(
        allowed.path(),
        &["commit", "-qm", "add allowed source data"],
    );
    #[cfg(target_os = "linux")]
    let (output, report) = run_hosted_gate_runner(&allowed, "allowed", "HEAD~2");
    #[cfg(not(target_os = "linux"))]
    let (output, _, report) = run_rust_local_gates_with_tools(
        &allowed,
        "allowed",
        "HEAD~2",
        &allowed
            .path()
            .join("tests/ci/repository_gate_manifest.json"),
        30,
        &["mkdir", "touch"],
        None,
    );
    assert!(
        output.status.success(),
        "hosted runner stdout: {}; stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["state"], "passed");
    assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
    for gate in report["gates"].as_array().unwrap() {
        assert_eq!(gate["state"], "passed");
        assert_eq!(gate["exitCode"], 0);
    }
    assert!(allowed.path().join("target/gate-started").exists());
    assert!(
        allowed
            .path()
            .join("target/dependent-gate-started")
            .exists()
    );
}

#[test]
fn registered_source_policy_rejects_ordinary_script_additions_before_launch() {
    for (label, files, base, rejected_path) in [
        (
            "new-script",
            vec![("tests/ci/new_helper.py", b"print('fixture')\n".as_slice())],
            "HEAD~2",
            "tests/ci/new_helper.py",
        ),
        (
            "restored-script",
            vec![(
                "tests/release/version_consistency.sh",
                b"#!/bin/sh\nprintf fixture\n".as_slice(),
            )],
            "HEAD~2",
            "tests/release/version_consistency.sh",
        ),
        (
            "inherited-rust-comment",
            vec![("retained.rs", b"fn retained() {} // inherited\n".as_slice())],
            "HEAD",
            "retained.rs:1",
        ),
    ] {
        let root = fixture(
            "mkdir -p target && touch target/gate-started",
            "mkdir -p target && touch target/dependent-gate-started",
            "seed.txt",
        );
        for (path, bytes) in files {
            let destination = root.path().join(path);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::write(destination, bytes).unwrap();
            git(root.path(), &["add", path]);
        }
        git(root.path(), &["commit", "-qm", "add source policy fixture"]);
        #[cfg(target_os = "linux")]
        let (output, report, failure_code, diagnostic) = {
            let (output, report) = run_hosted_gate_runner(&root, label, base);
            let diagnostic = report["failureMessage"].clone();
            (output, report, "rust_only_source_policy_failed", diagnostic)
        };
        #[cfg(not(target_os = "linux"))]
        let (output, report, failure_code, diagnostic) = {
            let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
            let (output, summary, report) = run_rust_local_gates_with_tools(
                &root,
                label,
                base,
                &manifest,
                30,
                &["mkdir", "touch"],
                None,
            );
            (
                output,
                report,
                "gate_runner_preflight_failed",
                summary["diagnostic"].clone(),
            )
        };
        assert_eq!(output.status.code(), Some(1), "{label}: {output:?}");
        assert_eq!(report["state"], "failed", "{label}");
        assert_eq!(report["failurePhase"], "preflight", "{label}");
        assert_eq!(report["failureRoots"][0]["code"], failure_code);
        assert!(
            diagnostic.as_str().unwrap().contains(rejected_path),
            "{diagnostic}"
        );
        assert_eq!(report["launchedGateIds"], json!([]));
        assert!(!root.path().join("target/gate-started").exists());
        assert!(!root.path().join("target/dependent-gate-started").exists());

        #[cfg(target_os = "linux")]
        if label == "inherited-rust-comment" {
            let (release, report) =
                run_hosted_gate_runner_for_stage(&root, "release-comment-policy", base, "release");
            assert_eq!(release.status.code(), Some(1), "{release:?}");
            assert_eq!(
                report["failureRoots"][0]["code"],
                "rust_only_source_policy_failed"
            );
            assert!(
                report["failureMessage"]
                    .as_str()
                    .unwrap()
                    .contains(rejected_path)
            );
            assert_eq!(report["launchedGateIds"], json!([]));
        }
    }
}

#[test]
fn registered_source_policy_observes_candidate_metadata_without_dispatch() {
    let (files, rejected_path) = (
        vec![
            (
                "tests/ci/script-policy-allowlist.json",
                br#"{"allowed":["tests/ci/new_helper.sh"]}"#.as_slice(),
            ),
            (
                "tests/ci/new_helper.sh",
                b"#!/bin/sh\nprintf fixture\n".as_slice(),
            ),
        ],
        "tests/ci/new_helper.sh",
    );
    let root = fixture(
        "mkdir -p target && touch target/gate-started",
        "mkdir -p target && touch target/dependent-gate-started",
        "seed.txt",
    );
    for (path, bytes) in files {
        let destination = root.path().join(path);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(destination, bytes).unwrap();
        git(root.path(), &["add", path]);
    }
    git(
        root.path(),
        &["commit", "-qm", "add prohibited first-party script"],
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__first-party-script-policy", "--repo"])
        .arg(root.path())
        .args(["--base", "HEAD~2", "--head", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains(rejected_path));
    assert!(!root.path().join("target/gate-started").exists());
    assert!(!root.path().join("target/dependent-gate-started").exists());
}

#[test]
fn missing_impact_reports_the_validated_local_route_without_launching() {
    let root = fixture(
        "printf launched > target/gate-started",
        "true",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let route_path = root.path().join("target/route.json");
    let plan = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["gate-plan", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .args(["--base", "HEAD~1", "--stage", "pre_ci", "--receipt"])
        .arg(&route_path)
        .output()
        .expect("plan ordinary route");
    assert!(
        plan.status.success(),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    let route: Value = serde_json::from_slice(&plan.stdout).expect("planned route");
    let impact = root.path().join("target/absent-impact.json");
    let (output, summary, report) = run_rust_local_gates(
        &root,
        "missing-impact",
        "HEAD~1",
        &manifest,
        30,
        Some((&route_path, &impact)),
    );
    let detail = format!(
        "read impact receipt: {}",
        std::fs::metadata(&impact).unwrap_err()
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(summary["passed"], false);
    assert_eq!(
        report,
        json!({
            "schemaVersion": 2, "state": "failed", "failurePhase": "preflight",
            "failureMessage": detail,
            "failureRoots": [{"code":"gate_runner_preflight_failed","gateId":"preflight","stage":"preflight","remediation":"repair the route, manifest, Contract, or bound evidence before rerunning"}],
            "launchedGateIds": [], "gates": [],
            "route": {"manifestDigest":route["manifestDigest"],"receiptDigest":route["receiptDigest"],"requiredGateIds":route["requiredGateIds"],"executionOrder":route["executionOrder"],"selectedProfile":route["selectedProfile"]}
        })
    );
    assert!(!root.path().join("target/gate-started").exists());
}

#[path = "common/coverage/two_packages.rs"]
mod development_packages;

#[test]
fn hosted_draft_full_workspace_covers_all_shards_and_rejects_failed_shard() {
    let root = workspace_package_fixture("assert_eq!(2 + 2, 4);");
    let repository = root.path();
    development_packages::create(repository);
    git(repository, &["add", "."]);
    git(
        repository,
        &["commit", "-qm", "bind the complete workspace fixture"],
    );
    let read = |relative: &str| -> Value {
        serde_json::from_slice(&fs::read(repository.join(relative)).unwrap()).unwrap()
    };
    let (output, result, _) = run_development_with_path(
        &root,
        "draft-shards",
        DevelopmentMode::HostedDraft,
        Some(120),
        None,
    );
    assert!(output.status.success(), "{output:?}: {result}");
    assert_eq!(result["impactMode"], "full");
    assert_eq!(result["complete"], false);
    let timings =
        fs::read_to_string(repository.join("target/draft-shards/gate-timings.jsonl")).unwrap();
    let timing: Value = serde_json::from_str(timings.trim()).unwrap();
    assert_eq!(timing["gateId"], "workspace_package_tests");
    assert_eq!(timing["state"], "passed");
    assert_eq!(timing["headRevision"], result["headRevision"]);
    assert_eq!(timing["routeReceiptDigest"], result["routeReceiptDigest"]);
    assert!(timing["elapsedMs"].as_u64().is_some());
    let combined = read("target/draft-shards/workspace-shards.json");
    assert_eq!(combined["state"], "passed");
    assert_eq!(combined["complete"], false);
    assert_eq!(combined["headRevision"], result["headRevision"]);
    assert_eq!(
        combined["impactReceiptDigest"],
        result["impactReceiptDigest"]
    );
    let shards = combined["shards"].as_array().unwrap();
    assert_eq!(shards.len(), 2);
    assert_eq!(shards[0]["packages"], json!(["alpha"]));
    assert_eq!(shards[1]["packages"], json!(["beta"]));
    for (index, package) in ["alpha", "beta"].into_iter().enumerate() {
        let report = read(&format!("target/draft-shards/workspace-shard-{index}.json"));
        let groups = report["groups"].as_array().unwrap();
        assert!(!groups.is_empty());
        assert!(
            groups
                .iter()
                .all(|group| group["package"] == package && group["state"] == "passed")
        );
        assert_eq!(report["groupTimeoutSeconds"], 900);
        assert_eq!(report["timing"]["schedule"], "independent");
    }

    fs::write(
        repository.join("beta/src/lib.rs"),
        "#[test] fn failure() { panic!(\"fixture fails\"); }",
    )
    .unwrap();
    git(repository, &["add", "beta/src/lib.rs"]);
    git(
        repository,
        &[
            "commit",
            "-qm",
            "introduce a fixture failure in the second shard",
        ],
    );
    let (output, result, _) = run_development_with_path(
        &root,
        "draft-shard-failure",
        DevelopmentMode::HostedDraft,
        Some(120),
        None,
    );
    assert!(!output.status.success(), "{output:?}: {result}");
    assert_eq!(result["passed"], false);
    assert!(
        !repository
            .join("target/draft-shard-failure/workspace-shards.json")
            .exists()
    );
    assert_eq!(
        read("target/draft-shard-failure/workspace-shard-0.json")["state"],
        "passed"
    );
    assert_eq!(
        read("target/draft-shard-failure/workspace-shard-1.json")["state"],
        "failed"
    );
}

#[test]
fn development_package_route_uses_rust_for_subset_and_unmapped_full_inventory() {
    let root = workspace_package_fixture("assert_eq!(2 + 2, 4);");
    development_packages::create(root.path());
    fs::create_dir(root.path().join("crates")).expect("workspace member directory");
    for name in ["alpha", "beta"] {
        fs::rename(
            root.path().join(name),
            root.path().join("crates").join(name),
        )
        .expect("move fixture package to classified workspace source");
    }
    fs::write(
        root.path().join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
    )
    .expect("workspace with classified members");
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(root.path())
        .output()
        .expect("generate local fixture lockfile");
    assert!(lock.status.success(), "{lock:?}");
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut gate_plan: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    gate_plan["pathProfiles"]["standard"] = json!(["crates/**", "README.md"]);
    fs::write(&manifest, serde_json::to_vec_pretty(&gate_plan).unwrap()).unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "two package fixture"]);

    for (path, label, impact_mode) in [
        ("crates/alpha/src/lib.rs", "subset", "incremental"),
        ("README.md", "unmapped", "incremental"),
        ("seed.txt", "full", "full"),
    ] {
        let is_subset = label == "subset";
        let changed = root.path().join(path);
        let mut content = if is_subset {
            fs::read_to_string(&changed).expect("existing fixture member source")
        } else {
            String::new()
        };
        content.push('\n');
        fs::write(&changed, content).expect("write committed fixture edit");
        git(root.path(), &["add", path]);
        git(root.path(), &["commit", "-qm", "development fixture edit"]);
        let full_receipt = root.path().join("target/workspace-package-coverage.json");
        if full_receipt.exists() {
            fs::remove_file(full_receipt).expect("clear previous successful full run");
        }

        let (output, result, gates) = run_development(&root, label, true, 120);
        assert!(
            output.status.success(),
            "{result}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(result["impactMode"], impact_mode, "{label}: {result}");
        assert_eq!(result["coverage"], "development_partial");
        assert_eq!(result["complete"], false);
        assert!(
            root.path()
                .join("target")
                .join(label)
                .join("native-gate-summary.json")
                .is_file()
        );
        assert_eq!(
            result["selectedGateIds"],
            json!(["workspace_package_tests"])
        );
        assert_eq!(gates["launchedGateIds"], json!(["workspace_package_tests"]));
        let relative = if is_subset {
            assert!(result["packagePlan"].is_string(), "{result}");
            "target/subset/package-report.json"
        } else {
            assert!(result["packagePlan"].is_null(), "{result}");
            "target/workspace-package-coverage.json"
        };
        let routed_manifest: Value = serde_json::from_slice(
            &fs::read(
                root.path()
                    .join("target")
                    .join(label)
                    .join("package-manifest.json"),
            )
            .expect("rewritten development manifest"),
        )
        .expect("package route manifest JSON");
        let route = routed_manifest["gates"][0]["command"].as_array().unwrap();
        assert_eq!(route[0], env!("CARGO_BIN_EXE_ai-cockpit"));
        assert_eq!(route[1], "__workspace-package-tests");
        assert_eq!(route[2], "--repo");
        assert_eq!(
            route[3],
            root.path().canonicalize().unwrap().display().to_string()
        );
        assert_eq!(route.iter().any(|part| part == "--plan"), is_subset);
        let report: Value = serde_json::from_slice(
            &fs::read(root.path().join(relative)).expect("native workspace package receipt"),
        )
        .expect("package receipt JSON");
        if is_subset {
            assert_eq!(report["state"], "partial");
            assert_eq!(report["planned"], json!(["alpha"]));
            assert_eq!(report["executed"], json!(["alpha"]));
            assert_eq!(report["omitted"], json!(["beta"]));
            assert_eq!(report["complete"], false);
            assert_eq!(
                report["impactReceiptDigest"],
                gates["route"]["impactReceiptDigest"]
            );
            assert_eq!(
                gates["gates"][0]["command"],
                routed_manifest["gates"][0]["command"]
            );
            assert_eq!(gates["gates"][0]["exitCode"], 0);
            let receipts = gate_receipts(&root, label, &gates);
            assert_eq!(receipts[0]["route"], gates["route"]);
            assert_eq!(receipts[0]["command"], gates["gates"][0]["command"]);
        } else {
            assert_eq!(report["state"], "passed");
            assert_eq!(report["planned"], json!(["alpha", "beta"]));
            assert_eq!(report["executed"], json!(["alpha", "beta"]));
        }
    }
    let mut gate_plan: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    gate_plan["gates"].as_array_mut().unwrap().push(json!({
        "category": "ci",
        "command": ["/bin/sh", "-c", "printf 'unexpected' > target/subset-dependent-ran"],
        "dependsOn": ["workspace_package_tests"],
        "id": "z_package_consumer",
        "minimumProfile": "light",
        "impactInputs": ["crates/**"]
    }));
    fs::write(&manifest, serde_json::to_vec_pretty(&gate_plan).unwrap()).unwrap();
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(
        root.path(),
        &["commit", "-qm", "declare subset fixture dependency"],
    );
    let alpha = root.path().join("crates/alpha/src/lib.rs");
    let mut source = fs::read_to_string(&alpha).unwrap();
    source.push_str("\n#[cfg(test)] #[test] fn fixture_failure() { assert_eq!(2 + 2, 5); }\n");
    fs::write(alpha, source).unwrap();
    git(root.path(), &["add", "crates/alpha/src/lib.rs"]);
    git(
        root.path(),
        &["commit", "-qm", "fail selected fixture package"],
    );
    let (output, result, gates) = run_development(&root, "subset-failed", true, 120);
    assert_eq!(output.status.code(), Some(1), "{output:?} {result}");
    assert_eq!(result["passed"], false);
    assert_eq!(gates["state"], "failed");
    assert_eq!(
        gates["executionOrder"],
        json!(["workspace_package_tests", "z_package_consumer"])
    );
    assert_eq!(gates["launchedGateIds"], json!(["workspace_package_tests"]));
    assert_eq!(gates["gates"][0]["state"], "failed");
    assert_eq!(gates["gates"][0]["exitCode"], 1);
    assert_eq!(gates["gates"][1]["state"], "blocked");
    assert_eq!(
        gates["gates"][1]["blockedBy"],
        json!(["workspace_package_tests"])
    );
    assert!(!root.path().join("target/subset-dependent-ran").exists());
    let failure: Value = serde_json::from_slice(
        &fs::read(root.path().join("target/subset-failed/package-report.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(failure["state"], "failed");
    assert_eq!(failure["planned"], json!(["alpha"]));
    assert_eq!(failure["omitted"], json!(["beta"]));
    assert_eq!(failure["executed"], json!([]));
    assert_eq!(
        failure["impactReceiptDigest"],
        gates["route"]["impactReceiptDigest"]
    );
    assert!(
        failure["diagnostic"]
            .as_str()
            .unwrap()
            .contains("canonical selected package coverage failed")
    );

    let forbidden = "crates/alpha/first-party-policy-fixture.sh";
    fs::write(root.path().join(forbidden), "#!/bin/sh\nexit 0\n").unwrap();
    git(root.path(), &["add", forbidden]);
    git(
        root.path(),
        &["commit", "-qm", "new first-party script fixture"],
    );
    let (output, result, report) = run_development(&root, "policy-rejected", false, 120);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostic = result["diagnostic"].as_str().unwrap();
    assert!(
        diagnostic.contains("new first-party Python or shell script detected")
            && diagnostic.contains(forbidden),
        "{diagnostic}"
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(
        report["failureRoots"][0]["code"],
        "gate_runner_preflight_failed"
    );
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(
        !root
            .path()
            .join("target/policy-rejected/package-report.json")
            .exists(),
        "{result}"
    );
}

fn source_merge_route(root: &std::path::Path, stage: &str) -> std::path::PathBuf {
    let route = root.join("target/merge-fixture/route.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_hosted_context(&mut command);
    local_test_environment::isolate(&mut command);
    let result = command
        .args(["gate-plan", "--repo"])
        .arg(root)
        .args([
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--base",
            "HEAD~1",
            "--head",
            "HEAD",
            "--stage",
            stage,
            "--receipt",
        ])
        .arg(&route)
        .current_dir(root)
        .output()
        .expect("plan a fixture route through the ordinary Runtime");
    assert!(result.status.success(), "{result:?}");
    route
}

fn run_source_merge(root: &tempfile::TempDir, route: &std::path::Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_hosted_context(&mut command);
    local_test_environment::isolate(&mut command);
    command
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .args([
            "--stage",
            "merge",
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(route)
        .args([
            "--report",
            "target/native-merge/report.json",
            "--timeout-seconds",
            "30",
        ])
        .current_dir(root.path())
        .env("PATH", local_gate_tool_path(root, &[]))
        .output()
        .expect("run source-only merge with no Python on PATH")
}

#[test]
fn source_merge_dispatch_binds_order_dependencies_and_route_receipts() {
    let root = source_only_documentation_fixture();
    let repo = root.path();
    let manifest = repo.join("tests/ci/repository_gate_manifest.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    document["gates"][1]["dependsOn"] = json!(["ci_repository_prechecks"]);
    document["gates"].as_array_mut().unwrap().push(json!({
        "id":"ci_repository_prechecks", "category":"ci", "minimumProfile":"light",
        "command":["/bin/sh", "-c", "exit 8"]
    }));
    document["gates"].as_array_mut().unwrap().push(json!({
        "id":"gate_after_failed_precheck", "category":"ci", "minimumProfile":"light",
        "dependsOn":["ci_repository_prechecks"],
        "command":["/bin/sh", "-c", "exit 99"]
    }));
    document["gates"]
        .as_array_mut()
        .unwrap()
        .sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    fs::write(&manifest, serde_json::to_vec(&document).unwrap()).unwrap();
    git(repo, &["add", "tests/ci/repository_gate_manifest.json"]);
    git(
        repo,
        &["commit", "-qm", "observe prerequisite failure in merge"],
    );
    let route = source_merge_route(repo, "merge");
    let plan: Value = serde_json::from_slice(&fs::read(&route).unwrap()).unwrap();
    let native = run_source_merge(&root, &route);
    assert_eq!(native.status.code(), Some(1), "{native:?}");
    let report: Value =
        serde_json::from_slice(&fs::read(repo.join("target/native-merge/report.json")).unwrap())
            .unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["executionOrder"], plan["executionOrder"], "{report}");
    for field in [
        "manifestDigest",
        "receiptDigest",
        "selectedProfile",
        "requiredGateIds",
        "executionOrder",
    ] {
        assert_eq!(report["route"][field], plan[field], "{field}");
    }
    assert_eq!(
        report["launchedGateIds"],
        json!(["ci_repository_prechecks", "docs_acceptance"])
    );
    for (id, state, exit_code) in [
        ("ci_repository_prechecks", "failed", json!(8)),
        (
            "docs_closed_work_item_promotion",
            "not_applicable",
            Value::Null,
        ),
        ("docs_acceptance", "passed", json!(0)),
        ("gate_after_failed_precheck", "blocked", Value::Null),
    ] {
        let gate = report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .unwrap_or_else(|| panic!("missing gate {id} in {report}"));
        assert_eq!(gate["state"], state, "{id}");
        assert_eq!(
            gate.get("exitCode").unwrap_or(&Value::Null),
            &exit_code,
            "{id}"
        );
        if state == "blocked" {
            assert_eq!(gate["blockedBy"], json!(["ci_repository_prechecks"]));
            assert_eq!(gate["failureCode"], "prerequisite_failed");
        }
        if state == "not_applicable" {
            assert_eq!(
                gate["notApplicableReason"],
                "unattached_source_no_terminal_records"
            );
        }
    }
    let receipts = gate_receipts(&root, "native-merge", &report);
    for (receipt, gate) in receipts
        .as_array()
        .unwrap()
        .iter()
        .zip(report["gates"].as_array().unwrap())
    {
        assert_eq!(receipt["route"], report["route"]);
        assert_eq!(receipt["gateId"], gate["id"]);
        assert_eq!(receipt["state"], gate["state"]);
        assert_eq!(receipt["command"], gate["command"]);
        assert_eq!(receipt["exitCode"], gate["exitCode"]);
    }
}

#[test]
fn source_merge_rejects_a_development_plan_and_partial_governance() {
    let root = source_only_documentation_fixture();
    let development = source_merge_route(root.path(), "task");
    let rejected = run_source_merge(&root, &development);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("merge route receipt"),
        "{rejected:?}"
    );
    fs::create_dir(root.path().join(".ai")).unwrap();
    fs::write(root.path().join(".ai/project.json"), b"{}").unwrap();
    git(root.path(), &["add", ".ai/project.json"]);
    git(
        root.path(),
        &[
            "commit",
            "-qm",
            "unrecognized governance is not source-only",
        ],
    );
    let merge = source_merge_route(root.path(), "merge");
    let rejected = run_source_merge(&root, &merge);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("unattached source"),
        "{rejected:?}"
    );
    assert!(
        !root
            .path()
            .join("target/native-merge/repository-gate-receipts")
            .exists()
    );
}

#[test]
fn source_merge_refuses_a_checkout_with_runtime_archived_work() {
    let root = source_only_documentation_fixture();
    let repo = root.path();
    let item = "WI-893000-merge-archive-fixture";
    let run = |verb: &str, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args([verb, "--repo"])
            .arg(repo)
            .args(args)
            .current_dir(repo)
            .output()
            .expect("run normal archive lifecycle");
        assert!(output.status.success(), "{verb}: {output:?}");
    };
    run("attach", &[]);
    run(
        "start",
        &[
            "--id",
            item,
            "--intent",
            "exercise merge admission with archived local work",
            "--goal",
            "reject archived checkouts before gates run",
            "--scope",
            ".ai/**",
            "--authority",
            "authorized",
        ],
    );
    let contract = format!(".ai/work-items/active/{item}.contract.json");
    run("preflight", &["--contract", &contract]);
    run("checkpoint", &["--id", item]);
    run("verify", &["--work-item", item, "--command", "true"]);
    run("finish", &["--id", item]);
    run("archive", &["--id", item]);

    let archive = repo.join(format!(".ai/work-items/archive/{item}.archive.json"));
    let before = fs::read(&archive).expect("Runtime-generated archive");
    let outcome: Value = serde_json::from_slice(&before).expect("archive JSON");
    assert_eq!(outcome["state"], "archived");
    assert_eq!(outcome["workItemId"], item);
    assert!(
        !repo
            .join(format!(".ai/decisions/{item}.close.json"))
            .exists()
    );
    git(repo, &["add", "--", ".ai"]);
    git(repo, &["commit", "-qm", "record fixture archive"]);

    let route = source_merge_route(repo, "merge");
    let rejected = run_source_merge(&root, &route);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let diagnostic = String::from_utf8_lossy(&rejected.stdout);
    assert!(
        diagnostic.contains("local merge requires an unattached source checkout"),
        "{rejected:?}"
    );
    assert!(
        !repo
            .join("target/native-merge/repository-gate-receipts")
            .exists()
    );
    assert_eq!(fs::read(archive).unwrap(), before);
    eprintln!("archived checkout merge exited 1 before gate receipts: {diagnostic}");
}

#[test]
fn task_dispatch_preserves_the_development_receipt_binding() {
    let root = fixture(
        "printf 'task first\\n'",
        "printf 'task second\\n'",
        "fixtures/change.txt",
    );
    let repo = root.path();
    let route = source_merge_route(repo, "task");
    let impact = repo.join("target/merge-fixture/impact.json");
    let runtime = env!("CARGO_BIN_EXE_ai-cockpit");
    let missing_impact = Command::new(runtime)
        .args(["local-gates", "--repo"])
        .arg(repo)
        .args([
            "--stage",
            "task",
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(&route)
        .current_dir(repo)
        .output()
        .unwrap();
    assert_eq!(missing_impact.status.code(), Some(2), "{missing_impact:?}");
    let planned = Command::new(runtime)
        .args(["impact-plan", "--repo"])
        .arg(repo)
        .args([
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(&route)
        .arg("--receipt")
        .arg(&impact)
        .arg("--final-candidate")
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(planned.status.success(), "{planned:?}");
    let output = Command::new(runtime)
        .args(["local-gates", "--repo"])
        .arg(repo)
        .args([
            "--stage",
            "task",
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(route)
        .arg("--impact-receipt")
        .arg(&impact)
        .args([
            "--final-candidate",
            "--report",
            "target/task/report.json",
            "--timeout-seconds",
            "30",
        ])
        .env("PATH", local_gate_tool_path(&root, &[]))
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let read = |file: &std::path::Path| -> Value {
        serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
    };
    let report = read(&repo.join("target/task/report.json"));
    let impact = read(&impact);
    assert_eq!(
        report["route"]["impactReceiptDigest"],
        impact["receiptDigest"]
    );
    assert_eq!(report["executionOrder"], impact["executionOrder"]);
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["state"], "passed");
}

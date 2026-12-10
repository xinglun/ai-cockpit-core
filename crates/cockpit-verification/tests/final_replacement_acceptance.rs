use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

const ACCEPTANCE: &str = env!("CARGO_BIN_EXE_cockpit-final-replacement-acceptance");
const EXPECTED_STEPS: [&str; 7] = [
    "conformance-corpus",
    "adversarial-corpus",
    "performance-regression",
    "release-workflow-policy",
    "outcome-dialog-test",
    "reference-source-policy",
    "no-copied-v1-runtime",
];

struct Fixture {
    cache: TempDir,
    source: PathBuf,
    repository: PathBuf,
    tool_path: PathBuf,
    runtime: PathBuf,
    trace: PathBuf,
}

fn git(repository: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .args(arguments)
        .current_dir(repository)
        .status()
        .unwrap();
    assert!(status.success());
}

fn fixture() -> Fixture {
    let cache = tempfile::tempdir().unwrap();
    let root = cache.path().canonicalize().unwrap();
    let source = root.join("source");
    let repository = root.join("target-repo");
    let trace = root.join("commands");
    let tool_path = root.join("fake-tools");
    for folder in [&source, &repository, &tool_path] {
        fs::create_dir(folder).unwrap();
    }
    git(&source, &["init", "-q"]);
    git(&repository, &["init", "-q"]);
    let fixture_source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/final_replacement_command_probe.rs");
    let runtime = tool_path.join(format!("ai-cockpit{}", env::consts::EXE_SUFFIX));
    let status = Command::new(option_env!("RUSTC").unwrap_or("rustc"))
        .arg("--edition=2024")
        .arg(fixture_source)
        .arg("-o")
        .arg(&runtime)
        .status()
        .unwrap();
    assert!(status.success());
    fs::copy(
        &runtime,
        tool_path.join(format!("cargo{}", env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    Fixture {
        cache,
        source,
        repository,
        tool_path,
        runtime,
        trace,
    }
}

fn invocation(fixture: &Fixture, output: &Path) -> Command {
    let inherited = env::var_os("PATH").unwrap_or_default();
    let path = env::join_paths(
        std::iter::once(fixture.tool_path.clone()).chain(env::split_paths(&inherited)),
    )
    .unwrap();
    let mut command = Command::new(ACCEPTANCE);
    command
        .current_dir(&fixture.source)
        .arg("--source")
        .arg(&fixture.source)
        .arg("--repo")
        .arg(&fixture.repository)
        .arg("--output")
        .arg(output)
        .env("PATH", path)
        .env("AI_COCKPIT_BIN", &fixture.runtime)
        .env("ACCEPTANCE_PROBE_REPOSITORY", &fixture.repository)
        .env("ACCEPTANCE_PROBE_TRACE", &fixture.trace)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("ACCEPTANCE_PROBE_FAIL")
        .env_remove("ACCEPTANCE_PROBE_INVALID_STATUS")
        .env_remove("ACCEPTANCE_PROBE_FAIL_STATUS")
        .env_remove("ACCEPTANCE_PROBE_FAIL_VERSION");
    command
}

fn report(output: &Path) -> Value {
    serde_json::from_slice(&fs::read(output.join("acceptance.json")).unwrap()).unwrap()
}

fn assert_steps(receipt: &Value) {
    let actual: Vec<_> = receipt["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["name"].as_str().unwrap())
        .collect();
    assert_eq!(actual, EXPECTED_STEPS);
}

fn prove_report_sums(output: &Path) {
    let manifest = fs::read_to_string(output.join("SHA256SUMS")).unwrap();
    let mut names = Vec::new();
    for line in manifest.lines() {
        let (digest, name) = line.split_once("  ").unwrap();
        names.push(name);
        let bytes = fs::read(output.join(name)).unwrap();
        assert_eq!(digest, format!("{:x}", Sha256::digest(bytes)), "{name}");
    }
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    for name in [
        "acceptance.json",
        "runtime.txt",
        "adversarial-corpus.log",
        "reference-source-policy.log",
    ] {
        assert!(names.contains(&name), "{manifest}");
    }
    assert!(!names.contains(&"SHA256SUMS"));
}

#[test]
fn actual_entry_keeps_installed_identity_and_all_steps_without_fallback() {
    let fixture = fixture();
    let output = fixture.cache.path().join("acceptance");
    fs::create_dir(&output).unwrap();
    fs::write(output.join("obsolete.json"), "{}\n").unwrap();
    fs::write(output.join("keep.log"), "previous non-json artifact\n").unwrap();
    let result = invocation(&fixture, &output).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty());
    assert!(!output.join("obsolete.json").exists());
    assert!(output.join("keep.log").exists());

    let receipt = report(&output);
    assert_eq!(receipt["schemaVersion"], 1);
    assert_eq!(receipt["acceptance"], "final_replacement");
    assert_eq!(receipt["state"], "passed");
    assert_eq!(receipt["runtimeVersion"], "0.0.0-fixture");
    assert_eq!(receipt["repositoryId"], "synthetic-repository");
    assert_eq!(receipt["referenceSourceState"], "not-configured");
    assert_eq!(
        receipt["runtimeDigest"],
        format!(
            "sha256:{:x}",
            Sha256::digest(fs::read(&fixture.runtime).unwrap())
        )
    );
    assert_steps(&receipt);
    assert!(
        receipt["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|step| step["status"] == "passed" && step["reason"].is_null())
    );
    prove_report_sums(&output);
    let argv = fs::read_to_string(fixture.trace).unwrap();
    let actual: Vec<_> = argv.lines().collect();
    assert_eq!(actual.len(), 8, "{argv}");
    assert_eq!(actual[0], "ai-cockpit\t--version");
    assert_eq!(
        actual[1],
        format!(
            "ai-cockpit\tstatus\t--repo\t{}",
            fixture.repository.display()
        )
    );
    assert_eq!(
        actual[2],
        "cargo\ttest\t-p\tcockpit-core\t--test\tconformance\t--\t--test-threads=1"
    );
    assert_eq!(
        actual[3],
        "cargo\ttest\t-p\tcockpit-core\t--test\tadversarial_v2\t--\t--test-threads=1"
    );
    assert!(actual[4].contains("\t--test\tperformance_regression_gate\t"));
    assert_eq!(
        actual[5],
        format!(
            "cargo\trun\t--quiet\t--locked\t-p\tcockpit-cli\t--bin\tcockpit-release\t--\tworkflow-source-policy\t--workflow\t{}",
            fixture
                .source
                .join(".github/workflows/release.yml")
                .display(),
        ),
    );
    assert!(actual[6].contains("\t--test\tintelligence\t"));
    assert_eq!(
        actual[7],
        "ai-cockpit\t__reference-source-policy-regression"
    );
}

#[test]
fn failures_remain_reported_checksums_valid_and_subsequent_steps_run() {
    let fixture = fixture();
    let output = fixture.cache.path().join("failure");
    fs::create_dir_all(fixture.source.join("vendor/runtime")).unwrap();
    fs::write(
        fixture.source.join("vendor/runtime/fixture.txt"),
        "synthetic\n",
    )
    .unwrap();
    git(
        &fixture.source,
        &["add", "-f", "vendor/runtime/fixture.txt"],
    );
    let result = invocation(&fixture, &output)
        .env("ACCEPTANCE_PROBE_FAIL", "conformance")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let receipt = report(&output);
    assert_steps(&receipt);
    assert_eq!(receipt["state"], "failed");
    assert_eq!(receipt["steps"][0]["reason"], "synthetic failure 測試");
    assert_eq!(receipt["steps"][5]["status"], "passed");
    assert_eq!(
        receipt["steps"][6]["reason"],
        "tracked V1 runtime paths detected"
    );
    assert_eq!(
        fs::read_to_string(output.join("copied-v1-runtime.txt")).unwrap(),
        "vendor/runtime/fixture.txt\n"
    );
    prove_report_sums(&output);
}

#[test]
fn rejects_invalid_arguments_missing_runtime_and_unbound_status() {
    let fixture = fixture();
    let argument = Command::new(ACCEPTANCE).arg("--help").output().unwrap();
    assert_eq!(argument.status.code(), Some(2));
    let missing = Command::new(ACCEPTANCE).arg("--repo").output().unwrap();
    assert_eq!(missing.status.code(), Some(1));
    let output = fixture.cache.path().join("omitted");
    let workspace_runtime = fixture
        .source
        .join("target/debug")
        .join(format!("ai-cockpit{}", env::consts::EXE_SUFFIX));
    fs::create_dir_all(workspace_runtime.parent().unwrap()).unwrap();
    fs::copy(&fixture.runtime, workspace_runtime).unwrap();
    let unavailable = invocation(&fixture, &output)
        .arg("--runtime")
        .arg(fixture.cache.path().join("missing-ai-cockpit"))
        .output()
        .unwrap();
    assert_eq!(unavailable.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&unavailable.stderr).contains("installed runtime not found"));
    assert!(!output.exists());
    assert!(!fixture.trace.exists());
    let broken = invocation(&fixture, &output)
        .env("ACCEPTANCE_PROBE_INVALID_STATUS", "1")
        .output()
        .unwrap();
    assert_eq!(broken.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&broken.stderr).contains("runtime status is not JSON"));
    assert!(!output.join("acceptance.json").exists());
    for (variable, status) in [
        ("ACCEPTANCE_PROBE_FAIL_VERSION", 19),
        ("ACCEPTANCE_PROBE_FAIL_STATUS", 17),
    ] {
        let failed = invocation(&fixture, &output)
            .env(variable, "1")
            .output()
            .unwrap();
        assert_eq!(failed.status.code(), Some(status), "{failed:?}");
        assert!(!output.join("acceptance.json").exists());
    }
}

#[test]
fn hosted_workflow_references_the_native_reference_policy() {
    let workflow = include_str!("../../../.github/workflows/ci.yml");
    assert!(workflow.contains("target/release/ai-cockpit __reference-source-policy-regression"));
    assert!(!workflow.contains("reference_source_policy_check.sh"));
}

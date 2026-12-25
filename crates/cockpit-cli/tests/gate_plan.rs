#[cfg(unix)]
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[cfg(unix)]
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/case_step_trace.rs"]
mod case_step_trace;

#[path = "support/workspace_format_fixture.rs"]
mod workspace_format_fixture;

#[path = "support/quality_route_compat.rs"]
mod quality_route_compat;

#[cfg(unix)]
#[path = "support/native_fixture.rs"]
mod native_fixture;

use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

fn gate_plan_tracing() -> bool {
    std::env::var_os("AI_COCKPIT_GATE_PLAN_CASE_TRACE").as_deref()
        == Some(std::ffi::OsStr::new("1"))
}

fn gate_plan_case(name: &'static str) -> Option<case_step_trace::Scope<'static>> {
    gate_plan_tracing().then(|| case_step_trace::Scope::new("gate_plan", name))
}

fn gate_plan_step<T>(name: &'static str, run: impl FnOnce() -> T) -> T {
    if gate_plan_tracing() {
        case_step_trace::step("gate_plan_detail", name, run)
    } else {
        run()
    }
}

fn failure_json(output: &std::process::Output) -> Value {
    output
        .stderr
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .find(|value: &Value| value["state"] == "failed")
        .expect("structured gate-plan failure")
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("launch git");
    assert!(output.status.success(), "git failed: {:?}", output);
    String::from_utf8(output.stdout).expect("git output")
}

#[test]
fn gate_plan_cli_reads_git_facts_and_validates_the_same_receipt() {
    let _trace = gate_plan_case("gate_plan_cli_reads_git_facts_and_validates_the_same_receipt");
    let fixture = tempdir().expect("fixture");
    let root = fixture.path();
    gate_plan_step("initialize_git_fixture", || git(root, &["init", "-q"]));
    git(root, &["config", "user.name", "Gate Plan Test"]);
    git(root, &["config", "user.email", "gate-plan@example.invalid"]);
    fs::write(root.join("README.md"), "base\n").expect("base");
    fs::write(root.join(".gitignore"), "target/\n").expect("gitignore");
    let manifest = root.join("manifest.json");
    fs::write(
        &manifest,
        r#"{
          "gates": [{"category":"ci","command":["true"],"id":"ci_light","minimumProfile":"light"}],
          "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
          "profileOrder":["light","standard","strict"],
          "releaseOwnedPatterns":["release/**"],
          "schemaVersion":2,
          "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
          "unknownProfile":"strict"
        }"#,
    )
    .expect("manifest");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::create_dir(root.join("docs")).expect("docs");
    fs::write(root.join("docs/readme.md"), "changed\n").expect("changed");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "docs"]);
    let head = git(root, &["rev-parse", "HEAD"]).trim().to_owned();

    let receipt = root.join("target/route.json");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let plan = |receipt: &Path| {
        let mut command = Command::new(binary);
        command.args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--base",
            &base,
            "--head",
            &head,
            "--stage",
            "pull_request",
            "--risk",
            "normal",
            "--receipt",
            receipt.to_str().unwrap(),
        ]);
        command
    };
    let planned = plan(&receipt).output().expect("run gate-plan");
    assert!(planned.status.success(), "gate-plan failed: {:?}", planned);
    let receipt_bytes = fs::read(&receipt).expect("receipt");
    let route: Value = serde_json::from_slice(&receipt_bytes).expect("route JSON");
    assert_eq!(route["kind"], "repository_quality_route");
    assert_eq!(route["baseRevision"], base);
    assert_eq!(route["headRevision"], head);
    assert_eq!(route["stage"], "pull_request");
    assert!(route.get("contractPath").is_some_and(Value::is_null));
    assert!(route.get("contractDigest").is_some_and(Value::is_null));
    assert_eq!(
        serde_json::from_slice::<Value>(&planned.stdout).unwrap(),
        route
    );
    assert_eq!(route["selectedProfile"], "light");
    assert_eq!(route["changedPaths"], serde_json::json!(["docs/readme.md"]));
    assert!(
        route["receiptDigest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );

    let validate = || {
        let mut command = Command::new(binary);
        command.args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--receipt",
            receipt.to_str().unwrap(),
            "--validate-receipt",
        ]);
        command.env_remove("AI_COCKPIT_RETURN_VALIDATED_GATE_PLAN");
        command
    };
    let validated = validate().output().expect("validate gate-plan");
    assert!(
        validated.status.success(),
        "validation failed: {:?}",
        validated
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&validated.stdout).unwrap(),
        route
    );
    assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);

    let bound = validate()
        .env("AI_COCKPIT_RETURN_VALIDATED_GATE_PLAN", "1")
        .output()
        .expect("validate gate-plan for execution");
    assert!(bound.status.success(), "{bound:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&bound.stdout).unwrap(),
        serde_json::json!({"validatedGatePlan": route})
    );
    assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);

    let rejected_receipt = root.join("target/rejected.json");
    let missing_contract = plan(&rejected_receipt)
        .args([
            "--contract",
            ".ai/work-items/active/WI-FIXTURE.contract.json",
        ])
        .output()
        .expect("reject an explicitly requested missing Contract");
    assert_eq!(
        missing_contract.status.code(),
        Some(2),
        "{missing_contract:?}"
    );
    assert!(missing_contract.stdout.is_empty(), "{missing_contract:?}");
    assert_eq!(
        failure_json(&missing_contract)["failureCode"],
        "quality_route_failed"
    );
    assert!(!rejected_receipt.exists());
    assert!(!root.join(".ai").exists());
}

#[test]
fn gate_plan_cli_rejects_empty_covers_with_compatibility_failure_fields() {
    let _trace =
        gate_plan_case("gate_plan_cli_rejects_empty_covers_with_compatibility_failure_fields");
    let fixture = tempdir().expect("fixture");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Gate Plan Test"]);
    git(root, &["config", "user.email", "gate-plan@example.invalid"]);
    fs::write(root.join("README.md"), "base\n").expect("base");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let manifest = root.join("manifest.json");
    fs::write(
        &manifest,
        r#"{
          "gates": [{"category":"ci","command":["true"],"covers":[],"id":"ci_light","minimumProfile":"light"}],
          "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
          "profileOrder":["light","standard","strict"],
          "releaseOwnedPatterns":["release/**"],
          "schemaVersion":2,
          "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
          "unknownProfile":"strict"
        }"#,
    )
    .expect("manifest");

    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--base",
            "HEAD",
            "--stage",
            "pull_request",
            "--receipt",
            root.join("route.json").to_str().unwrap(),
        ])
        .output()
        .expect("run gate-plan");
    assert_eq!(output.status.code(), Some(2), "stderr: {:?}", output);
    let failure = failure_json(&output);
    assert_eq!(failure["state"], "failed");
    assert_eq!(failure["failureCode"], "quality_route_failed");
    assert!(
        failure["remediation"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
}

#[test]
fn gate_plan_cli_prioritizes_gate_id_order_over_command_collisions() {
    let _trace = gate_plan_case("gate_plan_cli_prioritizes_gate_id_order_over_command_collisions");
    let fixture = tempdir().expect("isolated route fixture");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Gate Plan Test"]);
    git(root, &["config", "user.email", "gate-plan@example.invalid"]);
    git(root, &["commit", "--allow-empty", "-qm", "base"]);

    let mut manifest: Value = serde_json::from_str(include_str!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .expect("source manifest");
    manifest
        .as_object_mut()
        .unwrap()
        .remove("prePushRegressions");
    let manifest_path = root.join("manifest.json");
    let receipt_path = root.join("must-not-exist.json");

    for (ids, expected) in [
        (
            ["fixture_z", "fixture_a"],
            "gate IDs must be sorted and unique",
        ),
        (
            ["fixture_a", "fixture_a"],
            "gate IDs must be sorted and unique",
        ),
        (["fixture_a", "fixture_z"], "gate commands must be unique"),
    ] {
        manifest["gates"] = serde_json::json!(ids.map(|id| serde_json::json!({
            "category": "fixture", "command": ["true"], "id": id,
        })));
        fs::write(&manifest_path, manifest.to_string()).expect("write isolated invalid manifest");
        let args = [
            "--repo",
            root.to_str().expect("fixture root path"),
            "--manifest",
            manifest_path.to_str().expect("manifest path"),
            "--base",
            "HEAD",
            "--stage",
            "pull_request",
            "--receipt",
            receipt_path.to_str().expect("unused receipt path"),
        ];
        let native = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .arg("gate-plan")
            .args(args)
            .output()
            .expect("run native manifest diagnostics");
        assert_eq!(native.status.code(), Some(2), "{native:?}");
        assert_eq!(failure_json(&native)["failureCode"], "quality_route_failed");
        assert!(
            String::from_utf8_lossy(&native.stderr).contains(expected),
            "{ids:?}: {native:?}"
        );
        assert!(native.stdout.is_empty(), "{native:?}");
        assert!(!receipt_path.exists());
    }
}

#[cfg(unix)]
#[test]
fn gate_plan_cli_rejects_a_summary_symlink_with_invalid_lifecycle_failure() {
    let _trace =
        gate_plan_case("gate_plan_cli_rejects_a_summary_symlink_with_invalid_lifecycle_failure");
    use std::os::unix::fs::symlink;

    let fixture = tempdir().expect("fixture");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Gate Plan Test"]);
    git(root, &["config", "user.email", "gate-plan@example.invalid"]);
    fs::write(root.join("README.md"), "base\n").expect("base");
    fs::create_dir_all(root.join(".ai/work-items/active")).expect("active");
    let contract = root.join(".ai/work-items/active/WI-SYMLINK.contract.json");
    fs::write(&contract, r#"{"risk":"normal"}"#).expect("contract");
    fs::write(
        root.join("summary-target.json"),
        r#"{"state":"implementation_active"}"#,
    )
    .expect("summary target");
    symlink(
        root.join("summary-target.json"),
        root.join(".ai/work-items/active/WI-SYMLINK.summary.json"),
    )
    .expect("summary symlink");
    let manifest = root.join("manifest.json");
    fs::write(
        &manifest,
        r#"{
          "gates": [{"category":"ci","command":["true"],"id":"ci_light","minimumProfile":"light"}],
          "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
          "profileOrder":["light","standard","strict"],
          "releaseOwnedPatterns":["release/**"],
          "schemaVersion":2,
          "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
          "unknownProfile":"strict"
        }"#,
    )
    .expect("manifest");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]).trim().to_owned();

    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let output = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--base",
            &base,
            "--head",
            &base,
            "--stage",
            "pull_request",
            "--contract",
            contract.to_str().unwrap(),
            "--receipt",
            root.join("route.json").to_str().unwrap(),
        ])
        .output()
        .expect("run gate-plan");
    assert_eq!(output.status.code(), Some(2), "stderr: {:?}", output);
    let failure = failure_json(&output);
    assert_eq!(failure["failureCode"], "lifecycle_transition_invalid");
    assert_eq!(
        failure["remediation"],
        "restore the declared lifecycle order and checkpoint/preflight bindings before pushing"
    );
}

#[test]
fn gate_plan_cli_rejects_uncheckpointed_active_contract_before_receipt_creation() {
    let _trace = gate_plan_case(
        "gate_plan_cli_rejects_uncheckpointed_active_contract_before_receipt_creation",
    );
    let fixture = tempdir().expect("fixture");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Gate Plan Test"]);
    git(root, &["config", "user.email", "gate-plan@example.invalid"]);
    fs::write(root.join("README.md"), "base\n").expect("base");
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(root.join("README.md"), "head\n").expect("head");
    git(root, &["add", "README.md"]);
    git(root, &["commit", "-qm", "head"]);
    let head = git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    let contract = root.join(".ai/work-items/active/WI-SYNTHETIC-ROUTE.contract.json");
    fs::create_dir_all(contract.parent().expect("contract parent")).expect("contract directory");
    fs::write(&contract, r#"{"risk":"normal"}"#).expect("synthetic Contract");
    fs::write(
        root.join(".ai/work-items/active/WI-SYNTHETIC-ROUTE.summary.json"),
        r#"{"state":"checkpointed","checkpointCount":0,"preflightState":"yellow"}"#,
    )
    .expect("synthetic summary");
    let manifest = root.join("manifest.json");
    fs::write(
        &manifest,
        r#"{"gates":[{"category":"ci","command":["true"],"id":"ci_light","minimumProfile":"light"}],"pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},"profileOrder":["light","standard","strict"],"releaseOwnedPatterns":["release/**"],"schemaVersion":2,"stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},"unknownProfile":"strict"}"#,
    )
    .expect("manifest");
    let receipt = root.join("target/invalid-route.json");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args([
            "gate-plan",
            "--repo",
            root.to_str().expect("repo path"),
            "--manifest",
            manifest.to_str().expect("manifest path"),
            "--base",
            &base,
            "--head",
            &head,
            "--stage",
            "pull_request",
            "--contract",
            contract.to_str().expect("Contract path"),
            "--receipt",
            receipt.to_str().expect("receipt path"),
        ])
        .output()
        .expect("run native route validation");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let failure = failure_json(&output);
    assert_eq!(failure["failureCode"], "lifecycle_transition_invalid");
    assert!(
        failure["remediation"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    assert!(!String::from_utf8_lossy(&output.stderr).contains("Traceback"));
    assert!(!receipt.exists());
}

#[test]
fn gate_plan_cli_reports_base_mismatch_with_compatibility_failure_fields() {
    let _trace =
        gate_plan_case("gate_plan_cli_reports_base_mismatch_with_compatibility_failure_fields");
    let fixture = tempdir().expect("fixture");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Gate Plan Test"]);
    git(root, &["config", "user.email", "gate-plan@example.invalid"]);
    fs::write(root.join("README.md"), "base\n").expect("base");
    let manifest = root.join("manifest.json");
    fs::write(
        &manifest,
        r#"{
          "gates": [{"category":"ci","command":["true"],"id":"ci_light","minimumProfile":"light"}],
          "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
          "profileOrder":["light","standard","strict"],
          "releaseOwnedPatterns":["release/**"],
          "schemaVersion":2,
          "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
          "unknownProfile":"strict"
        }"#,
    )
    .expect("manifest");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(root.join("README.md"), "head\n").expect("head");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "head"]);
    let head = git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    let receipt = root.join("route.json");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let planned = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--base",
            &base,
            "--head",
            &head,
            "--stage",
            "pull_request",
            "--receipt",
            receipt.to_str().unwrap(),
        ])
        .output()
        .expect("plan route");
    assert!(planned.status.success(), "plan failed: {:?}", planned);
    let receipt_bytes = fs::read(&receipt).expect("valid route receipt");

    let output = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--base",
            &head,
            "--head",
            &head,
            "--stage",
            "pull_request",
            "--receipt",
            receipt.to_str().unwrap(),
            "--validate-receipt",
        ])
        .output()
        .expect("validate route");
    assert_eq!(output.status.code(), Some(2), "stderr: {:?}", output);
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);
    let failure = failure_json(&output);
    assert_eq!(failure["failureCode"], "quality_route_failed");
    assert!(
        failure["remediation"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
}

#[cfg(unix)]
#[test]
fn gate_plan_hosted_receipt_keeps_other_paths_and_identity_fail_closed() {
    let _trace =
        gate_plan_case("gate_plan_hosted_receipt_keeps_other_paths_and_identity_fail_closed");
    hosted_receipt_fixture(false, false, HostedCargoContextCase::AsRecorded);
}

#[cfg(target_os = "linux")]
#[test]
fn native_hosted_workspace_reuses_two_targeted_packages_without_reexecution() {
    let _trace =
        gate_plan_case("native_hosted_workspace_reuses_two_targeted_packages_without_reexecution");
    hosted_receipt_fixture(true, false, HostedCargoContextCase::AsRecorded);
}

#[cfg(target_os = "linux")]
#[test]
fn native_hosted_workspace_reruns_only_incomplete_targeted_package() {
    let _trace = gate_plan_case("native_hosted_workspace_reruns_only_incomplete_targeted_package");
    hosted_receipt_fixture(true, true, HostedCargoContextCase::AsRecorded);
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum HostedCargoContextCase {
    AsRecorded,
    #[cfg(target_os = "linux")]
    DifferentCargoHome,
    #[cfg(target_os = "linux")]
    ForeignRunner,
}

#[cfg(target_os = "linux")]
#[test]
fn native_hosted_workspace_reexecutes_after_cargo_home_changes() {
    let _trace = gate_plan_case("native_hosted_workspace_reexecutes_after_cargo_home_changes");
    hosted_receipt_fixture(true, true, HostedCargoContextCase::DifferentCargoHome);
}

#[cfg(target_os = "linux")]
#[test]
fn native_hosted_workspace_rejects_foreign_cargo_runner_before_execution() {
    let _trace =
        gate_plan_case("native_hosted_workspace_rejects_foreign_cargo_runner_before_execution");
    hosted_receipt_fixture(true, true, HostedCargoContextCase::ForeignRunner);
}

#[cfg(unix)]
fn hosted_receipt_fixture(
    targeted_packages: bool,
    alpha_command_is_filtered: bool,
    context_case: HostedCargoContextCase,
) {
    use sha2::{Digest, Sha256};
    let fixture = tempdir().expect("fixture");
    let canonical_root = fixture.path().canonicalize().expect("fixture root");
    let root = canonical_root.as_path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Gate Plan Test"]);
    git(root, &["config", "user.email", "gate-plan@example.invalid"]);
    fs::write(root.join("README.md"), "fixture\n").unwrap();
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    if targeted_packages {
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"alpha\", \"beta\"]\nresolver = \"3\"\n",
        )
        .unwrap();
        fs::write(root.join("Cargo.lock"), "version = 4\n\n[[package]]\nname = \"alpha\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"beta\"\nversion = \"0.1.0\"\n").unwrap();
        for package in ["alpha", "beta"] {
            let package_root = root.join(package);
            fs::create_dir_all(package_root.join("src")).unwrap();
            fs::write(
                package_root.join("Cargo.toml"),
                format!(
                    "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"
                ),
            )
            .unwrap();
            fs::write(
                package_root.join("src/lib.rs"),
                format!(
                    "#[test] fn fixture() {{ if let Some(directory) = std::env::var_os(\"WORKSPACE_PACKAGE_COVERAGE_MARKER_DIR\") {{ std::fs::write(std::path::PathBuf::from(directory).join(\"{package}\"), b\"ran\").unwrap(); }} }}\n"
                ),
            )
            .unwrap();
        }
    }
    let manifest = root.join("manifest.json");
    fs::write(&manifest, r#"{"gates":[{"category":"ci","command":["true"],"id":"ci_light","minimumProfile":"light"}],"pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},"profileOrder":["light","standard","strict"],"releaseOwnedPatterns":["release/**"],"schemaVersion":2,"stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},"unknownProfile":"strict"}"#).unwrap();
    if targeted_packages {
        let mut definition: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        definition["gates"] = serde_json::json!([{
            "category":"workspace", "id":"workspace_package_tests", "minimumProfile":"light",
            "command":["cargo","run","--locked","--offline","--quiet","-p","cockpit-cli","--bin","ai-cockpit","--","__workspace-package-tests","--repo",".","--report","target/workspace-package-coverage.json"]
        }]);
        fs::write(&manifest, definition.to_string()).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture baseline"]);
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let run = |repo: &Path, args: &[&str]| {
        let output = Command::new(binary)
            .args(args)
            .arg("--repo")
            .arg(repo)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    run(root, &["attach"]);
    let id = "WI-ROUTE-FIXTURE";
    let contract = ".ai/work-items/active/WI-ROUTE-FIXTURE.contract.json";
    let mut start = vec![
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        id,
        "--intent",
        "test hosted route",
        "--goal",
        "preserve identity",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
        "--acceptance",
        "fixture command passes",
        "--required-evidence",
        "verification",
    ];
    if targeted_packages {
        let alpha_verification = if alpha_command_is_filtered {
            "cargo test --locked -p alpha --lib fixture"
        } else {
            "cargo test --locked -p alpha --lib -- --test-threads=1"
        };
        start.extend([
            "--verification",
            alpha_verification,
            "--verification",
            "cargo test --locked -p beta --lib -- --test-threads=1",
        ]);
    } else {
        start.extend(["--verification", "true"]);
    }
    run(root, &start);

    run(root, &["preflight", "--contract", contract]);
    run(root, &["checkpoint", "--id", id]);
    let controls = fixture.path().join("target-controls.json");
    fs::write(
        &controls,
        r#"{"intentAlignment":{"state":"resolved","evidence":["README.md"]}}"#,
    )
    .unwrap();
    run(
        root,
        &[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            controls.to_str().unwrap(),
        ],
    );
    fs::remove_file(controls).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture work item"]);
    let head = git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    let base = git(root, &["rev-parse", "HEAD^"]).trim().to_owned();
    fs::create_dir_all(root.join("target")).unwrap();
    let route = root.join("target/route.json");
    run(
        root,
        &[
            "gate-plan",
            "--manifest",
            "manifest.json",
            "--base",
            &base,
            "--head",
            &head,
            "--stage",
            "pull_request",
            "--contract",
            contract,
            "--receipt",
            route.to_str().unwrap(),
        ],
    );
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]).trim().to_owned();
    let merge = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &base,
            "-p",
            &head,
            "-m",
            "fixture merge",
        ],
    );
    let tested_head = merge.trim().to_owned();
    git(root, &["checkout", "-q", "--detach", &tested_head]);
    let execution_parent = tempdir().expect("isolated execution parent");
    let execution = execution_parent
        .path()
        .canonicalize()
        .expect("fixture execution parent")
        .join("checkout");
    git(
        root,
        &[
            "worktree",
            "add",
            "--detach",
            execution.to_str().unwrap(),
            &tested_head,
        ],
    );
    let execution_status: Value = serde_json::from_slice(
        &run(&execution, &["work-item", "status", "--id", id, "--json"]).stdout,
    )
    .unwrap();
    let safe_actions = execution_status["safeActions"]
        .as_array()
        .expect("safe actions");
    if safe_actions.iter().any(|action| action == "run_preflight") {
        run(&execution, &["preflight", "--contract", contract]);
    } else {
        assert!(
            safe_actions
                .iter()
                .any(|action| action == "run_verification"),
            "fixture must offer preflight or verification: {execution_status}"
        );
    }
    let mut environment = std::collections::BTreeMap::new();
    let mut cargo_context = Value::Null;
    #[cfg(target_os = "linux")]
    let mut runner_variable = None;
    if targeted_packages {
        for key in ["PATH", "HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
            if let Ok(value) = std::env::var(key) {
                environment.insert(key.to_string(), value);
            }
        }
        let cargo_home = root.join("target/test-cargo-home");
        fs::create_dir_all(&cargo_home).unwrap();
        environment.insert("CARGO_HOME".into(), cargo_home.display().to_string());
        environment.insert("CARGO_NET_OFFLINE".into(), "true".into());
        environment.insert(
            "CARGO_TARGET_DIR".into(),
            root.join("target/fixture-build").display().to_string(),
        );
        let marker_directory = root.join("target/package-execution-markers");
        fs::create_dir_all(&marker_directory).unwrap();
        environment.insert(
            "WORKSPACE_PACKAGE_COVERAGE_MARKER_DIR".into(),
            marker_directory.display().to_string(),
        );
        let host_output = Command::new("rustc").arg("-vV").output().unwrap();
        let host_output = String::from_utf8(host_output.stdout).unwrap();
        let host = host_output
            .lines()
            .find_map(|line| line.strip_prefix("host: "))
            .unwrap();
        let observer = root
            .canonicalize()
            .unwrap()
            .join("target/release/cockpit-process-observer-test-runner");
        fs::create_dir_all(observer.parent().unwrap()).unwrap();
        pinned_fixture_cli::isolated_executable_copy::copy(
            env!("CARGO_BIN_EXE_cockpit-process-observer-test-runner"),
            &observer,
            std::time::Duration::from_secs(120),
        )
        .unwrap();
        let observer_digest = hex::encode(Sha256::digest(fs::read(&observer).unwrap()));
        let variable = format!(
            "CARGO_TARGET_{}_RUNNER",
            host.replace('-', "_").to_ascii_uppercase()
        );
        #[cfg(target_os = "linux")]
        {
            runner_variable = Some(variable.clone());
        }
        environment.insert(variable, observer.display().to_string());
        environment.insert(
            "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256".into(),
            observer_digest.clone(),
        );
        cargo_context = serde_json::json!({"hostTarget":host, "configuration":"absent",
            "runnerPath":observer, "runnerDigest":format!("sha256:{observer_digest}")});
    }
    let output = gate_plan_step("execute_initial_checks", || {
        if targeted_packages {
            let output = Command::new(binary)
                .env_clear()
                .envs(&environment)
                .args(["verify", "--work-item", id, "--repo"])
                .arg(&execution)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let result: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(result["nodesExecuted"], 2);
            let marker_directory = root.join("target/package-execution-markers");
            let mut executed_packages = fs::read_dir(&marker_directory)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect::<Vec<_>>();
            executed_packages.sort();
            assert_eq!(executed_packages, ["alpha", "beta"]);
            for entry in fs::read_dir(&marker_directory).unwrap() {
                fs::remove_file(entry.unwrap().path()).unwrap();
            }
            output
        } else {
            run(&execution, &["verify", "--work-item", id])
        }
    });
    let relative = ".ai/evidence/WI-ROUTE-FIXTURE.verification.json";
    fs::create_dir_all(root.join(".ai/evidence")).unwrap();
    fs::copy(execution.join(relative), root.join(relative)).unwrap();
    let status: Value =
        serde_json::from_slice(&run(root, &["work-item", "status", "--id", id, "--json"]).stdout)
            .unwrap();
    assert_eq!(status["verification"], "verified");
    assert_eq!(status["evidenceFreshness"]["state"], "fresh");
    let digest = |bytes: &[u8]| format!("sha256:{}", hex::encode(Sha256::digest(bytes)));
    let artifact = root.join("target/hosted-runtime-verification.json");
    fs::copy(root.join(relative), &artifact).unwrap();
    fs::write(
        root.join("target/hosted-runtime-execution.json"),
        &output.stdout,
    )
    .unwrap();
    let orchestration = root.join("target/hosted-runtime-orchestration.json");
    for (key, value) in [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_REPOSITORY", "example/fixture"),
        ("GITHUB_RUN_ID", "1"),
        ("GITHUB_RUN_ATTEMPT", "1"),
        ("GITHUB_JOB", "quality"),
        ("GITHUB_SHA", tested_head.as_str()),
        ("RUNNER_OS", "Linux"),
    ] {
        environment.insert(key.into(), value.into());
    }
    let environment_digest =
        digest(&serde_json::to_vec(&environment.iter().collect::<Vec<_>>()).unwrap());
    let record = serde_json::json!({"schemaVersion":1,"workItemId":id,"runtimeDigest":digest(&fs::read(binary).unwrap()),"executionRepository":execution.canonicalize().unwrap(),"formalReceiptDigest":digest(&fs::read(&artifact).unwrap()),"initialActions":[],"refreshedActions":[],"preflightState":"passed","verificationState":"passed","failureReason":null,"executionOutput":{"schemaVersion":1,"source":"runtime_stdout","file":"hosted-runtime-execution.json","sha256":digest(&output.stdout),"providerContext":{"repository":"example/fixture","runId":"1","runAttempt":"1","job":"quality","headSha":tested_head,"runnerOs":"Linux"},"environmentDigest":environment_digest,"cargoContext":cargo_context}});
    fs::write(&orchestration, serde_json::to_vec(&record).unwrap()).unwrap();
    let validate = || {
        Command::new(binary)
            .args([
                "gate-plan",
                "--repo",
                root.to_str().unwrap(),
                "--manifest",
                "manifest.json",
                "--receipt",
                route.to_str().unwrap(),
                "--validate-receipt",
                "--hosted-verification-repository",
                execution.to_str().unwrap(),
                "--hosted-verification-orchestration",
                orchestration.to_str().unwrap(),
            ])
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_REPOSITORY", "example/fixture")
            .env("GITHUB_RUN_ID", "1")
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("GITHUB_JOB", "quality")
            .env("GITHUB_SHA", &tested_head)
            .env("RUNNER_OS", "Linux")
            .output()
            .unwrap()
    };
    let success = gate_plan_step("validate_original_receipt", validate);
    assert!(
        success.status.success(),
        "valid real Runtime receipt rejected: {}",
        String::from_utf8_lossy(&success.stderr)
    );
    if targeted_packages {
        let route_document: Value = serde_json::from_slice(&fs::read(&route).unwrap()).unwrap();
        #[cfg(target_os = "linux")]
        let mut coverage_environment = environment.clone();
        #[cfg(not(target_os = "linux"))]
        let coverage_environment = environment.clone();
        let differs_in_cargo_home = match context_case {
            HostedCargoContextCase::AsRecorded => false,
            #[cfg(target_os = "linux")]
            HostedCargoContextCase::DifferentCargoHome => {
                assert!(alpha_command_is_filtered);
                let alternate_home = root.join("target/alternate-cargo-home");
                fs::create_dir_all(&alternate_home).unwrap();
                coverage_environment
                    .insert("CARGO_HOME".into(), alternate_home.display().to_string());
                true
            }
            #[cfg(target_os = "linux")]
            HostedCargoContextCase::ForeignRunner => {
                assert!(alpha_command_is_filtered);
                coverage_environment.insert(
                    runner_variable.as_ref().unwrap().clone(),
                    "foreign-runner".into(),
                );
                false
            }
        };
        let run_coverage = |run_environment: &std::collections::BTreeMap<String, String>| {
            Command::new(binary)
                .env_clear()
                .envs(run_environment)
                .env("AI_COCKPIT_GATE_ID", "workspace_package_tests")
                .env("AI_COCKPIT_VERIFICATION_RECEIPT", &artifact)
                .env(
                    "AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST",
                    route_document["receiptDigest"].as_str().unwrap(),
                )
                .env(
                    "AI_COCKPIT_GATE_MANIFEST_DIGEST",
                    route_document["manifestDigest"].as_str().unwrap(),
                )
                .args([
                    "gate-plan",
                    "--manifest",
                    "manifest.json",
                    "--validate-receipt",
                    "--run-hosted-workspace-packages",
                    "--repo",
                ])
                .arg(root)
                .arg("--receipt")
                .arg(&route)
                .arg("--hosted-verification-repository")
                .arg(&execution)
                .arg("--hosted-verification-orchestration")
                .arg(&orchestration)
                .output()
                .unwrap()
        };
        let marker_directory = root.join("target/package-execution-markers");
        let read_executed_packages = || {
            let mut packages = fs::read_dir(&marker_directory)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect::<Vec<_>>();
            packages.sort();
            packages
        };
        let execute = gate_plan_step("run_workspace_coverage", || {
            run_coverage(&coverage_environment)
        });
        #[cfg(target_os = "linux")]
        if matches!(context_case, HostedCargoContextCase::ForeignRunner) {
            assert!(!execute.status.success());
            assert!(
                String::from_utf8_lossy(&execute.stderr)
                    .contains("safe process-observer isolation"),
                "foreign runner rejection should explain the isolation requirement: {execute:?}"
            );
            assert!(read_executed_packages().is_empty());
            assert!(!root.join("target/workspace-package-coverage.json").exists());
            git(
                root,
                &["worktree", "remove", "--force", execution.to_str().unwrap()],
            );
            return;
        }
        assert!(execute.status.success(), "{execute:?}");
        let report: Value = serde_json::from_slice(
            &fs::read(root.join("target/workspace-package-coverage.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(report["planned"], serde_json::json!(["alpha", "beta"]));
        assert_eq!(report["executed"], report["planned"]);
        if differs_in_cargo_home {
            assert!(alpha_command_is_filtered);
            assert_eq!(report["executedByHostedRuntime"], serde_json::json!([]));
            assert_eq!(report["executedByCoverageRunner"], report["planned"]);
            assert_eq!(report["processesSpawned"], 2);
            assert_eq!(read_executed_packages(), ["alpha", "beta"]);
        } else if alpha_command_is_filtered {
            assert_eq!(
                report["executedByHostedRuntime"],
                serde_json::json!(["beta"])
            );
            assert_eq!(
                report["executedByCoverageRunner"],
                serde_json::json!(["alpha"])
            );
            assert_eq!(report["processesSpawned"], 1);
            assert_eq!(read_executed_packages(), ["alpha"]);
            assert_eq!(report["groups"].as_array().unwrap().len(), 1);
            assert_eq!(report["groups"][0]["package"], "alpha");
            assert_eq!(report["groups"][0]["state"], "passed");
            assert_eq!(
                report["hostedTargetInventory"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|target| target["package"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                ["beta"]
            );
        } else {
            assert_eq!(report["executedByHostedRuntime"], report["planned"]);
            assert_eq!(report["executedByCoverageRunner"], serde_json::json!([]));
            assert_eq!(report["processesSpawned"], 0);
            assert!(read_executed_packages().is_empty());
        }

        git(
            root,
            &["worktree", "remove", "--force", execution.to_str().unwrap()],
        );
        return;
    }
    let original_receipt = fs::read(root.join(relative)).unwrap();
    for (key, value) in [
        ("workItemId", serde_json::json!("WI-OTHER")),
        ("runtimeDigest", serde_json::json!("sha256:wrong")),
        ("formalReceiptDigest", serde_json::json!("sha256:wrong")),
        ("verificationState", serde_json::json!("failed")),
    ] {
        let mut forged = record.clone();
        forged[key] = value;
        fs::write(&orchestration, serde_json::to_vec(&forged).unwrap()).unwrap();
        assert!(
            !validate().status.success(),
            "foreign {key} must be rejected"
        );
    }
    fs::write(&orchestration, serde_json::to_vec(&record).unwrap()).unwrap();
    let mut wrong_head = record.clone();
    wrong_head["executionOutput"]["providerContext"]["headSha"] = serde_json::json!(head);
    fs::write(&orchestration, serde_json::to_vec(&wrong_head).unwrap()).unwrap();
    assert!(
        !validate().status.success(),
        "PR head is not the tested merge HEAD"
    );
    let captured_path = root.join("target/hosted-runtime-execution.json");
    let captured = fs::read(&captured_path).unwrap();
    let duplicate =
        String::from_utf8(captured.clone())
            .unwrap()
            .replacen('{', "{\"passed\":true,", 1);
    let mut duplicate_record = record.clone();
    duplicate_record["executionOutput"]["sha256"] = serde_json::json!(digest(duplicate.as_bytes()));
    fs::write(&captured_path, duplicate).unwrap();
    fs::write(
        &orchestration,
        serde_json::to_vec(&duplicate_record).unwrap(),
    )
    .unwrap();
    assert!(
        !validate().status.success(),
        "duplicate stdout keys must be rejected even after rehash"
    );
    fs::write(&captured_path, captured).unwrap();
    fs::write(&orchestration, serde_json::to_vec(&record).unwrap()).unwrap();
    let alternate = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &base,
            "-p",
            &head,
            "-m",
            "different fixture merge",
        ],
    );
    git(root, &["checkout", "-q", "--detach", alternate.trim()]);
    assert!(
        !validate().status.success(),
        "source HEAD drift must be rejected"
    );
    git(root, &["checkout", "-q", "--detach", &tested_head]);
    fs::write(root.join("unexpected.txt"), "unexpected").unwrap();
    assert!(
        !validate().status.success(),
        "unrelated untracked path must remain visible"
    );
    fs::remove_file(root.join("unexpected.txt")).unwrap();
    let mut altered = original_receipt.clone();
    altered.push(b' ');
    fs::write(root.join(relative), altered).unwrap();
    assert!(
        !validate().status.success(),
        "receipt replacement must fail closed"
    );
    fs::write(root.join(relative), &original_receipt).unwrap();
    fs::write(root.join("README.md"), "modified source\n").unwrap();
    assert!(
        !validate().status.success(),
        "source drift must fail closed"
    );
    fs::write(root.join("README.md"), "fixture\n").unwrap();
    git(root, &["add", relative]);
    assert!(
        !validate().status.success(),
        "tracked evidence must remain a routed path"
    );
    git(root, &["reset", "-q", "HEAD", "--", relative]);
    fs::remove_file(root.join(relative)).unwrap();
    std::os::unix::fs::symlink(execution.join(relative), root.join(relative)).unwrap();
    assert!(
        !validate().status.success(),
        "symlinked evidence must fail closed"
    );
    fs::remove_file(root.join(relative)).unwrap();
    fs::write(root.join(relative), &original_receipt).unwrap();
    let evidence_dir = root.join(".ai/evidence");
    let saved_dir = root.join(".ai/evidence-saved");
    fs::rename(&evidence_dir, &saved_dir).unwrap();
    std::os::unix::fs::symlink(&saved_dir, &evidence_dir).unwrap();
    assert!(
        !validate().status.success(),
        "symlinked evidence parent must fail closed"
    );
    fs::remove_file(&evidence_dir).unwrap();
    fs::rename(&saved_dir, &evidence_dir).unwrap();
    git(
        root,
        &["worktree", "remove", "--force", execution.to_str().unwrap()],
    );
}

#[test]
fn candidate_preflight_records_bound_format_result_and_deferrals() {
    let _trace = gate_plan_case("candidate_preflight_records_bound_format_result_and_deferrals");
    let runtime = Path::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    let outer_digest = cockpit_release::manifest::sha256_file(runtime).unwrap();
    for (source, expected) in [
        ("pub fn healthy() {}\n", "passed"),
        ("pub fn   unformatted( ) { }\n", "failed"),
    ] {
        let fixture = candidate_format_fixture(source, expected == "failed");
        let root = fixture.path();
        let receipt = root.join("route.json");
        let route: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        let before = git(&root.join("checkout"), &["worktree", "list", "--porcelain"]);
        let output = invoke_candidate_preflight(root);
        assert_eq!(
            cockpit_release::manifest::sha256_file(runtime).unwrap(),
            outer_digest,
            "synthetic formatter compilation overwrote the real test CLI"
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report: Value =
            serde_json::from_slice(&fs::read(root.join("report.json")).expect("report")).unwrap();
        assert_eq!(report["route"]["receiptDigest"], route["receiptDigest"]);
        assert!(report["route"].get("selectedProfile").is_none());
        assert_eq!(
            report["route"]["requiredGates"],
            if expected == "failed" { 3 } else { 2 }
        );
        assert_eq!(report["candidate"], route["headRevision"]);
        assert_eq!(report["tag"]["state"], "absent");
        assert_eq!(report["verdict"], "fail");
        assert!(
            report["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|problem| {
                    problem.as_str().is_some_and(|message| {
                        message.contains("does not carry the active Contract")
                    })
                })
        );
        assert_eq!(report["notRun"][0]["id"], "contract_aware_gate");
        assert_eq!(report["notRun"][1]["id"], "workspace_package_tests");
        assert_eq!(report["gates"][0]["id"], "workspace_format");
        assert_eq!(report["gates"][0]["result"], expected);
        if expected == "failed" {
            assert_eq!(
                report["launchedGateIds"],
                serde_json::json!(["workspace_format"])
            );
            assert!(
                report["gates"][0]["tail"]
                    .to_string()
                    .contains("unformatted")
            );
            assert_eq!(
                report["gates"][1],
                serde_json::json!({"id":"release_action_runtime","result":"skipped","because":["workspace_format"]})
            );
        } else {
            assert_eq!(
                report["gates"]
                    .as_array()
                    .expect("local gate results")
                    .len(),
                1
            );
            assert_eq!(
                report["launchedGateIds"],
                serde_json::json!(["workspace_format"])
            );
        }
        assert_eq!(
            git(&root.join("checkout"), &["worktree", "list", "--porcelain"]),
            before
        );
        assert!(git(&root.join("checkout"), &["status", "--porcelain"]).is_empty());
        assert!(git(&root.join("origin.git"), &["for-each-ref"]).is_empty());
    }
}

#[test]
fn candidate_preflight_rejects_a_route_for_different_manifest_bytes() {
    let _trace = gate_plan_case("candidate_preflight_rejects_a_route_for_different_manifest_bytes");
    let fixture = candidate_format_fixture("pub fn healthy() {}\n", false);
    let root = fixture.path();
    let checkout = root.join("checkout");
    let manifest = checkout.join("tests/ci/repository_gate_manifest.json");
    let mut bytes = fs::read(&manifest).unwrap();
    bytes.push(b'\n');
    fs::write(manifest, bytes).unwrap();
    git(&checkout, &["commit", "-qam", "change manifest bytes"]);
    let output = invoke_candidate_preflight(root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("manifestDigest"),
        "{output:?}"
    );
    assert!(output.stdout.is_empty());
    assert!(!root.join("report.json").exists());
}

#[test]
fn candidate_receipt_missing_digest_is_rejected_before_reporting() {
    let _trace = gate_plan_case("candidate_receipt_missing_digest_is_rejected_before_reporting");
    let fixture = candidate_format_fixture("pub fn healthy() {}\n", false);
    let root = fixture.path();
    let path = root.join("route.json");
    let mut receipt: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(
        receipt
            .as_object_mut()
            .unwrap()
            .remove("receiptDigest")
            .is_some()
    );
    fs::write(&path, serde_json::to_vec(&receipt).unwrap()).unwrap();

    let output = invoke_candidate_preflight(root);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("missing field `receiptDigest`"),
        "{output:?}"
    );
    assert!(!root.join("report.json").exists());
}

fn candidate_format_fixture(source: &str, dependent: bool) -> tempfile::TempDir {
    candidate_gate_fixture(source, dependent, false)
}

fn candidate_gate_fixture(source: &str, dependent: bool, shadow: bool) -> tempfile::TempDir {
    let fixture = tempdir().expect("candidate fixture");
    let root = fixture.path();
    let checkout = root.join("checkout");
    let manifest_path = "tests/ci/repository_gate_manifest.json";
    let mut manifest: Value = serde_json::from_str(include_str!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .expect("source manifest");
    manifest
        .as_object_mut()
        .unwrap()
        .remove("prePushRegressions");
    let gates = manifest["gates"].as_array_mut().expect("source gates");
    gates.retain(|gate| {
        if shadow {
            return gate["id"] == "ci_runtime_shadow_regression";
        }
        matches!(
            gate["id"].as_str(),
            Some("workspace_format" | "workspace_package_tests")
        ) || (dependent && gate["id"] == "release_action_runtime")
    });
    for gate in gates {
        gate["dependsOn"] = if gate["id"] == "release_action_runtime" {
            serde_json::json!(["workspace_format"])
        } else {
            serde_json::json!([])
        };
    }
    fs::create_dir(&checkout).unwrap();
    git(root, &["init", "-q", "--bare", "origin.git"]);
    git(&checkout, &["init", "-q"]);
    git(&checkout, &["config", "user.name", "Candidate Fixture"]);
    git(
        &checkout,
        &["config", "user.email", "fixture@example.invalid"],
    );
    git(
        &checkout,
        &[
            "remote",
            "add",
            "origin",
            root.join("origin.git").to_str().unwrap(),
        ],
    );
    git(&checkout, &["commit", "-qm", "base", "--allow-empty"]);
    fs::create_dir_all(checkout.join("tests/ci")).unwrap();
    if shadow {
        let policy = "crates/cockpit-verification/src/bin/cockpit-runtime-shadow-policy.rs";
        let source = checkout.join(policy);
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(policy),
            source,
        )
        .unwrap();
    }
    fs::create_dir_all(checkout.join("src")).unwrap();
    fs::write(
        checkout.join(manifest_path),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(checkout.join("src/lib.rs"), source).unwrap();
    workspace_format_fixture::write_package(&checkout, "9.9.9");
    fs::create_dir(checkout.join(".cargo")).unwrap();
    fs::write(
        checkout.join(".cargo/config.toml"),
        "[build]\ntarget-dir = \"../formatter-target\"\n",
    )
    .unwrap();
    workspace_format_fixture::write_forwarder(&checkout);
    git(&checkout, &["add", "."]);
    git(&checkout, &["commit", "-qm", "candidate"]);
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["gate-plan", "--repo"])
        .arg(&checkout)
        .args([
            "--manifest",
            manifest_path,
            "--base",
            "HEAD^",
            "--head",
            "HEAD",
            "--stage",
            "release",
            "--receipt",
        ])
        .arg(root.join("route.json"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fixture
}

#[test]
fn ci_route_verifies_work_item_counterparts_in_the_source_checkout() {
    let _trace = gate_plan_case("ci_route_verifies_work_item_counterparts_in_the_source_checkout");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__ci-quality-route", "verify-work-item-counterparts"])
        .env("GITHUB_WORKSPACE", &root)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn ci_route_uses_the_planned_head_and_binds_the_exact_shared_receipt() {
    let _trace =
        gate_plan_case("ci_route_uses_the_planned_head_and_binds_the_exact_shared_receipt");
    let fixture = candidate_format_fixture("pub fn healthy() {}\n", false);
    let checkout = fixture.path().join("checkout");
    let head = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let base = git(&checkout, &["rev-parse", "HEAD^"]).trim().to_owned();
    let target = checkout.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(
        target.join("quality-selection.json"),
        br#"{"contractPath":null}"#,
    )
    .unwrap();
    let output = fixture.path().join("github-output");
    fs::write(&output, b"").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__ci-quality-route")
        .env("GITHUB_WORKSPACE", &checkout)
        .env("GITHUB_EVENT_NAME", "push")
        .env("GITHUB_SHA", &head)
        .env("ROUTE_BASE_REVISION", "")
        .env("ROUTE_HEAD_REVISION", &head)
        .env("GITHUB_OUTPUT", &output)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let route: Value =
        serde_json::from_slice(&fs::read(target.join("quality-route.json")).unwrap()).unwrap();
    assert_eq!(route["stage"], "merge");
    assert_eq!(route["headRevision"], head);
    assert_eq!(route["baseRevision"], base);
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        format!(
            "route_receipt_digest={}\n",
            route["receiptDigest"].as_str().unwrap()
        )
    );

    let verify_route = |digest: &str| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__ci-quality-route", "verify-shared-route"])
            .env("GITHUB_WORKSPACE", &checkout)
            .env("ROUTE_RECEIPT_DIGEST_FROM_PLAN", digest)
            .output()
            .unwrap()
    };
    let digest = route["receiptDigest"].as_str().unwrap();
    let result = verify_route(digest);
    assert!(result.status.success(), "{result:?}");
    let result = verify_route(&format!("sha256:{}", "0".repeat(64)));
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("quality route receipt changed"));

    let mut altered = route.clone();
    altered["executionOrder"] = serde_json::json!(["different-action"]);
    fs::write(
        target.join("quality-route.json"),
        serde_json::to_vec(&altered).unwrap(),
    )
    .unwrap();
    let result = verify_route(digest);
    assert!(
        !result.status.success(),
        "altered route accepted: {result:?}"
    );

    let docs = checkout.join("docs/work-items");
    let verify_counterparts = || {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__ci-quality-route", "verify-work-item-counterparts"])
            .env("GITHUB_WORKSPACE", &checkout)
            .output()
            .unwrap()
    };
    let result = verify_counterparts();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("docs/work-items"));
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("WI-CI-example.md"), "fixture").unwrap();
    let result = verify_counterparts();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("WI-CI-example.zh-CN.md"));
    fs::write(docs.join("WI-CI-example.zh-CN.md"), "fixture").unwrap();
    let result = verify_counterparts();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("WI-CI-example.ja.md"));
    fs::write(docs.join("WI-CI-example.ja.md"), "fixture").unwrap();
    let result = verify_counterparts();
    assert!(result.status.success(), "{result:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn ci_route_hosted_dispatch_demands_the_observer_and_a_bound_gate_manifest() {
    let _trace =
        gate_plan_case("ci_route_hosted_dispatch_demands_the_observer_and_a_bound_gate_manifest");
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let release = root.join("target/release");
    fs::create_dir_all(&release).unwrap();
    let runtime = release.join("ai-cockpit");
    pinned_fixture_cli::isolated_executable_copy::copy(
        env!("CARGO_BIN_EXE_ai-cockpit"),
        &runtime,
        std::time::Duration::from_secs(120),
    )
    .unwrap();
    let observer = release.join("cockpit-process-observer-test-runner");
    let observer_bytes = b"ordinary fixture for the independently verified observer digest";
    fs::write(&observer, observer_bytes).unwrap();
    fs::set_permissions(&observer, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        release.join("cockpit-runtime-shadow-policy.sha256"),
        format!("{}\n", "0".repeat(64)),
    )
    .unwrap();
    let invoke = |digest: &str| {
        Command::new(&runtime)
            .args(["__ci-quality-route", "run-hosted-gates"])
            .env("GITHUB_WORKSPACE", &root)
            .env("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER", &observer)
            .env("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256", digest)
            .env("ROUTE_LANE", "ordinary")
            .env("ROUTE_CONTRACT_PATH", "")
            .output()
            .unwrap()
    };
    let report = root.join("target/repository-gates.json");
    let rejected = invoke(&"0".repeat(64));
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("pinned process observer digest"));
    assert!(!report.exists());

    let checksum = cockpit_core::Digest::sha256_bytes(observer_bytes);
    let rejected = invoke(checksum.as_str().strip_prefix("sha256:").unwrap());
    assert!(!rejected.status.success());
    let report = fs::read_to_string(report).expect("actual hosted gate preflight result");
    assert!(report.contains("gate_runner_preflight_failed"), "{report}");
    assert!(report.contains("gate manifest"), "{report}");
}

#[cfg(unix)]
#[test]
fn ci_route_records_digests_for_the_exact_executable_build_artifacts() {
    let _trace =
        gate_plan_case("ci_route_records_digests_for_the_exact_executable_build_artifacts");
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    let fixture = tempfile::tempdir().unwrap();
    let release = fixture.path().join("target/release");
    fs::create_dir_all(&release).unwrap();
    let files = [
        "ai-cockpit",
        "cockpit-runtime-shadow-policy",
        "cockpit-process-observer-test-runner",
    ];
    for name in files {
        let path = release.join(name);
        fs::write(&path, name).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__ci-quality-route", "record-build-digests"])
        .env("GITHUB_WORKSPACE", fixture.path())
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    for name in files {
        assert_eq!(
            fs::read_to_string(release.join(format!("{name}.sha256"))).unwrap(),
            format!("{}\n", hex::encode(Sha256::digest(name)))
        );
    }
}

fn candidate_preflight_command(root: &Path, timeout: &str, tag: &str) -> Command {
    let mut command = workspace_format_fixture::isolated_cli(&root.join("formatter-target"));
    command
        .args(["__candidate-preflight", "--repo"])
        .arg(root.join("checkout"))
        .args([
            "--candidate",
            "HEAD",
            "--work-item",
            "WI-CANDIDATE-FIXTURE",
            "--to-tag",
            tag,
            "--gate-timeout-seconds",
            timeout,
            "--route-receipt",
        ])
        .arg(root.join("route.json"))
        .arg("--report")
        .arg(root.join("report.json"))
        .env("GIT_ALLOW_PROTOCOL", "file");
    command
}

fn invoke_candidate_preflight(root: &Path) -> std::process::Output {
    candidate_preflight_command(root, "120", "v9.9.9")
        .output()
        .expect("run the Rust candidate preflight")
}

#[cfg(unix)]
#[derive(Clone, Copy)]
enum FormatterFixture {
    Pass,
    Fail,
    Wait { millis: u64, exit: i32 },
}

#[cfg(unix)]
fn isolated_candidate_batch(
    formatter: Option<FormatterFixture>,
    timeout: &str,
    dependent: bool,
) -> Value {
    let fixture = candidate_format_fixture("pub fn healthy() {}\n", dependent);
    let root = fixture.path();
    let path = root.join("tools");
    fs::create_dir(&path).expect("create isolated PATH");
    let found = Command::new("which")
        .arg("git")
        .output()
        .expect("locate git");
    assert!(found.status.success(), "missing test tool git");
    let executable = String::from_utf8(found.stdout).expect("git path");
    std::os::unix::fs::symlink(executable.trim(), path.join("git")).expect("expose git");
    if let Some(formatter) = formatter {
        let body = match formatter {
            FormatterFixture::Pass => String::new(),
            FormatterFixture::Fail => r#"eprintln!("synthetic formatter failure: unbound variable"); std::process::exit(23);"#.to_owned(),
            FormatterFixture::Wait { millis, exit } => format!(
                "std::thread::sleep(std::time::Duration::from_millis({millis})); std::process::exit({exit});"
            ),
        };
        let manifest: Value = serde_json::from_slice(
            &fs::read(root.join("checkout/tests/ci/repository_gate_manifest.json")).unwrap(),
        )
        .unwrap();
        let formatter = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == "workspace_format")
            .unwrap();
        let (program, args) = formatter["command"]
            .as_array()
            .unwrap()
            .split_first()
            .unwrap();
        assert_eq!(program, "cargo");
        let expected = args
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect::<Vec<_>>();
        native_fixture::compile(
            &path,
            "cargo",
            &format!(
                r#"fn main() {{
                let args = std::env::args_os().skip(1).collect::<Vec<_>>();
                assert_eq!(args, {expected:?});
                {body}
            }}"#
            ),
        );
    }
    let output = candidate_preflight_command(root, timeout, "v9.9.9")
        .env("PATH", path)
        .output()
        .expect("launch real Rust candidate preflight without Bash or Python");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(
        &fs::read(root.join("report.json"))
            .unwrap_or_else(|error| panic!("bound report: {error}; {output:?}")),
    )
    .expect("candidate report JSON");
    let route: Value = serde_json::from_slice(&fs::read(root.join("route.json")).expect("route"))
        .expect("route JSON");
    assert_eq!(report["route"]["receiptDigest"], route["receiptDigest"]);
    assert_eq!(
        report["route"]["requiredGates"],
        if dependent { 3 } else { 2 }
    );
    assert_eq!(report["notRun"][0]["id"], "contract_aware_gate");
    assert_eq!(
        report["notRun"][1],
        serde_json::json!({
            "id": "workspace_package_tests",
            "reason": "needs a built Runtime or a long-running build",
        })
    );
    assert_eq!(report["notRun"].as_array().unwrap().len(), 2);
    assert_eq!(report["environment"]["bash"], "not_applicable");
    assert_eq!(report["verdict"], "fail");
    report
}

#[cfg(unix)]
#[test]
fn candidate_batch_preserves_failure_order_and_blocks_dependent_gate() {
    let _trace =
        gate_plan_case("candidate_batch_preserves_failure_order_and_blocks_dependent_gate");
    let passed = isolated_candidate_batch(Some(FormatterFixture::Pass), "5", false);
    assert_eq!(
        passed["launchedGateIds"],
        serde_json::json!(["workspace_format"])
    );
    assert_eq!(
        passed["gates"],
        serde_json::json!([{"id":"workspace_format","result":"passed"}])
    );

    let report = isolated_candidate_batch(Some(FormatterFixture::Fail), "5", true);
    assert_eq!(
        report["launchedGateIds"],
        serde_json::json!(["workspace_format"])
    );
    assert_eq!(
        report["gates"],
        serde_json::json!([
            {"id":"workspace_format","result":"failed","tail":["synthetic formatter failure: unbound variable"]},
            {"id":"release_action_runtime","result":"skipped","because":["workspace_format"]},
        ])
    );
}

#[cfg(unix)]
#[test]
fn candidate_batch_reports_missing_and_timed_out_required_gates() {
    let _trace = gate_plan_case("candidate_batch_reports_missing_and_timed_out_required_gates");
    for (body, expected_tail, launched) in [
        (
            None,
            "could not start registered candidate gate",
            serde_json::json!([]),
        ),
        (
            Some(FormatterFixture::Wait {
                millis: 5_000,
                exit: 77,
            }),
            "timed out after 1s",
            serde_json::json!(["workspace_format"]),
        ),
    ] {
        let report = isolated_candidate_batch(body, "1", true);
        assert_eq!(report["launchedGateIds"], launched);
        assert_eq!(
            report["gates"],
            serde_json::json!([
                {"id":"workspace_format","result":"failed","tail":[expected_tail]},
                {"id":"release_action_runtime","result":"skipped","because":["workspace_format"]},
            ])
        );
    }
}

struct CandidateIdentityFixture {
    directory: tempfile::TempDir,
}

impl CandidateIdentityFixture {
    fn new(version: &str) -> Self {
        Self::with_contract("pub fn healthy() {}\n", false, version, true)
    }

    fn with_format_gates(source: &str, dependent: bool) -> Self {
        Self::with_contract(source, dependent, "9.9.9", false)
    }

    fn with_contract(source: &str, dependent: bool, version: &str, format_only: bool) -> Self {
        let directory = candidate_format_fixture(source, dependent);
        let fixture = Self { directory };
        let checkout = fixture.checkout();
        let base = git(&checkout, &["rev-parse", "HEAD^"]);
        let contract = checkout.join(".ai/work-items/active/WI-CANDIDATE-FIXTURE.contract.json");
        fs::create_dir_all(contract.parent().unwrap()).unwrap();
        fs::write(
            &contract,
            serde_json::to_vec(&serde_json::json!({
                "workItemId": "WI-CANDIDATE-FIXTURE",
                "state": "implementation_active",
                "baseRevision": base.trim(),
                "resourceContext": {
                    "baseBranch": "main",
                    "baseRemote": "origin",
                    "branch": "fixture",
                    "pullRequest": "fixture-identity",
                    "provider": "fixture",
                    "worktree": checkout,
                },
            }))
            .unwrap(),
        )
        .unwrap();
        if format_only {
            let manifest_path = checkout.join("tests/ci/repository_gate_manifest.json");
            let mut manifest: Value =
                serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
            manifest["gates"]
                .as_array_mut()
                .unwrap()
                .retain(|gate| gate["id"] == "workspace_format");
            fs::write(manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        }
        fixture.write_version(version);
        fixture.commit("record synthetic candidate inputs");
        fixture
    }

    fn checkout(&self) -> std::path::PathBuf {
        self.directory.path().join("checkout")
    }

    fn bare(&self) -> std::path::PathBuf {
        self.directory.path().join("origin.git")
    }

    fn commit(&self, message: &str) {
        git(&self.checkout(), &["add", "-A"]);
        git(&self.checkout(), &["commit", "-qm", message]);
    }

    fn write_version(&self, version: &str) {
        workspace_format_fixture::write_package(&self.checkout(), version);
    }

    fn tag(&self, tag: &str, revision: &str, annotated: bool) {
        let checkout = self.checkout();
        if annotated {
            git(
                &checkout,
                &["tag", "-a", tag, "-m", "isolated tag", revision],
            );
        } else {
            git(&checkout, &["tag", tag, revision]);
        }
        let reference = format!("refs/tags/{tag}");
        git(
            &self.bare(),
            &[
                "-c",
                "protocol.file.allow=always",
                "fetch",
                "-q",
                "--no-tags",
                checkout.to_str().unwrap(),
                &format!("{reference}:{reference}"),
            ],
        );
    }

    fn write_route(&self) -> Value {
        let root = self.directory.path();
        let checkout = self.checkout();
        let receipt = checkout.join("fixture-route.json");
        let planned = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["gate-plan", "--repo"])
            .arg(&checkout)
            .args([
                "--manifest",
                "tests/ci/repository_gate_manifest.json",
                "--base",
                "HEAD^",
                "--head",
                "HEAD",
                "--stage",
                "release",
                "--risk",
                "high",
                "--receipt",
            ])
            .arg(&receipt)
            .output()
            .unwrap();
        assert!(planned.status.success(), "{planned:?}");
        let route: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        fs::rename(&receipt, root.join("route.json")).unwrap();
        route
    }

    fn run_bound(&self, tag: &str, status: i32, required: u64) -> (std::process::Output, Value) {
        let root = self.directory.path();
        let checkout = self.checkout();
        let bare = self.bare();
        let refs = git(&bare, &["for-each-ref"]);
        let route = self.write_route();
        let report_path = root.join("report.json");
        let output = candidate_preflight_command(root, "120", tag)
            .output()
            .expect("run candidate identity check");
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
        assert_eq!(report["candidate"], route["headRevision"]);
        assert_eq!(report["route"]["receiptDigest"], route["receiptDigest"]);
        assert_eq!(report["route"]["requiredGates"], required);
        assert!(report["route"].get("selectedProfile").is_none());
        assert_eq!(report["verdict"], if status == 0 { "pass" } else { "fail" });
        assert_eq!(
            report["launchedGateIds"],
            serde_json::json!(["workspace_format"])
        );
        assert_eq!(report["notRun"][0]["id"], "contract_aware_gate");
        assert!(report.get("contractGates").is_none());
        if status == 0 {
            assert_eq!(
                report["gates"],
                serde_json::json!([{"id":"workspace_format","result":"passed"}])
            );
        }
        assert_eq!(git(&bare, &["for-each-ref"]), refs);
        assert!(git(&checkout, &["status", "--porcelain"]).is_empty());
        (output, report)
    }

    fn check(&self, tag: &str, status: i32) -> Value {
        self.run_bound(tag, status, 1).1
    }

    fn run_registered_format(&self, status: i32, required: u64) -> (std::process::Output, Value) {
        let (output, report) = self.run_bound("v9.9.9", status, required);
        let deferred: Vec<_> = report["notRun"]
            .as_array()
            .unwrap()
            .iter()
            .map(|gate| gate["id"].as_str().unwrap())
            .collect();
        assert_eq!(deferred, ["contract_aware_gate", "workspace_package_tests"]);
        assert!(
            report["scope"]
                .as_str()
                .unwrap()
                .contains("local preflight only")
        );
        (output, report)
    }

    fn replace_format_command(&self) -> std::path::PathBuf {
        let marker = self.directory.path().join("gate-launched");
        let manifest_path = self
            .checkout()
            .join("tests/ci/repository_gate_manifest.json");
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
        assert_eq!(manifest["gates"][0]["id"], "workspace_format");
        manifest["gates"][0]["command"] = serde_json::json!(["git", "init", "-q", marker]);
        manifest["gates"][0]
            .as_object_mut()
            .unwrap()
            .remove("candidatePreflight");
        fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        self.commit("change the registered command in the isolated fixture");
        marker
    }

    fn assert_rejected_before_launch(&self, diagnostic: &str, marker: &Path) {
        let root = self.directory.path();
        let output = invoke_candidate_preflight(root);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
        assert!(!root.join("report.json").exists());
        assert!(!marker.exists());
    }
}

fn candidate_problem(report: &Value, expected: &str) {
    assert!(
        report["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem.as_str().unwrap().contains(expected)),
        "{report}"
    );
}

#[test]
fn candidate_identity_annotated_tag_binds_candidate() {
    let _trace = gate_plan_case("candidate_identity_annotated_tag_binds_candidate");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    fixture.tag("v9.9.9", "HEAD", true);
    let report = fixture.check("v9.9.9", 0);
    assert_eq!(report["tag"]["state"], "bound");
    assert_eq!(report["tag"]["peeledCommit"], report["candidate"]);
}

#[test]
fn candidate_identity_reserved_tag_is_unchanged() {
    let _trace = gate_plan_case("candidate_identity_reserved_tag_is_unchanged");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let previous = git(&fixture.checkout(), &["rev-parse", "HEAD^"]);
    fixture.tag("v9.9.9", "HEAD^", true);
    let report = fixture.check("v9.9.9", 3);
    assert_eq!(report["tag"]["state"], "reserved");
    assert_eq!(report["tag"]["peeledCommit"], previous.trim());
    candidate_problem(&report, "never moved or deleted");
}

#[test]
fn candidate_identity_lightweight_tag_is_reserved() {
    let _trace = gate_plan_case("candidate_identity_lightweight_tag_is_reserved");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    fixture.tag("v9.9.9", "HEAD", false);
    assert_eq!(fixture.check("v9.9.9", 3)["tag"]["state"], "reserved");
}

#[test]
fn candidate_identity_merge_commit_is_rejected() {
    let _trace = gate_plan_case("candidate_identity_merge_commit_is_rejected");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let checkout = fixture.checkout();
    git(&checkout, &["checkout", "-qb", "side", "HEAD^"]);
    fs::write(checkout.join("side.txt"), "side\n").unwrap();
    fixture.commit("side");
    git(&checkout, &["checkout", "-q", "-"]);
    git(
        &checkout,
        &["merge", "-q", "--no-ff", "-m", "merge", "side"],
    );
    candidate_problem(&fixture.check("v9.9.9", 1), "single-parent");
}

#[test]
fn candidate_identity_repaired_commit_needs_a_new_tag() {
    let _trace = gate_plan_case("candidate_identity_repaired_commit_needs_a_new_tag");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    fs::write(
        fixture.checkout().join("src/lib.rs"),
        "pub fn   unformatted( ) { }\n",
    )
    .unwrap();
    fixture.commit("first candidate");
    fixture.tag("v9.9.9", "HEAD", true);
    let tagged = git(&fixture.checkout(), &["rev-parse", "HEAD"]);
    fixture.write_version("9.9.10");
    fs::write(
        fixture.checkout().join("src/lib.rs"),
        "pub fn healthy() {}\n",
    )
    .unwrap();
    fixture.commit("repair");
    assert_eq!(
        fixture.check("v9.9.9", 3)["tag"]["peeledCommit"],
        tagged.trim()
    );
    assert_eq!(fixture.check("v9.9.10", 0)["tag"]["state"], "absent");
}

#[test]
fn candidate_identity_tag_must_match_version() {
    let _trace = gate_plan_case("candidate_identity_tag_must_match_version");
    let fixture = CandidateIdentityFixture::new("1.1.3");
    let report = fixture.check("v1.1.4", 1);
    assert_eq!(report["softwareVersion"], "1.1.3");
    candidate_problem(
        &report,
        "software version is 1.1.3 but the target tag v1.1.4 requires 1.1.4",
    );
    fixture.check("v1.1.3", 0);
}

#[test]
fn candidate_identity_version_update_matches_new_tag() {
    let _trace = gate_plan_case("candidate_identity_version_update_matches_new_tag");
    let fixture = CandidateIdentityFixture::new("1.1.3");
    fixture.write_version("1.1.4");
    fixture.commit("bump version");
    assert_eq!(fixture.check("v1.1.4", 0)["softwareVersion"], "1.1.4");
}

#[test]
fn candidate_identity_lockfile_version_drift_is_rejected() {
    let _trace = gate_plan_case("candidate_identity_lockfile_version_drift_is_rejected");
    let fixture = CandidateIdentityFixture::new("1.1.4");
    fs::write(
        fixture.checkout().join("Cargo.lock"),
        "[[package]]\nname = \"cockpit-cli\"\nversion = \"1.1.3\"\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fixture.commit("record mismatched synthetic lockfile");
    candidate_problem(
        &fixture.check("v1.1.4", 1),
        "Cargo.lock workspace packages not at 1.1.4: cockpit-cli",
    );
}

#[test]
fn candidate_identity_missing_version_is_rejected() {
    let _trace = gate_plan_case("candidate_identity_missing_version_is_rejected");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    fs::remove_file(fixture.checkout().join("Cargo.toml")).unwrap();
    fixture.commit("drop version");
    candidate_problem(&fixture.check("v9.9.9", 1), "workspace Cargo.toml");
}

#[test]
fn candidate_identity_malformed_manifest_is_rejected() {
    let _trace = gate_plan_case("candidate_identity_malformed_manifest_is_rejected");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    fs::write(
        fixture.checkout().join("Cargo.toml"),
        "[workspace.package]\nversion = \"9.9.9\"\ninvalid = [\n",
    )
    .unwrap();
    fixture.commit("malformed workspace manifest");
    let report = fixture.check("v9.9.9", 1);
    assert!(report["softwareVersion"].is_null());
    candidate_problem(&report, "Cargo.toml");
}

#[test]
fn candidate_local_registered_formatter_reports_success() {
    let _trace = gate_plan_case("candidate_local_registered_formatter_reports_success");
    let fixture = CandidateIdentityFixture::with_format_gates("pub fn healthy() {}\n", false);
    let (output, report) = fixture.run_registered_format(0, 2);
    assert_eq!(
        report["gates"],
        serde_json::json!([{"id":"workspace_format","result":"passed"}])
    );
    assert_valid_format_summary(&output, &report, true);
}

#[test]
fn candidate_local_format_failure_blocks_the_dependent_gate() {
    let _trace = gate_plan_case("candidate_local_format_failure_blocks_the_dependent_gate");
    let fixture =
        CandidateIdentityFixture::with_format_gates("pub fn   unformatted( ) { }\n", true);
    let (output, report) = fixture.run_registered_format(1, 3);
    let [failed, blocked] = report["gates"].as_array().unwrap().as_slice() else {
        panic!("expected one failed and one dependent gate: {report}");
    };
    assert_eq!(failed["id"], "workspace_format");
    assert_eq!(failed["result"], "failed");
    assert!(
        failed["tail"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().contains("unformatted"))
    );
    assert_eq!(
        *blocked,
        serde_json::json!({"id":"release_action_runtime","result":"skipped","because":["workspace_format"]})
    );
    assert_valid_format_summary(&output, &report, false);
}

#[test]
fn candidate_local_all_cheap_checks_pass_without_moving_refs() {
    let _trace = gate_plan_case("candidate_local_all_cheap_checks_pass_without_moving_refs");
    let fixture = CandidateIdentityFixture::with_format_gates("pub fn healthy() {}\n", false);
    let checkout = fixture.checkout();
    let refs = git(&checkout, &["for-each-ref"]);
    let worktrees = git(&checkout, &["worktree", "list", "--porcelain"]);
    let (_, report) = fixture.run_registered_format(0, 2);
    assert_eq!(report["tag"]["state"], "absent");
    assert_eq!(
        report["gates"],
        serde_json::json!([{"id":"workspace_format","result":"passed"}])
    );
    assert_eq!(git(&checkout, &["for-each-ref"]), refs);
    assert_eq!(
        git(&checkout, &["worktree", "list", "--porcelain"]),
        worktrees
    );
}

fn assert_valid_format_summary(output: &std::process::Output, report: &Value, passed: bool) {
    let head = report["candidate"].as_str().unwrap();
    let expected = if passed {
        "failed 0, not run 2; verdict pass\n"
    } else {
        "failed 1, not run 2; verdict fail\n  FAILED workspace_format\n"
    };
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "candidate {} tag v9.9.9: absent; gates run 1, {expected}",
            &head[..12]
        )
    );
}

#[test]
fn candidate_local_unregistered_command_is_rejected_before_launch() {
    let _trace = gate_plan_case("candidate_local_unregistered_command_is_rejected_before_launch");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let marker = fixture.replace_format_command();
    fixture.write_route();
    fixture.assert_rejected_before_launch("trusted local gate registration", &marker);
}

#[test]
fn candidate_local_stale_route_cannot_launch_replacement_command() {
    let _trace = gate_plan_case("candidate_local_stale_route_cannot_launch_replacement_command");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let route = fixture.write_route();
    let marker = fixture.replace_format_command();
    assert_ne!(
        git(&fixture.checkout(), &["rev-parse", "HEAD"]).trim(),
        route["headRevision"].as_str().unwrap()
    );
    fixture.assert_rejected_before_launch("manifestDigest", &marker);
}

#[cfg(unix)]
#[test]
fn candidate_preflight_executes_with_fractional_timeout() {
    let _trace = gate_plan_case("candidate_preflight_executes_with_fractional_timeout");
    let command = Some(FormatterFixture::Wait {
        millis: 400,
        exit: 0,
    });
    let timed_out = isolated_candidate_batch(command, "0.1", true);
    assert_eq!(
        timed_out["launchedGateIds"],
        serde_json::json!(["workspace_format"])
    );
    assert_eq!(
        timed_out["gates"],
        serde_json::json!([
            {"id":"workspace_format","result":"failed","tail":["timed out after 0.1s"]},
            {"id":"release_action_runtime","result":"skipped","because":["workspace_format"]},
        ])
    );

    let passed = isolated_candidate_batch(command, "2.5", false);
    assert_eq!(
        passed["launchedGateIds"],
        serde_json::json!(["workspace_format"])
    );
    assert_eq!(
        passed["gates"],
        serde_json::json!([{"id":"workspace_format","result":"passed"}])
    );
}

#[cfg(unix)]
#[test]
fn candidate_preflight_rejects_invalid_timeouts_without_writing_report() {
    let _trace =
        gate_plan_case("candidate_preflight_rejects_invalid_timeouts_without_writing_report");
    let fixture = candidate_format_fixture("pub fn healthy() {}\n", true);
    for timeout in ["0", "-0.1", "900.1", "NaN", "inf"] {
        let output = gate_plan_step("invalid_timeout_cli", || {
            candidate_preflight_command(fixture.path(), timeout, "v9.9.9")
                .output()
                .expect("run the Rust candidate preflight")
        });
        assert_eq!(output.status.code(), Some(2), "{timeout}: {output:?}");
        assert!(!fixture.path().join("report.json").exists());
    }
}

#[test]
fn candidate_preflight_help_describes_timeout_scope() {
    let _trace = gate_plan_case("candidate_preflight_help_describes_timeout_scope");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__candidate-preflight", "--help"])
        .output()
        .expect("show candidate preflight help");
    assert!(output.status.success(), "{output:?}");
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("--gate-timeout-seconds"));
    assert!(help.contains("[default: 600]"));
    assert!(help.contains("fractional values for local batches only"));
}

#[cfg(unix)]
#[test]
fn candidate_preflight_requires_whole_seconds_for_explicit_runtime_or_archive() {
    let _trace = gate_plan_case(
        "candidate_preflight_requires_whole_seconds_for_explicit_runtime_or_archive",
    );
    let fixture = candidate_format_fixture("pub fn healthy() {}\n", true);
    for option in ["--gate-bin", "--gate-plan-bin", "--archive"] {
        let output = candidate_preflight_command(fixture.path(), "0.1", "v9.9.9")
            .args([option, "unused"])
            .output()
            .expect("run the Rust candidate preflight");
        assert_eq!(output.status.code(), Some(1), "{option}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("requires a whole number of seconds"),
            "{option}: {output:?}"
        );
        assert!(!fixture.path().join("report.json").exists());
    }
}

#[cfg(unix)]
#[test]
#[ignore = "requires an explicitly supplied local build of cockpit-runtime-shadow-policy"]
fn candidate_shadow_checks_fixed_binary_and_rejects_wrong_digest() {
    let _trace = gate_plan_case("candidate_shadow_checks_fixed_binary_and_rejects_wrong_digest");
    let binary = std::path::PathBuf::from(std::env::var_os("COCKPIT_TEST_SHADOW_POLICY").unwrap());
    let digest = cockpit_release::manifest::sha256_file(&binary).unwrap();
    let fixture = candidate_gate_fixture("pub fn healthy() {}\n", false, true);
    let root = fixture.path();
    let invoke = |binary: &Path, digest: &str| {
        candidate_preflight_command(root, "15", "v9.9.9")
            .arg("--runtime-shadow-policy-bin")
            .arg(binary)
            .args(["--runtime-shadow-policy-sha256", digest])
            .output()
            .unwrap()
    };
    let direct = Command::new(&binary)
        .arg(root.join("checkout"))
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(direct.status.success(), "{direct:?}");
    assert_eq!(direct.stdout, b"Runtime shadow harness policy passed\n");

    let good = invoke(&binary, &digest);
    assert_eq!(good.status.code(), Some(1), "{good:?}");
    let report_path = root.join("report.json");
    let report: Value = serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
    assert_eq!(
        report["launchedGateIds"],
        serde_json::json!(["ci_runtime_shadow_regression"])
    );
    assert_eq!(
        report["gates"],
        serde_json::json!([{"id":"ci_runtime_shadow_regression","result":"passed"}])
    );
    let route: Value = serde_json::from_slice(&fs::read(root.join("route.json")).unwrap()).unwrap();
    assert_eq!(report["route"]["receiptDigest"], route["receiptDigest"]);
    assert_eq!(report["notRun"][0]["id"], "contract_aware_gate");

    let alias = root.join("cockpit-runtime-shadow-policy");
    std::os::unix::fs::symlink(&binary, &alias).unwrap();
    for (path, digest, diagnostic) in [
        (
            binary.as_path(),
            "0".repeat(64),
            "runtime shadow policy binary SHA-256 does not match the trusted build",
        ),
        (
            alias.as_path(),
            digest,
            "runtime shadow policy binary must be a regular file",
        ),
    ] {
        fs::remove_file(&report_path).unwrap();
        let rejected = invoke(path, &digest);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        let report: Value = serde_json::from_slice(&fs::read(&report_path).unwrap()).unwrap();
        assert_eq!(report["launchedGateIds"], serde_json::json!([]));
        assert_eq!(report["gates"][0]["result"], "failed");
        assert_eq!(report["gates"][0]["tail"][0], diagnostic);
        assert_eq!(report["gates"].as_array().unwrap().len(), 1);
        assert_eq!(report["gates"][0]["id"], "ci_runtime_shadow_regression");
        assert_eq!(report["verdict"], "fail");
        assert_eq!(report["route"]["receiptDigest"], route["receiptDigest"]);
    }
    let no_shadow = candidate_format_fixture("pub fn healthy() {}\n", false);
    let output = candidate_preflight_command(no_shadow.path(), "15", "v9.9.9")
        .arg("--runtime-shadow-policy-bin")
        .arg(&binary)
        .args(["--runtime-shadow-policy-sha256", &"0".repeat(64)])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report_path = no_shadow.path().join("report.json");
    let bytes = fs::read(report_path).unwrap_or_else(|error| panic!("{error}: {output:?}"));
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        report["launchedGateIds"],
        serde_json::json!(["workspace_format"])
    );
    assert_eq!(
        report["gates"],
        serde_json::json!([{"id":"workspace_format","result":"passed"}])
    );
}

#[cfg(unix)]
enum ContractGateFixture {
    Report { json: String, blocked: bool },
    ChangeCheckout,
}

#[cfg(unix)]
fn isolated_contract_gate(
    fixture: &CandidateIdentityFixture,
    scenario: ContractGateFixture,
) -> std::path::PathBuf {
    let body = match scenario {
        ContractGateFixture::Report { json, blocked } => format!(
            "std::fs::write(&args[12], {:?}).unwrap(); std::process::exit({});",
            format!("{json}\n"),
            i32::from(blocked),
        ),
        ContractGateFixture::ChangeCheckout => r#"
            use std::io::Write;
            std::fs::OpenOptions::new().append(true)
                .open(std::path::Path::new(&args[2]).join("src/lib.rs"))
                .unwrap().write_all(b"changed\n").unwrap();
        "#
        .to_owned(),
    };
    native_fixture::compile(
        fixture.directory.path(),
        "synthetic-gate",
        &format!(
            r#"fn main() {{
            let args = std::env::args_os().skip(1).collect::<Vec<_>>();
            assert_eq!(args.len(), 13);
            assert_eq!(args[0], "gate");
            assert!(!args[12].is_empty());
            {body}
        }}"#
        ),
    )
}

#[cfg(unix)]
fn isolated_contract_response(
    fixture: &CandidateIdentityFixture,
    blocked: bool,
    blind: bool,
) -> std::path::PathBuf {
    let checkout = fixture.checkout();
    let paths: Vec<_> = if blind {
        Vec::new()
    } else {
        git(&checkout, &["diff", "--name-only", "HEAD~2", "HEAD"])
            .lines()
            .filter(|path| !path.starts_with(".ai/"))
            .map(str::to_owned)
            .collect()
    };
    let report = serde_json::json!({
        "state": if blocked {"blocked"} else {"ready"},
        "blockers": if blocked { vec!["scope_exceeded"] } else { Vec::new() },
        "unknowns": [],
        "changedPaths": paths,
    });
    isolated_contract_gate(
        fixture,
        ContractGateFixture::Report {
            json: report.to_string(),
            blocked,
        },
    )
}

#[cfg(unix)]
fn invoke_isolated_contract(
    fixture: &CandidateIdentityFixture,
    gate: Option<&Path>,
    status: i32,
) -> (std::process::Output, Option<Value>) {
    let root = fixture.directory.path();
    let report_path = root.join("report.json");
    if report_path.exists() {
        fs::remove_file(&report_path).unwrap();
    }
    let route = fixture.write_route();
    let mut command = candidate_preflight_command(root, "120", "v9.9.9");
    let explicit_pr_base = git(&fixture.checkout(), &["rev-parse", "HEAD~2"]);
    command.args(["--pr-base", explicit_pr_base.trim()]);
    if let Some(path) = gate {
        command.arg("--gate-bin").arg(path);
    }
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    let report: Option<Value> = fs::read(report_path)
        .ok()
        .map(|bytes| serde_json::from_slice(&bytes).unwrap());
    if let Some(report) = &report {
        assert_eq!(report["route"]["receiptDigest"], route["receiptDigest"]);
        assert_eq!(report["verdict"], if status == 0 { "pass" } else { "fail" });
    }
    (output, report)
}

#[cfg(unix)]
#[test]
fn candidate_contract_records_both_synthetic_stage_results() {
    let _trace = gate_plan_case("candidate_contract_records_both_synthetic_stage_results");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let blocked = isolated_contract_response(&fixture, true, false);
    let report = invoke_isolated_contract(&fixture, Some(&blocked), 1)
        .1
        .unwrap();
    for stage in ["pr", "release"] {
        assert_eq!(
            report["contractGates"][stage]["blockers"],
            serde_json::json!(["scope_exceeded"]),
            "{stage}-stage report: {report}"
        );
        candidate_problem(&report, &format!("({stage} stage)"));
    }
    let ready = isolated_contract_response(&fixture, false, false);
    let report = invoke_isolated_contract(&fixture, Some(&ready), 0)
        .1
        .unwrap();
    for stage in ["pr", "release"] {
        assert_eq!(report["contractGates"][stage]["exitCode"], 0);
    }
    assert!(
        !report["notRun"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gate| gate["id"] == "contract_aware_gate")
    );
}

#[cfg(unix)]
#[test]
fn candidate_contract_checkout_mutation_stops_batch() {
    let _trace = gate_plan_case("candidate_contract_checkout_mutation_stops_batch");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let gate = isolated_contract_gate(&fixture, ContractGateFixture::ChangeCheckout);
    let (output, report) = invoke_isolated_contract(&fixture, Some(&gate), 1);
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        err.contains("candidate execution binding changed after Contract checks"),
        "{err}"
    );
    assert!(err.contains("clean committed checkout"), "{err}");
    assert!(report.is_none());
}

#[cfg(unix)]
#[test]
fn candidate_contract_rejects_synthetic_gate_with_wrong_paths() {
    let _trace = gate_plan_case("candidate_contract_rejects_synthetic_gate_with_wrong_paths");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let gate = isolated_contract_response(&fixture, false, true);
    let report = invoke_isolated_contract(&fixture, Some(&gate), 1)
        .1
        .unwrap();
    candidate_problem(&report, "different changed paths");
}

#[cfg(unix)]
#[test]
fn candidate_contract_missing_runtime_has_no_coverage_claim() {
    let _trace = gate_plan_case("candidate_contract_missing_runtime_has_no_coverage_claim");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let report = invoke_isolated_contract(&fixture, None, 0).1.unwrap();
    assert!(
        report["notRun"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gate| gate["id"] == "contract_aware_gate")
    );
    assert!(report.get("contractGates").is_none());
}

#[cfg(unix)]
#[test]
fn candidate_contract_requires_active_record_and_nonprovisional_context() {
    let _trace =
        gate_plan_case("candidate_contract_requires_active_record_and_nonprovisional_context");
    let fixture = CandidateIdentityFixture::new("9.9.9");
    let path = fixture
        .checkout()
        .join(".ai/work-items/active/WI-CANDIDATE-FIXTURE.contract.json");
    let mut contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    fs::remove_file(&path).unwrap();
    fixture.commit("remove synthetic Contract");
    candidate_problem(
        &invoke_isolated_contract(&fixture, None, 1).1.unwrap(),
        "active Contract",
    );
    contract["resourceContext"]["pullRequest"] = serde_json::json!("pending:review");
    fs::write(path, serde_json::to_vec(&contract).unwrap()).unwrap();
    fixture.commit("add provisional synthetic resource");
    candidate_problem(
        &invoke_isolated_contract(&fixture, None, 1).1.unwrap(),
        "resourceContext",
    );
}

#[test]
fn quality_route_docs_preserve_boundary_facts() {
    let _trace = gate_plan_case("quality_route_docs_preserve_boundary_facts");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let shared = [
        "SHA-256",
        "verify --command git --args version",
        "deferred_until_synchronized_main",
    ];
    let release = ["Makefile", ".gitattributes", "staged_adopter_acceptance"];
    let missing_fact = |text: &str, facts: &[&'static str]| {
        facts.iter().copied().find(|fact| !text.contains(fact))
    };
    for (document, policies, extra_facts) in [
        (
            "docs/reference/ci-runtime-shadow",
            [
                [
                    "",
                    "when it cannot establish the impact",
                    "every registered check afresh",
                ],
                [
                    ".zh-CN",
                    "无法确定影响时会扩大检查范围",
                    "不复用开发 CI 的结果",
                ],
                [
                    ".ja",
                    "影響範囲を確定できない場合",
                    "全チェックを改めて実行",
                ],
            ],
            &[][..],
        ),
        (
            "docs/release/maintainer-publication",
            [
                [
                    "",
                    "affected by the actual candidate diff",
                    "does not reuse CI results",
                ],
                [".zh-CN", "按候选的真实差异运行受影响检查", "不复用 CI 结果"],
                [
                    ".ja",
                    "候補の実差分から影響を受ける検査",
                    "CI 結果を再利用しません",
                ],
            ],
            release.as_slice(),
        ),
    ] {
        for [suffix, impact_fact, release_fact] in policies {
            let facts = shared
                .into_iter()
                .chain([impact_fact, release_fact])
                .chain(extra_facts.iter().copied())
                .collect::<Vec<_>>();
            let relative = format!("{document}{suffix}.md");
            let text = fs::read_to_string(root.join(&relative))
                .unwrap_or_else(|error| panic!("read {relative}: {error}"));
            if let Some(fact) = missing_fact(&text, &facts) {
                panic!("{relative} is missing quality-route boundary fact: {fact}");
            }
            for fact in &facts {
                let incomplete = text.replace(fact, "");
                assert_eq!(
                    missing_fact(&incomplete, &facts),
                    Some(*fact),
                    "{relative} did not detect a missing {fact}"
                );
            }
        }
    }
}

#[test]
fn registered_quality_route_regression() {
    let _trace = gate_plan_case("registered_quality_route_regression");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    quality_route_docs_preserve_boundary_facts();
    quality_route_compat::run(&root);
}

#[test]
fn shared_ci_receipt_requires_passing_policy_on_exact_tested_pr_merge() {
    let _trace =
        gate_plan_case("shared_ci_receipt_requires_passing_policy_on_exact_tested_pr_merge");
    let fixture = candidate_format_fixture("pub fn healthy() {}\n", false);
    let checkout = fixture.path().join("checkout");
    let base = git(&checkout, &["rev-parse", "HEAD^"]).trim().to_owned();
    for rel in [
        "crates/cockpit-cli/Cargo.toml",
        "crates/cockpit-verification/Cargo.toml",
    ] {
        let file = checkout.join(rel);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
    git(&checkout, &["add", "crates"]);
    git(&checkout, &["commit", "-qm", "synthetic PR head"]);
    let head = git(&checkout, &["rev-parse", "HEAD"]).trim().to_owned();
    let target = checkout.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(
        target.join("quality-selection.json"),
        br#"{"contractPath":null}"#,
    )
    .unwrap();
    let receipt = target.join("quality-route.json");
    let output = fixture.path().join("github-output");
    let merged = |tree: &str| {
        git(
            &checkout,
            &[
                "commit-tree",
                tree,
                "-p",
                &base,
                "-p",
                &head,
                "-m",
                "tested merge",
            ],
        )
        .trim()
        .to_owned()
    };
    let tree = git(&checkout, &["rev-parse", "HEAD^{tree}"]);
    let positive = merged(tree.trim());
    let run = |tested: &str, expected_base: &str, expected_head: &str| {
        fs::write(&output, "").unwrap();
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .arg("__ci-quality-route")
            .env("GITHUB_WORKSPACE", &checkout)
            .env("GITHUB_EVENT_NAME", "pull_request")
            .env("GITHUB_SHA", tested)
            .env("ROUTE_BASE_REVISION", expected_base)
            .env("ROUTE_HEAD_REVISION", expected_head)
            .env("GITHUB_OUTPUT", &output)
            .output()
            .unwrap()
    };
    git(&checkout, &["checkout", "--detach", &positive]);
    let success = run(&positive, &base, &head);
    assert!(success.status.success(), "{success:?}");
    assert!(
        String::from_utf8_lossy(&success.stdout)
            .contains("CI shared committed source policy passed")
    );
    assert!(receipt.is_file());
    assert!(
        fs::read_to_string(&output)
            .unwrap()
            .starts_with("route_receipt_digest=")
    );
    fs::remove_file(&receipt).unwrap();
    for (bound_tested, bound_base, bound_head) in [(&head, &base, &head), (&positive, &head, &base)]
    {
        let rejected = run(bound_tested, bound_base, bound_head);
        assert!(!rejected.status.success(), "{rejected:?}");
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("source policy"));
        assert!(!receipt.exists());
        assert!(fs::read_to_string(&output).unwrap().is_empty());
    }
    fs::write(
        checkout.join("src/lib.rs"),
        r#"pub fn inert() { let _ = std::process::Command::new("sh").status(); }"#,
    )
    .unwrap();
    git(&checkout, &["add", "src/lib.rs"]);
    let tainted_tree = git(&checkout, &["write-tree"]);
    let tainted = merged(tainted_tree.trim());
    git(&checkout, &["checkout", "--detach", "--force", &tainted]);
    let rejected = run(&tainted, &base, &head);
    assert!(!rejected.status.success(), "{rejected:?}");
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        diagnostic.contains("first-party interpreter launch detected"),
        "{rejected:?}"
    );
    assert!(!receipt.exists());
    assert!(fs::read_to_string(&output).unwrap().is_empty());
}

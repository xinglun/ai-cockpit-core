use std::{fs, path::Path, process::Command};

const CONFIG_INVENTORY: &str = "tests/ci/configuration-reference-inventory.json";
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const PROTOCOL: &str = "crates/cockpit-protocol/src/resource_finalization.rs";
const OUTCOME: &str = "crates/cockpit-repository/src/outcome_render.rs";
const STATUS: &str = "crates/cockpit-repository/src/status_projection.rs";
const PRESENTATION: &str = "crates/cockpit-repository/src/outcome_render/presentation.rs";

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
}

fn copy(root: &Path, relative: &str) {
    let target = root.join(relative);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::copy(self::root().join(relative), target).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let fixture = tempfile::tempdir().unwrap();
    for path in [
        MANIFEST,
        PROTOCOL,
        OUTCOME,
        STATUS,
        PRESENTATION,
        "crates/cockpit-protocol/src/work_item_contract.rs",
        "crates/cockpit-repository/src/material_review.rs",
        "crates/cockpit-repository/src/material_source_inventory.rs",
    ] {
        copy(fixture.path(), path);
    }
    copy(fixture.path(), CONFIG_INVENTORY);
    copy(fixture.path(), "tests/ci/release-platform-profile.json");
    copy(fixture.path(), "rust-toolchain.toml");
    copy(
        fixture.path(),
        "crates/cockpit-verification/src/workflow_structure/test_git_environment.rs",
    );
    copy(fixture.path(), "tests/ci/workflow-execution-inventory.json");
    copy(
        fixture.path(),
        ".github/actions/dependency-audit/action.yml",
    );
    copy(fixture.path(), ".github/actions/hci-formal/action.yml");
    copy(
        fixture.path(),
        "crates/cockpit-verification/src/action_runtime_policy.rs",
    );
    let inventory: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root().join(CONFIG_INVENTORY)).unwrap()).unwrap();
    for entry in inventory.as_array().unwrap() {
        copy(fixture.path(), entry["path"].as_str().unwrap());
    }
    fixture
}

fn run(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-projection-boundary"))
        .arg("ssot")
        .arg(root)
        .output()
        .unwrap()
}

fn passes(root: &Path) {
    let output = run(root);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn rejects(root: &Path, diagnostic: &str) {
    let output = run(root);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(diagnostic), "{stderr}");
}

#[test]
fn actual_production_snapshot_passes() {
    passes(root());
}

#[test]
fn projection_rejects_reintroduced_competing_wire_conversion() {
    let fixture = fixture();
    let path = fixture.path().join(OUTCOME);
    let original = fs::read_to_string(&path).unwrap();
    let before = "FinalizationErrorCode::from_wire(raw).unwrap_or(FinalizationErrorCode::Unknown)";
    let after = r#"match raw {
        "contract_missing" => FinalizationErrorCode::ContractMissing,
        _ => FinalizationErrorCode::Unknown,
    }"#;
    assert_eq!(original.matches(before).count(), 1);
    fs::write(path, original.replace(before, after)).unwrap();
    rejects(
        fixture.path(),
        "competing FinalizationErrorCode wire mapping",
    );
}

#[test]
fn status_rejects_reintroduced_raw_historical_reason() {
    let fixture = fixture();
    let path = fixture.path().join(STATUS);
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        path,
        format!(
            "{original}\nconst DUPLICATE: &str = r#\"historical_archive_authority_unavailable\"#;\n"
        ),
    )
    .unwrap();
    rejects(
        fixture.path(),
        "competing FinalizationErrorCode historical reason",
    );
}

#[test]
fn each_known_archive_input_must_select_its_gate() {
    let fixture = fixture();
    let path = fixture.path().join(MANIFEST);
    let original = fs::read_to_string(&path).unwrap();
    for (id, removed) in [
        (
            "ci_hci_ordinary_archive_manifest_origin",
            "crates/cockpit-protocol/src/work_item_contract.rs",
        ),
        (
            "ci_hci_protected_archive_historical_authority",
            "crates/cockpit-protocol/src/work_item_contract.rs",
        ),
        (
            "ci_hci_historical_material_finalization_advisory",
            "crates/cockpit-repository/src/material_review.rs",
        ),
        (
            "ci_hci_historical_material_finalization_advisory",
            "crates/cockpit-repository/src/material_source_inventory.rs",
        ),
    ] {
        let mut manifest: serde_json::Value = serde_json::from_str(&original).unwrap();
        let gate = manifest["gates"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|gate| gate["id"] == id)
            .unwrap();
        let inputs = gate["impactInputs"].as_array_mut().unwrap();
        let before = inputs.len();
        inputs.retain(|input| input != removed);
        assert_eq!(inputs.len() + 1, before);
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        rejects(fixture.path(), &format!("{id} does not cover {removed}"));
    }
}

fn copy_tree(fixture: &Path, directory: &Path) {
    for entry in fs::read_dir(root().join(directory)).unwrap() {
        let entry = entry.unwrap();
        let relative = directory.join(entry.file_name());
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            if entry.file_name() != "target" {
                copy_tree(fixture, &relative);
            }
        } else if kind.is_file() {
            copy(fixture, relative.to_str().unwrap());
        }
    }
}

#[test]
fn dependency_boundary_rejects_concrete_io_added_to_existing_protocol_rules() {
    let fixture = tempfile::tempdir().unwrap();
    for file in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"] {
        copy(fixture.path(), file);
    }
    copy_tree(fixture.path(), Path::new("crates"));
    copy_tree(fixture.path(), Path::new("tests/ci"));
    let rules = fixture
        .path()
        .join("crates/cockpit-protocol/src/superseded_review");
    fs::create_dir_all(&rules).unwrap();
    fs::write(
        rules.join("competing_adapter.rs"),
        "fn competing_adapter() { let _ = std::fs::read(\"receipt\"); }\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_cockpit-projection-boundary"))
        .arg("dependencies")
        .arg(fixture.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.lines().any(|line| {
            line.strip_suffix(
                ": production pure business -> std::fs::read: dependency is outside the permitted module boundary",
            )
            .is_some_and(|path| {
                Path::new(&path.replace('\\', "/")).ends_with(
                    "crates/cockpit-protocol/src/superseded_review/competing_adapter.rs",
                )
            })
        }),
        "{stderr}"
    );
}

#[test]
fn platform_ssot_rejects_unregistered_runner_definition() {
    let fixture = fixture();
    copy(fixture.path(), ".github/workflows/release.yml");
    let path = fixture
        .path()
        .join("crates/cockpit-cli/src/competing_runner.rs");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "const RUNNER: &str = \"macos-15\";\n").unwrap();
    rejects(fixture.path(), "competing runner configuration");
}

#[test]
fn configuration_ssot_rejects_new_use_in_existing_source() {
    let fixture = fixture();
    let path = fixture.path().join(".github/workflows/release.yml");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{original}\n    runs-on: macos-26\n")).unwrap();
    rejects(fixture.path(), "competing runner configuration");
}

#[test]
fn configuration_ssot_rejects_non_runner_configuration_drift() {
    for (from, to, family) in [
        ("toolchain: 1.100.1", "toolchain: 1.100.2", "toolchain"),
        ("timeout-minutes: 75", "timeout-minutes: 76", "time budget"),
        (
            "WORKSPACE_TEST_WORKERS: '3'",
            "WORKSPACE_TEST_WORKERS: '4'",
            "execution resources",
        ),
        (
            "release-native-preflight-",
            "release-native-preflight-stale-",
            "artifact and evidence binding",
        ),
        (
            "core.autocrlf false",
            "core.autocrlf true",
            "Git and temporary environment",
        ),
    ] {
        let fixture = fixture();
        let path = fixture.path().join(".github/workflows/release.yml");
        let original = fs::read_to_string(&path).unwrap();
        assert!(original.contains(from), "{from}");
        fs::write(path, original.replacen(from, to, 1)).unwrap();
        rejects(fixture.path(), &format!("competing {family}"));
    }
}

fn mode(root: &Path, value: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-projection-boundary"))
        .arg(value)
        .arg(root)
        .output()
        .unwrap()
}

#[test]
fn rewriting_inventory_cannot_admit_a_drifted_generated_workflow() {
    let fixture = fixture();
    let path = fixture.path().join(".github/workflows/release.yml");
    let original = fs::read_to_string(&path).unwrap();
    fs::write(
        path,
        original.replacen("toolchain: 1.100.1", "toolchain: 1.100.2", 1),
    )
    .unwrap();
    let snapshot = mode(fixture.path(), "ssot-inventory");
    assert!(snapshot.status.success());
    fs::write(fixture.path().join(CONFIG_INVENTORY), snapshot.stdout).unwrap();
    rejects(fixture.path(), "common configuration projection is stale");
}

#[test]
fn single_runner_profile_edit_projects_all_arm_workflows_without_touching_intel_or_history() {
    let fixture = fixture();
    let profile = fixture
        .path()
        .join("tests/ci/release-platform-profile.json");
    let original = fs::read_to_string(&profile).unwrap();
    let mut data: serde_json::Value = serde_json::from_str(&original).unwrap();
    let historical = data["historicalRunnerImages"].clone();
    let intel = data["current"]
        .as_array()
        .unwrap()
        .iter()
        .find(|platform| platform["target"] == "x86_64-apple-darwin")
        .unwrap()["runnerImage"]
        .as_str()
        .unwrap()
        .to_owned();
    let current = data["current"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|platform| platform["target"] == "aarch64-apple-darwin")
        .unwrap();
    let previous = current["runnerImage"].as_str().unwrap().to_owned();
    let replacement = if previous == "macos-26" {
        "macos-15"
    } else {
        "macos-26"
    };
    current["runnerImage"] = serde_json::json!(replacement);
    fs::write(&profile, serde_json::to_vec_pretty(&data).unwrap()).unwrap();
    let result = mode(fixture.path(), "ssot-sync-workflows");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let release = fs::read_to_string(fixture.path().join(".github/workflows/release.yml")).unwrap();
    assert_eq!(
        release.matches(&format!("- os: {replacement}\n")).count(),
        3
    );
    assert_eq!(release.matches(&format!("- os: {intel}\n")).count(), 3);
    assert!(!release.contains(&format!("- os: {previous}\n")));
    for relative in [
        ".github/workflows/ci.yml",
        ".github/workflows/verification-native-components.yml",
    ] {
        let projected = fs::read_to_string(fixture.path().join(relative)).unwrap();
        assert!(projected.contains(replacement));
    }
    let updated: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(profile).unwrap()).unwrap();
    assert_eq!(updated["historicalRunnerImages"], historical);
    passes(fixture.path());
}

#[test]
fn rewriting_inventory_cannot_admit_competing_production_runner_definition() {
    let fixture = fixture();
    let path = fixture
        .path()
        .join("crates/cockpit-cli/src/competing_runner.rs");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "const RUNNER: &str = \"macos-26\";\n").unwrap();
    let snapshot = mode(fixture.path(), "ssot-inventory");
    assert!(snapshot.status.success());
    fs::write(fixture.path().join(CONFIG_INVENTORY), snapshot.stdout).unwrap();
    rejects(fixture.path(), "competing runner configuration");
}

use std::{fs, path::Path, process::Command};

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
            copy_tree(fixture, &relative);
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
    let rules = fixture
        .path()
        .join("crates/cockpit-protocol/src/superseded_review.rs");
    let original = fs::read_to_string(&rules).unwrap();
    fs::write(
        rules,
        format!("{original}\nfn competing_adapter() {{ let _ = std::fs::read(\"receipt\"); }}\n"),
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
        stderr.contains(
            "closeout_rules -> std::fs::read: dependency is outside the permitted module boundary"
        ),
        "{stderr}"
    );
}

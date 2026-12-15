use super::{git, repository};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const WORKFLOW: &str = ".github/workflows/ci.yml";

fn head(root: &std::path::Path) -> String {
    let result = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout).unwrap().trim().into()
}

#[test]
fn real_candidate_preflight_reports_all_selected_ids_without_executing_extra_gates() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    repository(&root);
    for (path, bytes) in [
        (
            MANIFEST,
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        ),
        (
            WORKFLOW,
            include_bytes!("../../../../.github/workflows/ci.yml").as_slice(),
        ),
        (
            ".github/workflows/release.yml",
            include_bytes!("../../../../.github/workflows/release.yml").as_slice(),
        ),
        (
            ".github/workflows/workflow-observation.yml",
            include_bytes!("../../../../.github/workflows/workflow-observation.yml").as_slice(),
        ),
        (
            ".github/actions/dependency-audit/action.yml",
            include_bytes!("../../../../.github/actions/dependency-audit/action.yml").as_slice(),
        ),
        (
            ".github/actions/hci-formal/action.yml",
            include_bytes!("../../../../.github/actions/hci-formal/action.yml").as_slice(),
        ),
        (
            cockpit_verification::workflow_structure::EXECUTION_INVENTORY_PATH,
            include_bytes!("../../../../tests/ci/workflow-execution-inventory.json").as_slice(),
        ),
        ("crates/cockpit-cli/Cargo.toml", b"".as_slice()),
        ("crates/cockpit-verification/Cargo.toml", b"".as_slice()),
    ] {
        let target = root.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }
    git(&root, &["add", "."]);
    git(
        &root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "baseline inputs",
        ],
    );
    let base = head(&root);
    let prior = fs::read_to_string(root.join(WORKFLOW)).unwrap();
    let changed = prior.replacen("name: ai-cockpit quality", "name: Changed fixture", 1);
    assert_ne!(prior, changed);
    fs::write(root.join(WORKFLOW), changed).unwrap();
    git(&root, &["add", WORKFLOW]);
    git(
        &root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "workflow change",
        ],
    );
    let candidate = head(&root);
    let actual = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .current_dir(&root)
        .arg("__source-repository-prechecks")
        .arg("--repo")
        .arg(&root)
        .args(["--candidate-base", &base, "--expected-head", &candidate])
        .arg("--candidate-cargo")
        .arg(root.join("intentional-missing-cargo"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(actual.stdout).unwrap();
    let stderr = String::from_utf8(actual.stderr).unwrap();
    assert!(!actual.status.success(), "{stdout}");
    assert!(stderr.contains("resolve selected host Cargo"), "{stderr}");
    assert!(!stdout.contains("candidate gate passed:"), "{stdout}");
    let raw = stdout
        .lines()
        .find_map(|line| line.strip_prefix("candidate pre-CI selected evidence: "))
        .expect("no actual candidate evidence projection");
    let report: Value = serde_json::from_str(raw).unwrap();
    assert_eq!(report["baseRevision"], base);
    assert_eq!(report["headRevision"], candidate);
    let behavior = report["requiredBehaviorEvidence"]
        .as_array()
        .expect("candidate preflight must disclose affected executable regressions");
    assert!(
        behavior.iter().any(|row| {
            row["checkId"] == "ci_native_task_parity"
                && row["testTarget"] == "contract_amendment_processes"
                && row["matchedInputs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v == WORKFLOW)
                && row["state"] == "pending_execution"
        }),
        "{behavior:?}"
    );
    assert_eq!(report["behaviorEvidenceState"], "pending");

    let expected: Value = serde_json::from_slice(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let expected = expected["gates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|gate| gate["id"].as_str().unwrap())
        .collect::<BTreeSet<_>>();
    let pending = report["pendingGateIds"].as_array().unwrap();
    let actual = pending
        .iter()
        .map(|gate| gate.as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual, expected);
    assert_eq!(pending.len(), expected.len());
    assert!(actual.contains("conformance_cross_wi_coordination_processes"));
    assert!(
        report["locallyVerifiedGateIds"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn unregistered_behavior_input_blocks_real_candidate_handoff_before_running_cargo() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    repository(&root);
    for (path, bytes) in [
        (
            MANIFEST,
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        ),
        (WORKFLOW, b"name: Fixture\n".as_slice()),
        ("crates/cockpit-cli/Cargo.toml", b"".as_slice()),
        ("crates/cockpit-verification/Cargo.toml", b"".as_slice()),
    ] {
        let target = root.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }
    git(&root, &["add", "."]);
    git(
        &root,
        &["-c", "commit.gpgsign=false", "commit", "-qm", "baseline"],
    );
    let base = head(&root);
    fs::write(root.join("Makefile"), "check:\n\tprintf test\n").unwrap();
    git(&root, &["add", "Makefile"]);
    git(
        &root,
        &["-c", "commit.gpgsign=false", "commit", "-qm", "new entry"],
    );
    let candidate = head(&root);
    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .current_dir(&root)
        .arg("__source-repository-prechecks")
        .arg("--repo")
        .arg(&root)
        .args(["--candidate-base", &base, "--expected-head", &candidate])
        .arg("--candidate-cargo")
        .arg(root.join("must-not-run"))
        .output()
        .unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(!result.status.success(), "{stdout}");
    assert!(
        stderr.contains("candidate behavior evidence pending") && stderr.contains("Makefile"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("resolve selected host Cargo") && !stdout.contains("gate passed:"),
        "{stdout} {stderr}"
    );
    let line = stdout
        .lines()
        .find_map(|line| line.strip_prefix("candidate pre-CI selected evidence: "))
        .unwrap();
    let report: Value = serde_json::from_str(line).unwrap();
    assert_eq!(report["headRevision"], candidate);
    assert_eq!(report["behaviorEvidenceState"], "pending");
    assert_eq!(
        report["unmappedBehaviorInputs"],
        serde_json::json!(["Makefile"])
    );
}

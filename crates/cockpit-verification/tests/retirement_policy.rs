use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const REGISTRY: &str = "tests/ci/retired_features.json";

fn put(root: &Path, path: &str, content: &[u8]) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn scan(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-retirement-policy"))
        .args(["--repo"])
        .arg(root)
        .output()
        .unwrap()
}

fn fixture() -> (tempfile::TempDir, Value) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    git(root, &["init", "-q"]);
    put(
        root,
        "tests/ci/repository_gate_manifest.json",
        br#"{"gates":[{"id":"check_retirement"}]}"#,
    );
    let registry = json!({
        "schemaVersion":1,
        "features":[
            {
                "id":"old-ci-tier", "replacement":"compute the current diff",
                "regressionGateIds":["check_retirement"],
                "surfaces":[{"path":".github/workflows/**","retiredText":"ROUTE_PROFILE:"}],
                "history":[{"path":".github/workflows/archive/old.yml","reason":"preserved historical sample"}]
            },
            {
                "id":"old-runner-alias", "replacement":"invoke start explicitly",
                "regressionGateIds":["check_retirement"],
                "surfaces":[{"path":"crates/**","retiredText":"old_run_alias()"}],
                "history":[]
            }
        ]
    });
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    put(
        root,
        ".github/workflows/archive/old.yml",
        b"ROUTE_PROFILE: prior",
    );
    put(root, ".github/workflows/main.yml", b"ROUTE_PROFILE: active");
    put(
        root,
        "crates/sample/src/main.rs",
        b"fn main() { old_run_alias(); }",
    );
    git(root, &["add", "."]);
    (directory, registry)
}

#[test]
fn live_retirement_registry_is_examined_by_the_production_scanner() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .canonicalize()
        .unwrap();
    let registry: Value = serde_json::from_slice(&fs::read(root.join(REGISTRY)).unwrap()).unwrap();
    let declared_features = registry["features"].as_array().unwrap().len();
    assert!(declared_features > 0);
    let examined = scan(&root);
    assert!(examined.status.success(), "{examined:?}");
    let summary: Value = serde_json::from_slice(&examined.stdout).unwrap();
    assert_eq!(summary["retiredFeatures"], declared_features);
    assert_eq!(summary["findings"], json!([]));
    assert!(summary["trackedFilesChecked"].as_u64().unwrap() > 0);
}

#[test]
fn registered_retirements_block_multiple_live_surfaces_without_flagging_history() {
    let (directory, _) = fixture();
    let root = directory.path();
    let rejected = scan(root);
    assert!(
        !rejected.status.success(),
        "registered active usages were accepted: {rejected:?}"
    );
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    for label in [
        "old-ci-tier",
        "old-runner-alias",
        ".github/workflows/main.yml:1",
        "crates/sample/src/main.rs:1",
        "compute the current diff",
    ] {
        assert!(diagnostic.contains(label), "{label}: {diagnostic}");
    }
    assert!(!diagnostic.contains(".github/workflows/archive/old.yml"));
    put(root, ".github/workflows/main.yml", b"impact: current");
    put(root, "crates/sample/src/main.rs", b"fn main() {}");
    let accepted = scan(root);
    assert!(accepted.status.success(), "{accepted:?}");
    let summary: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(summary["historyMatches"], 1);
    assert_eq!(summary["retiredFeatures"], 2);
}

#[test]
fn retirement_requires_a_registered_regression_and_covered_surfaces() {
    let (directory, mut registry) = fixture();
    let root = directory.path();
    registry["features"][0]["regressionGateIds"] = json!(["not_registered"]);
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    let rejected = scan(root);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("not_registered"));
    registry["features"][0]["regressionGateIds"] = json!(["check_retirement"]);
    registry["features"][0]["surfaces"][0]["path"] = json!("typo/missing/**");
    registry["features"][0]["history"] = json!([]);
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    let rejected = scan(root);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("matches no tracked files"));
}

#[test]
fn token_surfaces_catch_reformatting_without_matching_new_identifiers() {
    let (directory, mut registry) = fixture();
    let root = directory.path();
    registry["features"][0]["surfaces"][0]["matching"] = json!("token_sequence");
    registry["features"][1]["surfaces"][0]["matching"] = json!("token_sequence");
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    put(
        root,
        ".github/workflows/main.yml",
        b"NEW_ROUTE_PROFILE : valid\nROUTE_PROFILE : active\n",
    );
    put(
        root,
        "crates/sample/src/main.rs",
        b"fn main() { old_run_alias_new();\nold_run_alias (\n); }",
    );
    let output = scan(root);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.contains(".github/workflows/main.yml:2")
            && stderr.contains("crates/sample/src/main.rs:2"),
        "{stderr}"
    );
    assert!(
        !stderr.contains(".github/workflows/main.yml:1")
            && !stderr.contains("crates/sample/src/main.rs:1"),
        "{stderr}"
    );
}

#[test]
fn live_github_workflow_cannot_be_declared_historical() {
    let (directory, mut registry) = fixture();
    let root = directory.path();
    registry["features"][0]["history"] = json!([{
        "path":".github/workflows/main.yml","reason":"attempted live workflow exception"
    }]);
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    let output = scan(root);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("active GitHub workflow cannot be a historical exception"),
        "{output:?}"
    );
}

fn commit_fixture(root: &Path) -> String {
    git(
        root,
        &[
            "-c",
            "user.name=Retirement fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "registered retirement",
        ],
    );
    let output = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn scan_against(root: &Path, base: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-retirement-policy"))
        .arg("--repo")
        .arg(root)
        .args(["--base", base])
        .output()
        .unwrap()
}

#[test]
fn trusted_baseline_rejects_weakening_even_if_current_sources_look_clean() {
    let (directory, mut registry) = fixture();
    let root = directory.path();
    put(root, ".github/workflows/main.yml", b"impact: current");
    put(root, "crates/sample/src/main.rs", b"fn main() {}");
    git(root, &["add", "."]);
    let base = commit_fixture(root);
    let clean = scan_against(root, &base);
    assert!(clean.status.success(), "{clean:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&clean.stdout).unwrap()["baselineState"],
        "preserved"
    );

    let original = registry.clone();
    registry["features"].as_array_mut().unwrap().remove(1);
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    let result = scan_against(root, &base);
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stderr)
                .contains("removed retired feature old-runner-alias"),
        "{result:?}"
    );

    registry = original.clone();
    registry["features"][1]["surfaces"][0]["path"] = json!("crates/sample/src/main.rs");
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    let result = scan_against(root, &base);
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stderr)
                .contains("removed or narrowed retired surface"),
        "{result:?}"
    );

    registry = original;
    registry["features"][1]["history"] =
        json!([{"path":"crates/sample/src/main.rs","reason":"unreviewed exception"}]);
    put(root, REGISTRY, &serde_json::to_vec(&registry).unwrap());
    let result = scan_against(root, &base);
    assert!(
        !result.status.success()
            && String::from_utf8_lossy(&result.stderr).contains("added historical exception"),
        "{result:?}"
    );
    let unresolved = scan_against(root, &"f".repeat(40));
    assert!(
        !unresolved.status.success()
            && String::from_utf8_lossy(&unresolved.stderr).contains("retirement baseline commit"),
        "{unresolved:?}"
    );
}

#[test]
fn baseline_before_enrollment_is_distinct_from_a_preserved_registry() {
    let (directory, _) = fixture();
    let root = directory.path();
    put(root, ".github/workflows/main.yml", b"impact: current");
    put(root, "crates/sample/src/main.rs", b"fn main() {}");
    git(root, &["reset", "--", REGISTRY]);
    git(root, &["add", "--", ".github", "crates"]);
    let base = commit_fixture(root);
    let output = scan_against(root, &base);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["baselineState"],
        "initial_enrollment"
    );
    assert!(!scan_against(root, "HEAD").status.success());
}

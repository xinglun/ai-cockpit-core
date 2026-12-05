use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const ITEM: &str = "WI-640-native-close";
const REPO: &str = "synthetic-terminal";

fn put(root: &Path, path: &str, data: Value) -> Vec<u8> {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let bytes = serde_json::to_vec_pretty(&data).unwrap();
    fs::write(path, &bytes).unwrap();
    bytes
}

fn repo_with_unconfirmed_close() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let contract = format!(".ai/work-items/archive/{ITEM}.contract.json");
    let bytes = put(
        root,
        &contract,
        json!({
            "workItemId": ITEM, "repositoryId": REPO, "baseRevision": "fixture"
        }),
    );
    put(root, ".ai/project.json", json!({"repositoryId": REPO}));
    put(
        root,
        &format!(".ai/work-items/archive/{ITEM}.archive.json"),
        json!({
            "state": "archived", "workItemId": ITEM,
            "files": {"contractPath": contract, "contractDigest": Digest::sha256_bytes(&bytes)}
        }),
    );
    put(
        root,
        &format!(".ai/evidence/{ITEM}.verification.json"),
        json!({
            "workItemId": ITEM, "repositoryId": REPO, "passed": true,
            "receipt": {"workItemId": ITEM, "repositoryId": REPO, "passed": true}
        }),
    );
    put(
        root,
        &format!(".ai/decisions/{ITEM}.close.json"),
        json!({
            "workItemId": ITEM, "repositoryId": REPO, "state": "closed", "decisionState": "pending"
        }),
    );
    repo
}

fn terminal(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-promotion-evidence-input"))
        .arg(root)
        .args([ITEM, "--terminal"])
        .env("PATH", root.join("empty-path"))
        .output()
        .unwrap()
}

#[test]
fn keeps_unconfirmed_close_stopped_and_reports_the_bound_field() {
    let repo = repo_with_unconfirmed_close();
    let relative = format!(".ai/decisions/{ITEM}.close.json");
    let before = fs::read(repo.path().join(&relative)).unwrap();
    let output = terminal(repo.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["message"], "close decisionState is not confirmed");
    assert_eq!(
        report["diagnostic"],
        json!({
            "file": relative,
            "field": "decisionState",
            "expected": "confirmed",
            "actual": "pending"
        })
    );
    assert_eq!(fs::read(repo.path().join(relative)).unwrap(), before);
}

#[test]
fn checks_finalization_before_the_close_decision() {
    let repo = repo_with_unconfirmed_close();
    let relative = format!(".ai/decisions/{ITEM}.finalize.json");
    put(repo.path(), &relative, json!({}));
    let output = terminal(repo.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let report: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        report["message"],
        "no-resource legacy finalization context is incomplete"
    );
    assert!(report["diagnostic"].is_null());
}

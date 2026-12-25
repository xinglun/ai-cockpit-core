use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
fn release_branch_source_binding_rejects_identity_drift_and_preserves_legacy() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Release fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    fs::create_dir_all(root.join("tests/ci")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    let manifest = b"fixture manifest";
    fs::write(
        root.join("tests/ci/repository_gate_manifest.json"),
        manifest,
    )
    .unwrap();
    git(root, &["add", "tests"]);
    git(root, &["commit", "-qm", "anchor"]);
    let anchor = git(root, &["rev-parse", "HEAD"]);
    git(root, &["commit", "--allow-empty", "-qm", "candidate"]);
    let candidate = git(root, &["rev-parse", "HEAD"]);
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let output = root.join("output");
    let request = json!({
        "mode":"source_only_release", "tag":"v2.0.1",
        "headRevision":candidate, "sourceRevision":candidate, "baseRevision":anchor,
        "sourceReleaseEvidence":{"target":{"sourceRevision":anchor, "sourceTree":tree},
            "branchBinding":{"branch":"release/v2.0.1","candidateRevision":candidate,
            "candidateTree":tree,"workflowRevision":candidate,
            "manifestDigest":format!("sha256:{:x}",Sha256::digest(manifest)),
            "runId":123,"runAttempt":1,"actor":"fixture-owner"}}
    });
    let invoke = |request: &serde_json::Value, independent: bool| {
        fs::write(&output, "").unwrap();
        fs::write(
            root.join("target/release-input-preflight.json"),
            serde_json::to_vec(&json!({
                "planDigest":"fixture-plan", "plan":{"request":request}
            }))
            .unwrap(),
        )
        .unwrap();
        let status = Command::new(env!("CARGO_BIN_EXE_cockpit-ci-verify-release-helper"))
            .current_dir(root)
            .arg("bind-release-source")
            .env("GITHUB_WORKSPACE", root)
            .env("GITHUB_OUTPUT", &output)
            .env("RELEASE_PLAN_DIGEST", "fixture-plan")
            .env("GITHUB_SHA", &candidate)
            .env("GITHUB_WORKFLOW_SHA", &candidate)
            .env("GITHUB_REF", "refs/heads/release/v2.0.1")
            .env("GITHUB_RUN_ID", "123")
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("GITHUB_ACTOR", "fixture-owner")
            .env(
                "INPUT_SOURCE_ONLY_RELEASE_BRANCH",
                if independent { "true" } else { "false" },
            )
            .output()
            .unwrap();
        (status, fs::read_to_string(&output).unwrap())
    };
    let (status, receipt) = invoke(&request, true);
    assert!(status.status.success(), "{status:?}");
    assert!(receipt.contains(&format!("source_revision={candidate}")));
    for (field, value) in [
        ("candidateRevision", json!(anchor)),
        ("candidateTree", json!("wrong")),
        ("workflowRevision", json!(anchor)),
        ("branch", json!("release/v2.0.2")),
        ("manifestDigest", json!("wrong")),
        ("actor", json!("other")),
        ("runId", json!(124)),
        ("runAttempt", json!(2)),
    ] {
        let mut changed = request.clone();
        changed["sourceReleaseEvidence"]["branchBinding"][field] = value;
        let (status, receipt) = invoke(&changed, true);
        assert!(!status.status.success(), "{field}: {status:?}");
        assert!(receipt.is_empty(), "{field}: {receipt}");
    }
    assert!(!invoke(&request, false).0.status.success());
    let mut legacy = request.clone();
    legacy["sourceReleaseEvidence"]["target"]["sourceRevision"] = json!(candidate);
    legacy["sourceReleaseEvidence"]["baseRevision"] = json!(anchor);
    legacy["sourceReleaseEvidence"]
        .as_object_mut()
        .unwrap()
        .remove("branchBinding");
    assert!(!invoke(&legacy, false).0.status.success());
    assert!(!invoke(&legacy, true).0.status.success());
    let mut preview = legacy;
    preview["mode"] = json!("source_only_preview");
    assert!(!invoke(&preview, false).0.status.success());
}

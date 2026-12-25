use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn fixture_git(path: &Path, args: &[&str]) -> Output {
    let result = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .expect("start Git");
    assert!(result.status.success(), "{args:?}: {result:?}");
    result
}

fn fixture() -> (TempDir, String) {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path();
    let source = root.join("release-source");
    fs::create_dir(&source).expect("source directory");
    fixture_git(&source, &["init", "-q"]);
    fs::create_dir_all(source.join("src")).unwrap();
    fs::create_dir_all(source.join("tests/ci")).unwrap();
    fs::write(
        source.join("Cargo.toml"),
        "[package]\nname = \"release-source-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        source.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"release-source-fixture\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(source.join("src/lib.rs"), b"pub fn fixture() {}\n").unwrap();
    fs::write(
        source.join("tests/ci/repository_gate_manifest.json"),
        serde_json::to_vec(&json!({"gates":[{"command":["cargo","test","--locked","--offline"]}]}))
            .unwrap(),
    )
    .unwrap();
    fixture_git(&source, &["add", "."]);
    fixture_git(
        &source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "source",
        ],
    );
    let commit = String::from_utf8(fixture_git(&source, &["rev-parse", "HEAD"]).stdout)
        .expect("commit ID")
        .trim_end()
        .to_owned();
    let release = root.join("target/release");
    fs::create_dir_all(&release).expect("download directory");
    fs::write(
        root.join("target/release-quality-route.json"),
        b"{\"route\":42}\n",
    )
    .expect("fixture route");
    for name in [
        "ai-cockpit",
        "cockpit-runtime-shadow-policy",
        "cockpit-process-observer-test-runner",
    ] {
        fs::write(release.join(name), name).expect("tool bytes");
        fs::write(
            release.join(format!("{name}.sha256")),
            format!("{}\n", hex::encode(Sha256::digest(name))),
        )
        .expect("tool digest");
    }
    (fixture, commit)
}

fn stage(root: &Path, commit: &str, operation: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-ci-stage-release-source"))
        .current_dir(root)
        .env("GITHUB_WORKSPACE", root)
        .env("EXPECTED_SOURCE", commit)
        .arg(operation)
        .output()
        .expect("start release source helper")
}

#[test]
fn stages_only_the_route_before_audit_then_copies_the_verified_runtime_and_observer() {
    let (root, commit) = fixture();
    let work = root.path();
    let outcome = stage(work, &commit, "prepare");
    assert!(outcome.status.success(), "{outcome:?}");
    let source = work.join("release-source/target");
    assert_eq!(
        fs::read(source.join("release-quality-route.json")).expect("staged route"),
        b"{\"route\":42}\n"
    );
    assert!(
        !source.join("release").exists(),
        "tool staging must follow audit"
    );

    let outcome = stage(work, &commit, "stage-tools");
    assert!(outcome.status.success(), "{outcome:?}");
    assert_eq!(
        fs::read(source.join("release/ai-cockpit")).expect("staged runtime"),
        b"ai-cockpit"
    );
    assert_eq!(
        fs::read(source.join("release/cockpit-process-observer-test-runner"))
            .expect("staged observer"),
        b"cockpit-process-observer-test-runner"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [
            source.join("release/ai-cockpit"),
            work.join("target/release/cockpit-runtime-shadow-policy"),
        ] {
            assert_eq!(
                path.metadata().expect("tool file").permissions().mode() & 0o777,
                0o755,
                "{path:?}"
            );
        }
    }
}

#[test]
fn incomplete_evidence_or_wrong_checkout_stops_before_staging() {
    let (root, commit) = fixture();
    let work = root.path();
    let outcome = stage(work, &"0".repeat(40), "prepare");
    assert!(!outcome.status.success());
    assert!(String::from_utf8_lossy(&outcome.stderr).contains("selected release checkout"));
    assert!(!work.join("release-source/target").exists());

    let shadow_sidecar = work.join("target/release/cockpit-runtime-shadow-policy.sha256");
    fs::write(shadow_sidecar, format!("{}\n", "0".repeat(64))).expect("incorrect digest");
    let outcome = stage(work, &commit, "stage-tools");
    assert!(!outcome.status.success());
    assert!(String::from_utf8_lossy(&outcome.stderr).contains("SHA-256 does not match"));
    assert!(!work.join("release-source/target").exists());
}

#[test]
fn a_stale_dependency_lock_refuses_quality_route_staging_without_rewriting_the_lock() {
    let (root, commit) = fixture();
    let lock = root.path().join("release-source/Cargo.lock");
    let stale = b"version = 4\n\n[[package]]\nname = \"other-package\"\nversion = \"0.1.0\"\n";
    fs::write(&lock, stale).unwrap();
    let outcome = stage(root.path(), &commit, "prepare");
    assert!(!outcome.status.success(), "{outcome:?}");
    assert!(
        String::from_utf8_lossy(&outcome.stderr)
            .contains("locked Release Cargo dependency preparation failed"),
        "{outcome:?}"
    );
    assert_eq!(fs::read(&lock).unwrap(), stale);
    assert!(
        !root
            .path()
            .join("release-source/target/release-quality-route.json")
            .exists()
    );
}

#[cfg(unix)]
#[test]
fn seals_executable_tools_before_their_checksums_are_used() {
    use std::os::unix::fs::PermissionsExt;

    let (root, commit) = fixture();
    let release = root.path().join("target/release");
    let names = [
        "ai-cockpit",
        "cockpit-runtime-shadow-policy",
        "cockpit-process-observer-test-runner",
    ];
    for name in names {
        fs::remove_file(release.join(format!("{name}.sha256"))).unwrap();
        fs::set_permissions(release.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let outcome = stage(root.path(), &commit, "seal-tools");
    assert!(outcome.status.success(), "{outcome:?}");
    for name in names {
        let digest = fs::read_to_string(release.join(format!("{name}.sha256"))).unwrap();
        assert_eq!(digest.trim_end(), hex::encode(Sha256::digest(name)));
    }
    let outcome = stage(root.path(), &commit, "prepare");
    assert!(outcome.status.success(), "{outcome:?}");
}

#[test]
fn failure_receipt_needs_neither_candidate_checkout_nor_candidate_runtime() {
    let work = tempfile::tempdir().unwrap();
    let runner = tempfile::tempdir().unwrap();
    let emit = || {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-stage-release-source"))
            .current_dir(runner.path())
            .env("GITHUB_WORKSPACE", work.path())
            .env_remove("EXPECTED_SOURCE")
            .env_remove("EXPECTED_RELEASE_SOURCE")
            .env_remove("EXPECTED_RELEASE_PLAN_DIGEST")
            .env_remove("GITHUB_RUN_ID")
            .env_remove("GITHUB_RUN_ATTEMPT")
            .env("SOURCE_QUALITY_OUTCOME", "cancelled")
            .arg("record-source-quality-failure")
            .output()
            .unwrap()
    };
    let receipt = work
        .path()
        .join("release-source/target/release-source-quality-failure.json");
    for _ in 0..2 {
        let output = emit();
        assert!(output.status.success(), "{output:?}");
        let value: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        assert_eq!(value["schemaVersion"], 2);
        assert_eq!(value["kind"], "release_source_quality_failure");
        assert_eq!(value["state"], "failed");
        assert_eq!(value["failureCode"], "source_quality_failed");
        assert_eq!(value["dispatchOutcome"], "cancelled");
        assert_eq!(value["terminationReason"], "unconfirmed");
        assert_eq!(value["evidenceState"], "unconfirmed");
        assert!(value["progress"].is_null());
    }
    assert!(!work.path().join("target/release/ai-cockpit").exists());
    assert!(!work.path().join("release-source/.git").exists());
    assert!(!runner.path().join("release-source").exists());

    fs::write(&receipt, b"existing different evidence").unwrap();
    let output = emit();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(fs::read(receipt).unwrap(), b"existing different evidence");
}

#[test]
fn actual_recorder_preserves_a_bound_timeout_and_does_not_infer_no_start_after_cancellation() {
    for (outcome, report_state) in [("failure", "failed"), ("cancelled", "running")] {
        let (fixture, commit) = fixture();
        let workspace = fixture.path();
        let plan = format!("sha256:{}", "a".repeat(64));
        let manifest = format!("sha256:{}", "b".repeat(64));
        let route_digest = format!("sha256:{}", "c".repeat(64));
        let order = ["lint", "build", "acceptance"];
        let route = json!({
            "kind":"repository_quality_route", "stage":"release", "headRevision":commit,
            "manifestDigest":manifest, "receiptDigest":route_digest,
            "requiredGateIds":order,"executionOrder":order,
        });
        fs::write(
            workspace.join("target/release-quality-route.json"),
            serde_json::to_vec(&route).unwrap(),
        )
        .unwrap();
        assert!(stage(workspace, &commit, "prepare").status.success());
        let source = workspace.join("release-source/target");
        let first = json!({"id":"lint","state":"passed"});
        let (gates, launched) = if outcome == "failure" {
            (
                json!([first,
                    {"id":"build","state":"failed","failureCode":"gate_timeout","timedOut":true,
                     "detail":"private synthetic diagnostic"},
                    {"id":"acceptance","state":"blocked"}
                ]),
                json!(["lint", "build"]),
            )
        } else {
            (json!([first]), json!(["lint"]))
        };
        let report = json!({
            "schemaVersion":2,"state":report_state,"executionOrder":order,
            "gates":gates,"launchedGateIds":launched,"reusedGateIds":[],
            "route":{
               "manifestDigest":manifest,"receiptDigest":route_digest,
               "requiredGateIds":order,"executionOrder":order,
               "releaseDiagnosticBinding":{"sourceRevision":commit,"planDigest":plan,
                                           "runId":"12","runAttempt":"3"},
            },
        });
        fs::write(
            source.join("repository-gates.json"),
            serde_json::to_vec(&report).unwrap(),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cockpit-ci-stage-release-source"))
            .current_dir(workspace)
            .env("GITHUB_WORKSPACE", workspace)
            .env("EXPECTED_RELEASE_SOURCE", &commit)
            .env("EXPECTED_RELEASE_PLAN_DIGEST", &plan)
            .env("GITHUB_RUN_ID", "12")
            .env("GITHUB_RUN_ATTEMPT", "3")
            .env("SOURCE_QUALITY_OUTCOME", outcome)
            .arg("record-source-quality-failure")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let receipt =
            fs::read_to_string(source.join("release-source-quality-failure.json")).unwrap();
        assert!(!receipt.contains("private synthetic diagnostic"));
        let value: Value = serde_json::from_str(&receipt).unwrap();
        assert_eq!(value["evidenceState"], "bound_observation");
        assert_eq!(value["sourceRevision"], commit);
        assert_eq!(value["planDigest"], plan);
        assert_eq!(value["terminationReason"], "unconfirmed");
        let progress = &value["progress"];
        if outcome == "failure" {
            assert_eq!(value["dispatchOutcome"], "failed");
            assert_eq!(
                progress["firstObservedFailure"],
                json!({"gateId":"build","cause":"gate_timed_out","elapsedMs":null})
            );
            assert_eq!(progress["notStartedObservedGateIds"], json!(["acceptance"]));
        } else {
            assert_eq!(value["dispatchOutcome"], "cancelled");
            assert!(progress["firstObservedFailure"].is_null());
            assert_eq!(progress["notStartedObservedGateIds"], json!([]));
        }
    }
}

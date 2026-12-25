#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
use pinned_fixture_cli::pin_fixture_cli;

use std::{
    fs,
    path::Path,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[allow(dead_code)]
mod common;

#[path = "support/native_fixture.rs"]
mod native_fixture;

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

fn commit_baseline(directory: &std::path::Path, readme: &str) {
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(directory)
                .status()
                .expect("git config")
                .success()
        );
    }
    fs::write(directory.join("README.md"), readme).expect("baseline README");
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(directory)
            .status()
            .expect("git add baseline")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "fixture baseline"])
            .current_dir(directory)
            .status()
            .expect("git commit baseline")
            .success()
    );
}

fn git_head(directory: &Path) -> String {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(directory)
        .output()
        .expect("git rev-parse HEAD");
    assert!(
        output.status.success(),
        "git rev-parse HEAD failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn committed_paths_between(directory: &Path, before: &str, after: &str) -> Vec<String> {
    let output = Command::new("git")
        .args(["diff", "--name-only", "--no-renames"])
        .arg(before)
        .arg(after)
        .current_dir(directory)
        .output()
        .expect("git diff committed paths");
    assert!(
        output.status.success(),
        "git diff committed paths failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn repository_snapshot_digest(binary: &str, directory: &Path, work_item_id: &str) -> String {
    let output = Command::new(binary)
        .args(["work-item", "status", "--repo"])
        .arg(directory)
        .args(["--id", work_item_id, "--json"])
        .output()
        .expect("repository status");
    assert!(
        output.status.success(),
        "repository status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("repository status JSON");
    status["snapshotDigest"]
        .as_str()
        .expect("repository snapshot digest")
        .to_owned()
}

#[test]
fn wi_local_cleanup_cold_reads_real_reap_without_touching_another_work_item() {
    let first = tempfile::tempdir().expect("first isolated repository");
    let second = tempfile::tempdir().expect("unrelated isolated repository");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let first_id = "WI-CLEANUP-COLD-A";
    let second_id = "WI-CLEANUP-COLD-B";
    for (root, id) in [(first.path(), first_id), (second.path(), second_id)] {
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(root)
                .status()
                .expect("git init")
                .success()
        );
        #[cfg(windows)]
        assert!(
            Command::new("git")
                .args(["config", "--local", "core.autocrlf", "false"])
                .current_dir(root)
                .status()
                .expect("disable fixture line-ending conversion")
                .success()
        );
        commit_baseline(root, "WI-local cleanup fixture\n");
        if id == first_id {
            fs::create_dir_all(root.join(".ai")).expect("policy directory");
            fs::write(
                root.join(".ai/policy.json"),
                r#"{
                  "schemaVersion": 1,
                  "project": {
                    "policyId": "wi-local-cleanup-timeout-fixture",
                    "layer": "project",
                    "rules": [{
                      "operation": "modify_source",
                      "approvalMode": "no_human_approval_for_low_risk",
                      "requiredEvidence": [],
                      "verificationRequirement": {
                        "schemaVersion": 1,
                        "requiredTier": "T0",
                        "requiredAssurance": "self_declared",
                        "policyRefs": ["wi-local-cleanup-timeout-fixture"],
                        "stageRefs": ["task"],
                        "gateRefs": [],
                        "reason": "bound the supervised cleanup diagnostic",
                        "maxTimeoutSeconds": 15
                      }
                    }]
                  }
                }"#,
            )
            .expect("timeout policy");
            assert!(
                Command::new("git")
                    .args(["add", ".ai/policy.json"])
                    .current_dir(root)
                    .status()
                    .expect("stage timeout policy")
                    .success()
            );
            assert!(
                Command::new("git")
                    .args(["commit", "-qm", "timeout policy fixture"])
                    .current_dir(root)
                    .status()
                    .expect("commit timeout policy")
                    .success()
            );
        }
        let started = Command::new(binary)
            .args(["start", "--deliverable", "repository_work", "--repo"])
            .arg(root)
            .args([
                "--id",
                id,
                "--intent",
                "record only this work item's managed process",
                "--goal",
                "retain real direct-child reaping across CLI restarts",
                "--scope",
                "README.md",
                "--authority",
                "authorized",
                "--acceptance",
                "A1: direct child is reaped",
                "--required-evidence",
                "verification",
            ])
            .output()
            .expect("start Work Item");
        assert!(
            started.status.success(),
            "start {id}: {}",
            String::from_utf8_lossy(&started.stderr)
        );
    }

    let first_root = first.path();
    let first_run = |args: &[&str]| {
        Command::new(binary)
            .args(args)
            .args(["--repo"])
            .arg(first_root)
            .output()
            .expect("run first Work Item in a fresh CLI process")
    };
    for args in [
        vec![
            "preflight",
            "--contract",
            ".ai/work-items/active/WI-CLEANUP-COLD-A.contract.json",
        ],
        vec!["checkpoint", "--id", first_id],
    ] {
        let output = first_run(&args);
        assert!(
            output.status.success(),
            "args={args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test", "path": "README.md",
                    "locator": "WI-local cleanup fixture", "verification": "passed"
                }]
            }],
            "intentAlignment": {"state": "resolved", "evidence": ["README.md"]}
        }))
        .expect("controls JSON"),
    )
    .expect("write controls input");
    let controlled = first_run(&[
        "work-item",
        "controls",
        "--id",
        first_id,
        "--input",
        controls.path().to_str().expect("controls path"),
    ]);
    assert!(
        controlled.status.success(),
        "controls: {}",
        String::from_utf8_lossy(&controlled.stderr)
    );

    let verified = first_run(&[
        "verify",
        "--work-item",
        first_id,
        "--command",
        "git",
        "--args=--version",
        "--timeout-seconds",
        "15",
    ]);
    assert!(
        verified.status.success(),
        "verify: {}; structured result: {}",
        String::from_utf8_lossy(&verified.stderr),
        String::from_utf8_lossy(&verified.stdout)
    );
    let verification: serde_json::Value =
        serde_json::from_slice(&verified.stdout).expect("verification result");
    assert_eq!(verification["passed"], true);
    assert_eq!(verification["executionRecords"][0]["spawned"], true);
    assert_eq!(verification["executionRecords"][0]["exitCode"], 0);

    let first_summary_path =
        first_root.join(format!(".ai/work-items/active/{first_id}.summary.json"));
    let second_summary_path = second
        .path()
        .join(format!(".ai/work-items/active/{second_id}.summary.json"));
    let before_first = fs::read(&first_summary_path).expect("completed first Summary");
    let before_second = fs::read(&second_summary_path).expect("unrelated Summary");
    let first_summary: serde_json::Value =
        serde_json::from_slice(&before_first).expect("first Summary JSON");
    let entries = first_summary["processCleanup"]["entries"]
        .as_array()
        .expect("real managed process ledger");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["state"], "direct_child_reaped");
    assert_eq!(entries[0]["directChildReaped"], true);
    assert!(entries[0]["processId"].as_u64().is_some());

    let gate = tempfile::tempdir().expect("isolated verifier gate");
    let source = gate.path().join("wait.rs");
    let executable = gate
        .path()
        .join(if cfg!(windows) { "wait.exe" } else { "wait" });
    let started = gate.path().join("started");
    let release = gate.path().join("release");
    fs::write(
        &source,
        r#"use std::{env, fs, path::Path, thread, time::{Duration, Instant}};
fn main() {
    let mut args = env::args_os().skip(1);
    let started = args.next().expect("start marker");
    let release = args.next().expect("release marker");
    fs::write(started, b"started").expect("write start marker");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !Path::new(&release).exists() {
        if Instant::now() >= deadline { std::process::exit(17); }
        thread::sleep(Duration::from_millis(10));
    }
}
"#,
    )
    .expect("write verifier gate");
    let compiled = Command::new("rustc")
        .args(["--edition=2021", "--crate-name", "wi_cleanup_waiter"])
        .arg(&source)
        .arg("-o")
        .arg(&executable)
        .output()
        .expect("compile test-owned verifier");
    assert!(
        compiled.status.success(),
        "compile verifier gate: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let mut running = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(first_root)
        .args(["--work-item", first_id, "--command"])
        .arg(&executable)
        .arg("--args")
        .arg(format!("{},{}", started.display(), release.display()))
        .args(["--timeout-seconds", "15"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("start bounded verifier");
    let deadline = Instant::now() + Duration::from_secs(60);
    let observed_start = loop {
        if running
            .try_wait()
            .expect("inspect verifier before releasing it")
            .is_some()
            || Instant::now() >= deadline
        {
            break None;
        }
        if !started.is_file() {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        let bytes = fs::read(&first_summary_path).expect("read Summary while verifier runs");
        let summary: serde_json::Value =
            serde_json::from_slice(&bytes).expect("parse running Summary");
        let entries = summary["processCleanup"]["entries"]
            .as_array()
            .expect("running process ledger");
        if entries.len() == 2 && entries[1]["state"] == "started" {
            break Some(summary);
        }
        thread::sleep(Duration::from_millis(20));
    };
    fs::write(&release, b"release").expect("release test-owned verifier");
    let completed = running
        .wait_with_output()
        .expect("wait for bounded verifier");
    assert!(
        completed.status.success(),
        "bounded verifier: {}; structured result: {}",
        String::from_utf8_lossy(&completed.stderr),
        String::from_utf8_lossy(&completed.stdout)
    );
    assert!(started.is_file(), "test-owned verifier never started");
    let observed_start = observed_start.expect("no persisted start before direct-child reap");
    assert_eq!(observed_start["processCleanup"]["entries"][0], entries[0]);
    assert_eq!(
        observed_start["processCleanup"]["entries"][1]["directChildReaped"],
        false
    );
    assert!(
        observed_start["processCleanup"]["entries"][1]["processId"]
            .as_u64()
            .is_some()
    );
    assert_eq!(fs::read(&second_summary_path).unwrap(), before_second);

    let before_first = fs::read(&first_summary_path).expect("completed same-WI Summary");
    let first_summary: serde_json::Value =
        serde_json::from_slice(&before_first).expect("completed same-WI Summary JSON");
    let entries = first_summary["processCleanup"]["entries"]
        .as_array()
        .expect("completed real process ledger");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0], observed_start["processCleanup"]["entries"][0]);
    assert_eq!(
        entries[1]["executionId"],
        observed_start["processCleanup"]["entries"][1]["executionId"]
    );
    assert_eq!(entries[1]["state"], "direct_child_reaped");
    assert_eq!(entries[1]["directChildReaped"], true);

    for _ in 0..2 {
        let cleaned = first_run(&["work-item", "process-cleanup", "--id", first_id]);
        assert!(
            cleaned.status.success(),
            "cold cleanup: {}",
            String::from_utf8_lossy(&cleaned.stderr)
        );
        let report: serde_json::Value =
            serde_json::from_slice(&cleaned.stdout).expect("cold cleanup report");
        assert_eq!(report["workItemId"], first_id);
        assert_eq!(report["state"], "direct_children_reaped");
        assert_eq!(report["unresolvedCount"], 0);
        assert_eq!(report["ownersContacted"], 0);
        assert_eq!(report["descendantClosure"], "unknown");
        assert_eq!(report["entries"], serde_json::json!(entries));
        assert_eq!(fs::read(&first_summary_path).unwrap(), before_first);
        assert_eq!(fs::read(&second_summary_path).unwrap(), before_second);
    }

    let unknown_started = gate.path().join("unknown-started");
    let unknown_release = gate.path().join("unknown-release");
    let uncertain = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(first_root)
        .args(["--work-item", first_id, "--command"])
        .arg(&executable)
        .arg("--args")
        .arg(format!(
            "{},{}",
            unknown_started.display(),
            unknown_release.display()
        ))
        .args(["--timeout-seconds", "1"])
        .output()
        .expect("run bounded uncertain verifier");
    fs::write(&unknown_release, b"release").expect("release test-owned verifier");
    assert!(
        unknown_started.is_file(),
        "uncertain verifier never started"
    );
    assert!(
        !uncertain.status.success(),
        "timeout must fail verification"
    );
    let failed: serde_json::Value =
        serde_json::from_slice(&uncertain.stdout).expect("failed verification receipt");
    assert_eq!(failed["passed"], false);
    assert_eq!(failed["executionRecords"][0]["spawned"], true);
    assert_eq!(failed["executionRecords"][0]["timedOut"], true);

    let owned_wait_expected = cfg!(target_os = "linux");
    let timed_out = &failed["executionRecords"][0];
    assert_eq!(timed_out["passed"], false);
    if owned_wait_expected {
        assert!(timed_out["exitCode"].is_null(), "{timed_out}");
        assert!(
            timed_out["terminationSignal"]
                .as_i64()
                .is_some_and(|signal| signal > 0),
            "{timed_out}"
        );
        assert!(timed_out["cleanupUncertainty"].is_null(), "{timed_out}");
        assert_ne!(timed_out["unmanagedDescendantsUnproved"], true);
    }
    let (entry_state, report_state, unresolved) = if owned_wait_expected {
        ("direct_child_reaped", "direct_children_reaped", 0)
    } else {
        ("unknown", "unknown", 1)
    };

    let unknown_bytes = fs::read(&first_summary_path).expect("same-WI Unknown Summary");
    let unknown_summary: serde_json::Value =
        serde_json::from_slice(&unknown_bytes).expect("same-WI Summary JSON");
    let unknown_entries = unknown_summary["processCleanup"]["entries"]
        .as_array()
        .expect("same-WI process ledger");
    assert_eq!(unknown_entries.len(), 3);
    assert_eq!(unknown_entries[0], entries[0]);
    assert_eq!(unknown_entries[1], entries[1]);
    assert_eq!(unknown_entries[2]["state"], entry_state);
    assert_eq!(unknown_entries[2]["directChildReaped"], owned_wait_expected);
    assert!(unknown_entries[2]["processId"].as_u64().is_some());

    for _ in 0..2 {
        for (root, id, before) in [
            (first_root, first_id, &unknown_bytes),
            (second.path(), second_id, &before_second),
        ] {
            let output = Command::new(binary)
                .args(["work-item", "process-cleanup", "--repo"])
                .arg(root)
                .args(["--id", id])
                .output()
                .expect("independent cold cleanup command");
            assert!(
                output.status.success(),
                "cold cleanup {id}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let report: serde_json::Value =
                serde_json::from_slice(&output.stdout).expect("cold cleanup report");
            assert_eq!(report["workItemId"], id);
            assert_eq!(report["ownersContacted"], 0);
            if id == first_id {
                assert_eq!(report["state"], report_state);
                assert_eq!(report["unresolvedCount"], unresolved);
                assert_eq!(report["descendantClosure"], "unknown");
                assert_eq!(report["entries"], serde_json::json!(unknown_entries));
            } else {
                assert_eq!(report["unresolvedCount"], 0);
            }
            assert_eq!(
                fs::read(root.join(format!(".ai/work-items/active/{id}.summary.json"))).unwrap(),
                *before
            );
        }
    }
}

#[test]
fn verify_executes_an_explicit_never_reuse_command_with_bounded_telemetry() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command", "true"])
        .output()
        .expect("verify");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(
        progress.contains("Verification progress:")
            && progress.contains("0/1 complete")
            && progress.contains("1/1 complete, 100%"),
        "verification should report evidence-based node progress on stderr: {progress}"
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(json["nodesPlanned"], 1);
    assert_eq!(json["nodesExecuted"], 1);
    assert_eq!(json["nodesReused"], 0);
    assert_eq!(json["rerunStale"], 0);
    assert_eq!(json["rerunUnknown"], 0);
    assert_eq!(json["protectedNodesExecuted"], 0);
    assert_eq!(json["protectedNodesSkipped"], 0);
    assert!(json["planningElapsedMs"].is_u64());
    assert!(json["executionElapsedMs"].is_u64());
    assert_eq!(json["processesSpawned"], 1);
    assert_eq!(json["processSpawnFailures"], 0);
    assert_eq!(json["results"][0]["nodeId"], "project-command-0");
    assert_eq!(json["results"][0]["protected"], false);
    assert_eq!(json["results"][0]["action"], "execute");
    assert_eq!(json["results"][0]["satisfiedBy"], "execution");
    assert_eq!(json["diagnosticSummary"], serde_json::json!([]));
    assert_eq!(json["passed"], true);
    assert_eq!(json["runtimeVersion"], env!("CARGO_PKG_VERSION"));
    assert!(
        json["runtimeDigest"]
            .as_str()
            .is_some_and(|value| value.starts_with("sha256:"))
    );
    assert_eq!(json["planReceipt"]["stage"], "task");
    assert_eq!(json["timeoutSeconds"], 300);
    assert_eq!(json["planReceipt"]["timeoutSeconds"], 300);
    assert_eq!(json["executionRecords"][0]["timeoutSeconds"], 300);
    assert_eq!(json["planReceipt"]["initialTier"], "T0");
    assert_eq!(json["planReceipt"]["assurance"], "self_declared");
    assert_eq!(json["costObservation"]["confidence"], "complete");
    assert_eq!(json["costObservation"]["nodesExecuted"], 1);
    assert!(
        json["repositoryId"]
            .as_str()
            .is_some_and(|value| value.starts_with("sha256:"))
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn checkpointed_snapshot_drift_rejects_verify_until_explicit_preflight_refresh() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-stale-preflight-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    fs::write(directory.join("README.md"), "initial source\n").expect("README");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&directory)
            .status()
            .expect("git init")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(&directory)
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ])
            .current_dir(&directory)
            .status()
            .expect("git commit")
            .success()
    );

    let pinned_executable = crate::stable_fixture_cli::path();

    let binary = pinned_executable.as_str();
    let work_item_id = "WI-CLI-STALE-PREFLIGHT";
    let run_successfully = |args: &[&str]| {
        let output = Command::new(binary)
            .args(args)
            .args(["--repo"])
            .arg(&directory)
            .current_dir(&directory)
            .output()
            .expect("run ai-cockpit");
        assert!(
            output.status.success(),
            "args={args:?}, stdout={}, stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    run_successfully(&[
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        work_item_id,
        "--intent",
        "verify stale preflight recovery",
        "--goal",
        "never execute against a stale checkpoint snapshot",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
        "--acceptance",
        "A1: stale verification is stopped before spawn",
        "--verification",
        "cargo --version",
        "--required-evidence",
        "verification",
    ]);
    let contract = directory
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    run_successfully(&[
        "preflight",
        "--contract",
        contract.to_str().expect("Contract path"),
    ]);
    run_successfully(&["checkpoint", "--id", work_item_id]);

    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "README.md",
                    "locator": "initial source",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["README.md"]
            }
        }))
        .expect("controls JSON"),
    )
    .expect("write controls");
    run_successfully(&[
        "work-item",
        "controls",
        "--id",
        work_item_id,
        "--input",
        controls.path().to_str().expect("controls path"),
    ]);

    commit_baseline(&directory, "changed source\n");
    let status = run_successfully(&["work-item", "status", "--id", work_item_id, "--json"]);
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert!(
        status["safeActions"]
            .as_array()
            .is_some_and(|actions| { actions.iter().any(|action| action == "run_preflight") })
    );
    assert_eq!(
        status["actionExplanation"]["recommendedAction"],
        "run_preflight"
    );
    assert_eq!(status["humanDecisionRequired"], false);

    let rejected = Command::new(binary)
        .args(["verify", "--work-item", work_item_id, "--command", "cargo"])
        .arg("--args=--version")
        .args(["--repo"])
        .arg(&directory)
        .current_dir(&directory)
        .output()
        .expect("stale verify");
    assert!(
        !rejected.status.success(),
        "stale preflight must reject verify"
    );
    let error = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        error.contains("run_preflight"),
        "missing recovery action: {error}"
    );
    let attempts = fs::read_dir(directory.join(".ai/evidence"))
        .expect("attempt directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with(&format!("{work_item_id}.verification-attempt."))
                })
        })
        .collect::<Vec<_>>();
    assert_eq!(attempts.len(), 1, "one rejected attempt must be preserved");
    let attempt: serde_json::Value =
        serde_json::from_slice(&fs::read(&attempts[0]).expect("attempt bytes"))
            .expect("attempt JSON");
    assert_eq!(attempt["state"], "precondition_rejected");
    assert_eq!(attempt["processesSpawned"], 0);

    run_successfully(&[
        "preflight",
        "--contract",
        contract.to_str().expect("Contract path"),
    ]);
    let refreshed_status =
        run_successfully(&["work-item", "status", "--id", work_item_id, "--json"]);
    let refreshed_status: serde_json::Value =
        serde_json::from_slice(&refreshed_status.stdout).expect("refreshed status JSON");
    assert_eq!(
        refreshed_status["humanDecisionRequired"], false,
        "fresh preflight must not reopen the already authorized start boundary: {refreshed_status:#}"
    );
    let accepted = Command::new(binary)
        .args(["verify", "--work-item", work_item_id, "--command", "cargo"])
        .arg("--args=--version")
        .args(["--repo"])
        .arg(&directory)
        .current_dir(&directory)
        .output()
        .expect("refreshed verify");
    assert!(
        accepted.status.success(),
        "fresh preflight should admit verify without another start decision: stdout={}, stderr={}",
        String::from_utf8_lossy(&accepted.stdout),
        String::from_utf8_lossy(&accepted.stderr)
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(&accepted.stdout).expect("receipt JSON");
    assert_eq!(receipt["processesSpawned"], 1);
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verify_cli_accepts_policy_authorized_timeout_and_rejects_the_runtime_cap_before_spawn() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-timeout-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(directory.join(".ai")).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    fs::write(
        directory.join(".ai/policy.json"),
        r#"{
          "schemaVersion": 1,
          "project": {
            "policyId": "project-timeout-cli",
            "layer": "project",
            "rules": [{
              "operation": "modify_source",
              "approvalMode": "no_human_approval_for_low_risk",
              "requiredEvidence": [],
              "verificationRequirement": {
                "schemaVersion": 1,
                "requiredTier": "T0",
                "requiredAssurance": "self_declared",
                "policyRefs": ["project-timeout-cli"],
                "stageRefs": ["task"],
                "gateRefs": [],
                "reason": "authorize CLI timeout regression",
                "maxTimeoutSeconds": 1
              }
            }]
          }
        }"#,
    )
    .expect("policy");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let authorized = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command", "true", "--timeout-seconds", "1"])
        .output()
        .expect("authorized verify");
    assert!(
        authorized.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&authorized.stderr)
    );
    let receipt: serde_json::Value = serde_json::from_slice(&authorized.stdout).expect("JSON");
    assert_eq!(receipt["timeoutSeconds"], 1);
    assert_eq!(receipt["planReceipt"]["timeoutSeconds"], 1);
    assert_eq!(receipt["executionRecords"][0]["timeoutSeconds"], 1);

    let rejected = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command", "true", "--timeout-seconds", "901"])
        .output()
        .expect("cap rejection");
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("finite range 1..=900s"));
    fs::remove_dir_all(directory).expect("cleanup");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn work_item_verification_persists_strict_receipt_without_cli_plan_projection() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-typed-receipt-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    commit_baseline(&directory, "typed receipt fixture\n");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let run = |args: &[&str]| {
        let output = Command::new(binary)
            .args(args)
            .args(["--repo"])
            .arg(&directory)
            .output()
            .expect("run ai-cockpit");
        assert!(
            output.status.success(),
            "args={args:?}, stdout={}, stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    run(&[
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        "WI-CLI-TYPED-RECEIPT",
        "--intent",
        "persist a strict Runtime verification receipt",
        "--goal",
        "keep the CLI planning projection out of persisted receipt identity",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
        "--acceptance",
        "A1: strict typed verification receipt is persisted",
        "--required-evidence",
        "verification",
    ]);
    run(&[
        "preflight",
        "--contract",
        ".ai/work-items/active/WI-CLI-TYPED-RECEIPT.contract.json",
    ]);
    run(&["checkpoint", "--id", "WI-CLI-TYPED-RECEIPT"]);
    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "README.md",
                    "locator": "typed receipt fixture",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["README.md"]
            }
        }))
        .expect("controls JSON"),
    )
    .expect("write controls");
    run(&[
        "work-item",
        "controls",
        "--id",
        "WI-CLI-TYPED-RECEIPT",
        "--input",
        controls.path().to_str().expect("controls path"),
    ]);

    let verification = run(&[
        "verify",
        "--work-item",
        "WI-CLI-TYPED-RECEIPT",
        "--command",
        "true",
    ]);
    let response: serde_json::Value =
        serde_json::from_slice(&verification.stdout).expect("verification response JSON");
    assert_eq!(response["plannedNodes"].as_array().map(Vec::len), Some(1));
    let evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(".ai/evidence/WI-CLI-TYPED-RECEIPT.verification.json"))
            .expect("persisted verification evidence"),
    )
    .expect("persisted verification evidence JSON");
    let receipt = evidence.get("receipt").expect("typed receipt field");
    assert!(receipt.get("plannedNodes").is_none());
    assert!(receipt.get("diagnosticSummary").is_none());
    let _: cockpit_verification::VerificationReceipt =
        serde_json::from_value(receipt.clone()).expect("strict typed verification receipt");
    fs::remove_dir_all(directory).expect("cleanup");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_reaped_managed_command_can_pass_with_visible_scope_on_cold_read() {
    let directory = tempfile::tempdir().expect("isolated repository");
    let root: &::std::path::Path = directory.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .expect("git init")
            .success()
    );
    commit_baseline(root, "Mac pending verification fixture\n");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let work_item_id = "WI-CLI-MAC-CLEANUP-UNKNOWN";
    let run = |args: &[&str]| {
        Command::new(binary)
            .args(args)
            .args(["--repo"])
            .arg(root)
            .output()
            .expect("run exact CLI binary")
    };
    for args in [
        vec![
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            work_item_id,
            "--intent",
            "record bounded Mac execution honestly",
            "--goal",
            "separate observed command exit from descendant cleanup",
            "--scope",
            "README.md",
            "--authority",
            "authorized",
            "--acceptance",
            "A1: cleanup remains unknown",
            "--verification",
            "true",
            "--required-evidence",
            "verification",
        ],
        vec![
            "preflight",
            "--contract",
            ".ai/work-items/active/WI-CLI-MAC-CLEANUP-UNKNOWN.contract.json",
        ],
        vec!["checkpoint", "--id", work_item_id],
    ] {
        let output = run(&args);
        assert!(
            output.status.success(),
            "args={args:?}, stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "README.md",
                    "locator": "Mac pending verification fixture",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {"state": "resolved", "evidence": ["README.md"]}
        }))
        .expect("controls JSON"),
    )
    .expect("write controls");
    let controls_path = controls.path().to_str().expect("controls path");
    let controlled = run(&[
        "work-item",
        "controls",
        "--id",
        work_item_id,
        "--input",
        controls_path,
    ]);
    assert!(
        controlled.status.success(),
        "controls: {}",
        String::from_utf8_lossy(&controlled.stderr)
    );

    let verification = run(&["verify", "--work-item", work_item_id, "--command", "true"]);
    assert!(verification.status.success());
    let receipt: serde_json::Value =
        serde_json::from_slice(&verification.stdout).expect("structured command result");
    assert_eq!(receipt["passed"], true);
    assert_eq!(receipt["executionRecords"][0]["exitCode"], 0);
    assert_eq!(receipt["executionRecords"][0]["commandResult"], "succeeded");
    assert!(receipt["executionRecords"][0]["cleanupUncertainty"].is_null());
    assert_eq!(
        receipt["executionRecords"][0]["unmanagedDescendantsUnproved"],
        true
    );
    assert_eq!(receipt["receiptCandidates"], serde_json::json!([]));
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join(format!(".ai/work-items/active/{work_item_id}.summary.json")))
            .expect("process Summary"),
    )
    .expect("process Summary JSON");
    let entries = summary["processCleanup"]["entries"]
        .as_array()
        .expect("WI-local process entries");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["state"], "direct_child_reaped");
    assert_eq!(entries[0]["directChildReaped"], true);
    assert_eq!(entries[0]["identityStrength"], "numeric_pid_only");
    let cleanup = run(&["work-item", "process-cleanup", "--id", work_item_id]);
    assert!(
        cleanup.status.success(),
        "{}",
        String::from_utf8_lossy(&cleanup.stderr)
    );
    let cleanup: serde_json::Value = serde_json::from_slice(&cleanup.stdout).expect("cleanup JSON");
    assert_eq!(cleanup["state"], "direct_children_reaped");
    assert_eq!(cleanup["descendantClosure"], "unknown");
    assert_eq!(cleanup["entries"], serde_json::json!(entries));
    assert!(
        root.join(format!(".ai/evidence/{work_item_id}.verification.json"))
            .exists()
    );

    let outcome = run(&["work-item", "outcome", "--id", work_item_id, "--json"]);
    assert!(
        outcome.status.success(),
        "cold Outcome read: {}",
        String::from_utf8_lossy(&outcome.stderr)
    );
    let outcome: serde_json::Value =
        serde_json::from_slice(&outcome.stdout).expect("cold Outcome JSON");
    assert_eq!(outcome["decisionState"], "green");
    assert!(outcome["unknowns"].as_array().is_some_and(|unknowns| {
        unknowns
            .iter()
            .any(|unknown| unknown.as_str() == Some("unmanaged_descendant_closure_unproved"))
    }));

    let human = run(&[
        "work-item",
        "outcome",
        "--id",
        work_item_id,
        "--language",
        "en",
    ]);
    assert!(
        human.status.success(),
        "human Outcome: {}",
        String::from_utf8_lossy(&human.stderr)
    );
    let human = String::from_utf8(human.stdout).expect("human Outcome UTF-8");
    assert!(human.starts_with("Outcome:"), "visible handoff is missing");
    assert!(
        human.contains("unregistered escaped descendants"),
        "human Outcome must state the bounded scope: {human}"
    );
}

#[test]
fn cli_rejected_formal_receipt_supersedes_execution_attempt_in_outcome() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-rejected-receipt-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).expect("directory");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&directory)
            .status()
            .expect("git init")
            .success()
    );
    commit_baseline(&directory, "rejected receipt fixture\n");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    let work_item_id = "WI-CLI-REJECTED-RECEIPT";
    let run = |args: &[&str]| {
        let output = Command::new(binary)
            .args(args)
            .args(["--repo"])
            .arg(&directory)
            .output()
            .expect("run ai-cockpit");
        assert!(
            output.status.success(),
            "args={args:?}, stdout={}, stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    run(&[
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        work_item_id,
        "--intent",
        "preserve receipt rejection in Outcome",
        "--goal",
        "show the final formal receipt decision, not only execution completion",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
        "--acceptance",
        "A1: rejected receipt is visible in Outcome",
        "--verification",
        "true",
        "--required-evidence",
        "verification",
    ]);
    run(&[
        "preflight",
        "--contract",
        &format!(".ai/work-items/active/{work_item_id}.contract.json"),
    ]);
    run(&["checkpoint", "--id", work_item_id]);
    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{
                    "type": "test",
                    "path": "README.md",
                    "locator": "rejected receipt fixture",
                    "verification": "passed"
                }]
            }],
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["README.md"]
            }
        }))
        .expect("controls JSON"),
    )
    .expect("write controls");
    run(&[
        "work-item",
        "controls",
        "--id",
        work_item_id,
        "--input",
        controls.path().to_str().expect("controls path"),
    ]);

    cockpit_repository::set_evidence_retention_policy(
        &directory,
        work_item_id,
        cockpit_protocol::EvidenceRetention {
            classification: cockpit_protocol::DataClassification::SecretProhibited,
            persistence: cockpit_protocol::EvidencePersistence::NoPersistence,
            retention_days: Some(1),
            expires_at: None,
            disposal_action: "external_owner".into(),
        },
        &cockpit_protocol::RuntimeContext {
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: 1,
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"rejected-receipt-test"),
        },
    )
    .expect("record no-persistence policy");

    let rejected = Command::new(binary)
        .args([
            "verify",
            "--work-item",
            work_item_id,
            "--command",
            "true",
            "--repo",
        ])
        .arg(&directory)
        .output()
        .expect("run verification that cannot promote a formal receipt");
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("no_persistence"));

    let outcome = run(&["work-item", "outcome", "--id", work_item_id, "--json"]);
    let outcome: serde_json::Value = serde_json::from_slice(&outcome.stdout).expect("Outcome JSON");
    let unknowns = outcome["unknowns"]
        .as_array()
        .unwrap_or_else(|| panic!("Outcome unknowns missing: {outcome:#}"));
    assert!(
        unknowns.iter().any(|unknown| {
            unknown.as_str().is_some_and(|value| {
                value.starts_with("verification_attempt_formal_receipt_rejected:")
                    && value.contains("no_persistence")
            })
        }),
        "Outcome must expose the CLI receipt rejection rather than execution completion: {unknowns:?}"
    );

    let evidence_dir = directory.join(".ai/evidence");
    let attempts = fs::read_dir(&evidence_dir)
        .expect("evidence directory")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains("verification-attempt.")
        })
        .map(|entry| {
            serde_json::from_slice::<serde_json::Value>(
                &fs::read(entry.path()).expect("attempt record"),
            )
            .expect("attempt JSON")
        })
        .collect::<Vec<_>>();
    let completed = attempts
        .iter()
        .find(|attempt| attempt["state"] == "execution_completed")
        .expect("durable execution attempt");
    let receipt_rejected = attempts
        .iter()
        .find(|attempt| attempt["state"] == "formal_receipt_rejected")
        .expect("durable receipt rejection");
    assert_eq!(
        receipt_rejected["supersedesAttemptId"], completed["attemptId"],
        "the rejection must explicitly supersede the execution-only projection"
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verify_workspace_route_emits_coverage_manifest_and_execution_records() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-workspace-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).expect("directory");
    fs::write(
        directory.join("Cargo.toml"),
        "[workspace]\nmembers = [\"member-a\", \"member-b\"]\nresolver = \"2\"\n",
    )
    .expect("manifest");
    for member in ["member-a", "member-b"] {
        let member_directory = directory.join(member);
        fs::create_dir_all(member_directory.join("src")).expect("member directory");
        fs::write(
            member_directory.join("Cargo.toml"),
            format!(
                "[package]\nname = \"verify-workspace-{member}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"
            ),
        )
        .expect("member manifest");
        fs::write(member_directory.join("src/lib.rs"), "pub fn fixture() {}\n")
            .expect("member source");
    }
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--workers", "1"])
        .output()
        .expect("verify");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        json["planReceipt"]["coverageManifest"]["workspaceMembers"],
        serde_json::json!(["verify-workspace-member-a", "verify-workspace-member-b"])
    );
    assert_eq!(json["executionRecords"].as_array().map(Vec::len), Some(2));
    assert_eq!(json["executionRecords"][0]["exitCode"], 0);
    assert_eq!(json["executionRecords"][1]["exitCode"], 0);
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(progress.contains("0/2 complete, 0%"), "{progress}");
    assert!(progress.contains("1/2 complete, 50%"), "{progress}");
    assert!(progress.contains("2/2 complete, 100%"), "{progress}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Verification progress:"));
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verify_plan_only_does_not_spawn_project_commands() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-plan-only-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(directory.join("src")).expect("directory");
    fs::write(
        directory.join("Cargo.toml"),
        "[package]\nname = \"verify-plan-only-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("manifest");
    fs::write(directory.join("src/lib.rs"), "pub fn fixture() {}\n").expect("source");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--plan-only"])
        .output()
        .expect("plan");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(json["requests"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["requests"][0]["args"][0], "test");
    assert_eq!(json["requests"][0]["args"][1], "--package");
    assert_eq!(json["requests"][0]["timeoutSeconds"], 600);
    assert_eq!(json["plannedNodes"][0]["timeoutSeconds"], 600);
    assert_eq!(json["timeoutSeconds"], 600);
    assert_eq!(json["coverageManifest"]["planningProcessesSpawned"], 1);
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn cargo_package_timeout_uses_real_cli_plan_and_keeps_test_args() {
    let dir = tempfile::tempdir().expect("temporary repository");
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"scope-probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn fixture() {}\n").unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    commit_baseline(root, "test fixture\n");
    for (program, args, timeout, shard) in [
        ("cargo", "test,-p,scope-probe", 600, false),
        ("cargo", "test,-pscope-probe", 600, false),
        ("cargo", "test,-p=scope-probe", 600, false),
        ("cargo", "test,--package=scope-probe", 600, false),
        ("cargo", "test,--test,scope-probe", 300, false),
        ("cargo", "test,scope-probe", 300, false),
        ("cargo", "test,--,-pscope-probe", 300, false),
        ("cargo", "test,--,--workspace", 300, false),
        ("cargo", "test,--workspace,-pscope-probe", 600, false),
        ("cargo", "test,--workspace,--,--workspace", 300, false),
        ("git", "diff,--check", 300, false),
    ] {
        let output = Command::new(crate::stable_fixture_cli::path())
            .args(["verify", "--repo"])
            .arg(root)
            .args([
                "--command",
                program,
                &format!("--args={args}"),
                "--plan-only",
            ])
            .output()
            .expect("read-only plan");
        assert!(output.status.success(), "{program} {args}: {output:?}");
        let plan: serde_json::Value = serde_json::from_slice(&output.stdout).expect("plan JSON");
        assert_eq!(plan["processesSpawned"], 0, "{program} {args}: {plan}");
        assert_eq!(
            plan["requests"][0]["timeoutSeconds"], timeout,
            "{program} {args}: {plan}"
        );
        assert_eq!(
            plan["plannedNodes"][0]["timeoutSeconds"], timeout,
            "{program} {args}: {plan}"
        );
        let expected: Vec<_> = args.split(',').collect();
        assert_eq!(
            plan["requests"][0]["args"],
            serde_json::json!(expected),
            "{plan}"
        );
        assert_eq!(plan["coverageManifest"].is_object(), shard, "{plan}");
    }
}

#[test]
fn work_item_plan_includes_each_declared_verification_command() {
    check_declared_verification_commands(true);
    check_declared_verification_commands(false);
}

fn check_declared_verification_commands(shell_plan_only: bool) {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-declared-commands-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(directory.join("src")).expect("directory");
    fs::write(
        directory.join("Cargo.toml"),
        "[package]\nname = \"verify-declared-commands-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("manifest");
    fs::write(directory.join("src/lib.rs"), "pub fn fixture() {}\n").expect("source");
    fs::write(directory.join("docs-gate.sh"), "#!/bin/sh\nexit 0\n").expect("gate");
    let native_gate = (!shell_plan_only).then(|| {
        native_fixture::compile(
            &directory,
            "docs-gate-native",
            r##"fn main() {
                assert!(std::fs::read_to_string("docs-gate.sh").unwrap().starts_with("#!"));
            }"##,
        )
    });
    let gate_program = native_gate
        .as_ref()
        .map(|path| format!("./{}", path.file_name().unwrap().to_str().unwrap()))
        .unwrap_or_else(|| "bash".into());
    let gate_args = if shell_plan_only {
        vec!["docs-gate.sh"]
    } else {
        vec![]
    };
    let gate_check = if shell_plan_only {
        "bash docs-gate.sh".into()
    } else {
        gate_program.clone()
    };
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    assert!(
        Command::new("git")
            .args(["add", "-A"])
            .current_dir(&directory)
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("cargo")
            .arg("generate-lockfile")
            .current_dir(&directory)
            .status()
            .expect("generate lockfile")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["add", "Cargo.lock"])
            .current_dir(&directory)
            .status()
            .expect("add lockfile")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ])
            .current_dir(&directory)
            .status()
            .expect("git commit")
            .success()
    );
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    assert!(
        Command::new(binary)
            .args(["attach", "--repo"])
            .arg(&directory)
            .status()
            .expect("attach")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["profile", "confirm", "--repo"])
            .arg(&directory)
            .args(["--program", "cargo", "--args", "test,--locked,--workspace",])
            .status()
            .expect("confirm Cargo profile")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["start", "--deliverable", "repository_work", "--repo"])
            .arg(&directory)
            .args([
                "--id",
                "WI-DECLARED-VERIFY",
                "--intent",
                "plan declared verification commands",
                "--goal",
                "avoid silently dropping a required documentation gate",
                "--scope",
                "docs-gate.sh",
                "--authority",
                "authorized",
            ])
            .status()
            .expect("start")
            .success()
    );
    let contract_path = directory.join(".ai/work-items/active/WI-DECLARED-VERIFY.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
            .expect("contract JSON");
    contract["verification"] = serde_json::json!([
        "cargo fmt --all -- --check",
        "cargo clippy --locked --workspace --all-targets --all-features -- -D warnings",
        "cargo test --quiet --locked --workspace",
        {"check": gate_check, "required": true}
    ]);
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract bytes"),
    )
    .expect("update fixture Contract");
    assert!(
        Command::new(binary)
            .args(["preflight", "--repo"])
            .arg(&directory)
            .args(["--contract"])
            .arg(&contract_path)
            .status()
            .expect("preflight")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["checkpoint", "--repo"])
            .arg(&directory)
            .args(["--id", "WI-DECLARED-VERIFY"])
            .status()
            .expect("checkpoint")
            .success()
    );
    let controls = tempfile::NamedTempFile::new().expect("controls input");
    fs::write(
        controls.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "intentAlignment": {
                "state": "resolved",
                "evidence": ["docs-gate.sh"]
            }
        }))
        .expect("controls JSON"),
    )
    .expect("write controls");
    assert!(
        Command::new(binary)
            .args(["work-item", "controls", "--repo"])
            .arg(&directory)
            .args(["--id", "WI-DECLARED-VERIFY", "--input"])
            .arg(controls.path())
            .status()
            .expect("record controls")
            .success()
    );
    let output = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-DECLARED-VERIFY", "--plan-only"])
        .output()
        .expect("plan declared verification");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).expect("plan JSON");
    let requests = plan["requests"].as_array().expect("planned requests");
    assert!(
        requests.iter().any(|request| {
            request["program"] == "cargo"
                && request["args"]
                    .as_array()
                    .is_some_and(|args| args.iter().any(|argument| argument == "--package"))
        }),
        "Cargo workspace declaration should remain package-partitioned: {plan:#}"
    );
    assert!(
        requests.iter().any(|request| {
            request["program"] == gate_program && request["args"] == serde_json::json!(gate_args)
        }),
        "typed declared gate must not be dropped: {plan:#}"
    );
    assert!(
        requests.iter().any(|request| {
            request["nodeId"] == gate_check
                && request["program"] == gate_program
                && request["args"] == serde_json::json!(gate_args)
        }),
        "typed required check must retain its Contract identity: {plan:#}"
    );
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(plan["timeoutSeconds"], 600);
    assert_eq!(
        requests
            .iter()
            .find(|request| {
                request["program"] == "cargo"
                    && request["args"].as_array().is_some_and(|args| {
                        args.first() == Some(&serde_json::json!("test"))
                            && args.iter().any(|arg| arg == "--package")
                    })
            })
            .map(|request| &request["timeoutSeconds"]),
        Some(&serde_json::json!(600))
    );
    if shell_plan_only {
        fs::remove_dir_all(directory).expect("cleanup plan-only fixture");
        return;
    }
    let verification = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-DECLARED-VERIFY"])
        .output()
        .expect("verify declared commands");
    assert!(
        verification.status.success(),
        "stdout={}, stderr={}",
        String::from_utf8_lossy(&verification.stdout),
        String::from_utf8_lossy(&verification.stderr)
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(&verification.stdout).expect("verification JSON");
    assert_eq!(receipt["timeoutSeconds"], 600);
    assert_eq!(receipt["nodesPlanned"], 4);
    let gate_execution = receipt["executionRecords"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["nodeId"] == gate_check)
        .expect("native documentation gate execution record");
    assert_eq!(gate_execution["spawned"], true);
    assert_eq!(gate_execution["passed"], true);
    let manifest = &receipt["planReceipt"]["coverageManifest"];
    assert_eq!(manifest["sourceProgram"], "cargo");
    assert_eq!(
        manifest["sourceArgs"],
        serde_json::json!(["test", "--quiet", "--locked", "--workspace"])
    );
    assert_eq!(
        manifest["nodeIds"],
        serde_json::json!(["project-command-2-package-verify-declared-commands-fixture"])
    );
    assert_eq!(
        manifest["workspaceMembers"],
        serde_json::json!(["verify-declared-commands-fixture"])
    );
    let test_record = receipt["executionRecords"]
        .as_array()
        .expect("execution records")
        .iter()
        .find(|record| record["nodeId"] == manifest["nodeIds"][0])
        .expect("test package execution record");
    assert_eq!(test_record["commandDigest"], manifest["commandDigests"][0]);
    assert!(
        directory
            .join(".ai/evidence/WI-DECLARED-VERIFY.verification.json")
            .is_file()
    );
    let package_node = requests
        .iter()
        .find(|r| {
            r["args"]
                .as_array()
                .is_some_and(|a| a.iter().any(|a| a == "--package"))
        })
        .unwrap()["nodeId"]
        .as_str()
        .unwrap();
    let partial = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args([
            "--work-item",
            "WI-DECLARED-VERIFY",
            "--node",
            package_node,
            "--plan-only",
        ])
        .output()
        .expect("plan expanded package node");
    assert!(
        partial.status.success(),
        "expanded package selection: {}",
        String::from_utf8_lossy(&partial.stderr)
    );
    let partial: serde_json::Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(partial["nodesPlanned"], 1);
    assert_eq!(partial["requests"][0]["nodeId"], package_node);
    assert_eq!(partial["declaredCoverage"]["complete"], false);
    assert!(
        !partial["declaredCoverage"]["omitted"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let evidence = directory.join(".ai/evidence/WI-DECLARED-VERIFY.verification.json");
    let previous_full = fs::read(&evidence).ok();
    let executed = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-DECLARED-VERIFY", "--node", package_node])
        .output()
        .expect("execute only expanded package node");
    assert!(
        executed.status.success(),
        "partial execution: {}",
        String::from_utf8_lossy(&executed.stderr)
    );
    let executed: serde_json::Value = serde_json::from_slice(&executed.stdout).unwrap();
    assert_eq!(executed["passed"], true);
    assert_eq!(executed["processesSpawned"], 1);
    assert_eq!(executed["nodesReused"], 0);
    assert_eq!(executed["declaredCoverage"]["complete"], false);
    assert_eq!(
        fs::read(&evidence).ok(),
        previous_full,
        "partial results cannot replace full evidence"
    );
    assert!(
        fs::read_dir(directory.join(".ai/evidence"))
            .unwrap()
            .flatten()
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("WI-DECLARED-VERIFY.verification-attempt.")
                    && fs::read_to_string(entry.path())
                        .is_ok_and(|bytes| bytes.contains("partial_declaration_coverage"))
            }),
        "native partial attempt must be retained"
    );
    for selection in [
        vec!["unknown-node"],
        vec![package_node, package_node],
        vec!["project-command-1", package_node],
    ] {
        let mut command = Command::new(binary);
        command.args(["verify", "--repo"]).arg(&directory).args([
            "--work-item",
            "WI-DECLARED-VERIFY",
            "--plan-only",
        ]);
        for id in selection {
            command.args(["--node", id]);
        }
        assert!(
            !command.output().unwrap().status.success(),
            "unknown or overlapping selectors must reject"
        );
    }

    let fresh = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args([
            "--work-item",
            "WI-DECLARED-VERIFY",
            "--fresh",
            "--plan-only",
        ])
        .output()
        .expect("plan final fresh chain");
    assert!(
        fresh.status.success(),
        "fresh plan: {}",
        String::from_utf8_lossy(&fresh.stderr)
    );
    let fresh: serde_json::Value = serde_json::from_slice(&fresh.stdout).unwrap();
    assert_eq!(fresh["declaredCoverage"]["complete"], true);
    assert_eq!(fresh["nodesReused"], 0);
    assert_eq!(fresh["nodesToExecute"], fresh["nodesPlanned"]);
    assert!(
        fresh["plannedNodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|node| node["action"] == "execute")
    );
    let fresh_execution = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-DECLARED-VERIFY", "--fresh"])
        .output()
        .expect("execute final fresh chain");
    assert!(
        fresh_execution.status.success(),
        "fresh execution: {}",
        String::from_utf8_lossy(&fresh_execution.stderr)
    );
    let fresh_execution: serde_json::Value =
        serde_json::from_slice(&fresh_execution.stdout).unwrap();
    assert_eq!(fresh_execution["passed"], true);
    assert_eq!(fresh_execution["declaredCoverage"]["complete"], true);
    assert_eq!(fresh_execution["nodesReused"], 0);
    assert_eq!(
        fresh_execution["processesSpawned"],
        fresh_execution["nodesPlanned"]
    );
    assert!(
        evidence.is_file(),
        "complete fresh chain must publish formal evidence"
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verify_returns_nonzero_and_structured_receipt_when_command_fails() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-failure-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let program_dir = tempfile::tempdir().expect("failure fixture directory");
    let failure_command = native_fixture::compile(
        program_dir.path(),
        "verification-failure",
        "fn main() { std::process::exit(1); }",
    );
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command"])
        .arg(&failure_command)
        .output()
        .expect("verify");
    assert!(!output.status.success());
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout)
        .expect("failed verification must remain machine-readable on stdout");
    assert_eq!(receipt["passed"], false);
    assert_eq!(receipt["results"][0]["passed"], false);
    assert_eq!(receipt["results"][0]["nodeId"], "project-command-0");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("completed node \"project-command-0\": failed (1/1 complete, 100%)"),
        "failed nodes must also produce accurate progress: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr)
            .contains("failed verification cannot be recorded as completion evidence")
    );
    assert_eq!(receipt["results"][0]["reason"], "reuse_not_configured");
    assert_eq!(receipt["executionRecords"][0]["exitCode"], 1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("verification command failed for project-command-0 (exited with code 1)"),
        "{stderr}"
    );
    assert!(!stderr.contains("reuse_not_configured"), "{stderr}");
    fs::remove_dir_all(directory).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn verify_cli_surfaces_grouped_diagnostics_for_a_failed_execution() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-diagnostics-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).expect("directory");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&directory)
            .status()
            .expect("git init")
            .success()
    );
    let program_dir = tempfile::tempdir().expect("diagnostic fixture directory");
    let diagnostic_command = native_fixture::compile(
        program_dir.path(),
        "diagnostic-command",
        r#"fn main() {
    eprintln!("warning: duplicate diagnostic\n  --> src/lib.rs:1:1\nwarning: duplicate diagnostic\n  --> src/lib.rs:2:1\n   = note: #[warn(clippy::needless_borrow)] on by default");
    std::process::exit(7);
}"#,
    );

    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command"])
        .arg(&diagnostic_command)
        .output()
        .expect("verify");
    assert!(!output.status.success());
    let receipt: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("failed verification JSON");
    assert_eq!(receipt["diagnosticSummary"].as_array().unwrap().len(), 2);
    let plain = receipt["diagnosticSummary"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["code"].is_null())
        .expect("unattributed diagnostic");
    assert_eq!(plain["occurrences"], 1);
    let lint = receipt["diagnosticSummary"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["code"] == "clippy::needless_borrow")
        .expect("attributed Clippy diagnostic");
    assert_eq!(lint["occurrences"], 1);
    assert_eq!(lint["nodeIds"], serde_json::json!(["project-command-0"]));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("repeat the same verify invocation"),
        "{output:?}"
    );
    assert_eq!(
        native_fixture::compile(program_dir.path(), "diagnostic-command", "fn main() {}"),
        diagnostic_command,
    );
    let retried = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command"])
        .arg(&diagnostic_command)
        .output()
        .expect("repeat the exact verify invocation");
    assert!(retried.status.success(), "{retried:?}");
    let retried: serde_json::Value =
        serde_json::from_slice(&retried.stdout).expect("retry receipt");
    assert_eq!(retried["passed"], true);
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verify_rejects_an_unknown_typed_stage() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-stage-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command", "true", "--stage", "ci"])
        .output()
        .expect("verify");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unsupported verification stage"));
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verify_cli_rejects_missing_intent_before_starting_the_command() {
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-route-{}-{}",
        std::process::id(),
        NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let pinned_executable = crate::stable_fixture_cli::path();
    let binary = pinned_executable.as_str();
    for args in [
        vec![
            "attach".into(),
            "--repo".into(),
            directory.display().to_string(),
        ],
        vec![
            "start".into(),
            "--deliverable".into(),
            "repository_work".into(),
            "--repo".into(),
            directory.display().to_string(),
            "--id".into(),
            "WI-CLI-ROUTE".into(),
            "--intent".into(),
            "route intent".into(),
            "--goal".into(),
            "route goal".into(),
            "--scope".into(),
            "**".into(),
            "--authority".into(),
            "authorized".into(),
            "--acceptance".into(),
            "route is enforced".into(),
        ],
    ] {
        let output = Command::new(binary)
            .args(args.iter().map(String::as_str))
            .output()
            .expect("lifecycle command");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    fs::write(
        directory.join(".ai/policy.json"),
        r#"{
          "schemaVersion": 1,
          "organization": {
            "policyId": "cli-route-v1",
            "layer": "organization",
            "rules": [{
              "operation": "modify_source",
              "approvalMode": "no_human_approval_for_low_risk",
              "requiredEvidence": [],
              "verificationRequirement": {
                "schemaVersion": 1,
                "requiredTier": "T0",
                "requiredAssurance": "repository_verified",
                "policyRefs": ["cli-route-v1"],
                "stageRefs": ["task"],
                "gateRefs": [],
                "reason": "route test"
              }
            }]
          }
        }"#,
    )
    .expect("policy");
    let contract_path = directory.join(".ai/work-items/active/WI-CLI-ROUTE.contract.json");
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("contract")).expect("JSON");
    contract["intent"] = serde_json::json!("");
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).expect("contract bytes"),
    )
    .expect("contract mutation");
    let output = Command::new(binary)
        .args([
            "verify",
            "--repo",
            directory.to_str().expect("repo path"),
            "--work-item",
            "WI-CLI-ROUTE",
            "--stage",
            "task",
            "--command",
            "true",
        ])
        .output()
        .expect("verify");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("intent/scenario verification route"),
        "{stderr}"
    );
    assert!(
        !directory
            .join(".ai/evidence/WI-CLI-ROUTE.verification.json")
            .exists()
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verify_preserves_multiple_explicit_command_compatibility() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-multiple-{}-{suffix}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");

    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--command", "true", "--command", "true"])
        .output()
        .expect("verify");

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(json["nodesPlanned"], 2);
    assert_eq!(json["nodesExecuted"], 2);
    assert_eq!(json["processesSpawned"], 2);
    assert_eq!(json["results"].as_array().expect("results").len(), 2);
    fs::remove_dir_all(directory).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn workers_bound_parallel_execution_of_multiple_explicit_commands() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-parallel-multiple-{}-{suffix}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    let program_dir = tempfile::tempdir().expect("parallel fixture directory");
    let markers = [
        directory.join("first.started"),
        directory.join("second.started"),
    ];
    let commands = std::array::from_fn::<_, 2, _>(|index| {
        native_fixture::compile(
            program_dir.path(),
            if index == 0 { "first" } else { "second" },
            &format!(
                r#"fn main() {{
                    use std::{{fs, path::Path, thread, time::Duration}};
                    fs::write({own:?}, []).unwrap();
                    let peer = Path::new({peer:?});
                    for _ in 0..100 {{
                        if peer.is_file() {{
                            thread::sleep(Duration::from_secs(1));
                            return;
                        }}
                        thread::sleep(Duration::from_millis(50));
                    }}
                    std::process::exit(7);
                }}"#,
                own = markers[index].to_str().expect("UTF-8 test path"),
                peer = markers[1 - index].to_str().expect("UTF-8 test path"),
            ),
        )
    });

    let output = Command::new(crate::stable_fixture_cli::path())
        .args(["verify", "--repo"])
        .arg(&directory)
        .arg("--command")
        .arg(&commands[0])
        .arg("--command")
        .arg(&commands[1])
        .args(["--workers", "2"])
        .output()
        .expect("verify");

    assert!(output.status.success());
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(receipt["nodesExecuted"], 2);
    assert_eq!(receipt["processesSpawned"], 2);
    assert!(
        receipt["maxConcurrentProcesses"]
            .as_u64()
            .unwrap_or_default()
            >= 2,
        "aggregate verification receipt must report the real overlap across independent requests: {receipt}"
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

fn fixture_npm() -> (tempfile::TempDir, std::ffi::OsString) {
    let executable_dir = tempfile::tempdir().expect("npm fixture directory");
    native_fixture::compile(
        executable_dir.path(),
        "npm",
        r#"fn main() {
            let args: Vec<_> = std::env::args().skip(1).collect();
            if args == ["--version"] {
                println!("10.0.0");
                return;
            }
            assert_eq!(args, ["test"]);
            let file = ".verify-count";
            let count = std::fs::read_to_string(file)
                .map(|value| value.parse::<u32>().expect("count"))
                .unwrap_or(0);
            std::fs::write(file, (count + 1).to_string()).expect("write count");
        }"#,
    );
    let path = std::env::var_os("PATH").expect("PATH");
    let fixture_path = std::env::join_paths(
        std::iter::once(executable_dir.path().to_path_buf()).chain(std::env::split_paths(&path)),
    )
    .expect("fixture PATH");
    (executable_dir, fixture_path)
}

#[cfg(not(target_os = "macos"))]
#[test]
fn calibrated_auto_command_reuses_a_persisted_receipt_in_a_second_process() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-reuse-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    fs::write(
        directory.join("package.json"),
        r#"{"scripts":{"test":"fixture-verify"}}"#,
    )
    .expect("package");
    fs::write(directory.join(".gitignore"), ".verify-count\n").expect("ignore counter");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    Command::new("git")
        .args(["add", "."])
        .current_dir(&directory)
        .status()
        .expect("git add");
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ])
            .current_dir(&directory)
            .status()
            .expect("git commit")
            .success()
    );
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    let (_fixture, fixture_path) = fixture_npm();
    assert!(
        Command::new(binary)
            .env("PATH", &fixture_path)
            .args(["attach", "--repo"])
            .arg(&directory)
            .status()
            .expect("attach")
            .success()
    );
    assert!(
        Command::new(binary)
            .env("PATH", &fixture_path)
            .args(["profile", "confirm", "--repo"])
            .arg(&directory)
            .args(["--program", "npm", "--args", "test"])
            .status()
            .expect("confirm profile")
            .success()
    );
    let run = || {
        let output = Command::new(binary)
            .env("PATH", &fixture_path)
            .args(["verify", "--repo"])
            .arg(&directory)
            .env("AI_COCKPIT_DEBUG_SPAWN", "1")
            .output()
            .expect("verify");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let value = serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("JSON");
        if value["processSpawnFailures"]
            .as_u64()
            .is_some_and(|count| count > 0)
        {
            eprintln!(
                "verification spawn diagnostics: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        value
    };

    let first = run();

    assert_eq!(first["nodesExecuted"], 1);
    assert_eq!(
        first["processesSpawned"], 1,
        "first verification: {first:#}"
    );
    assert_eq!(first["nodesReused"], 0);
    let planned = Command::new(binary)
        .env("PATH", &fixture_path)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--plan-only"])
        .env("AI_COCKPIT_DEBUG_SPAWN", "1")
        .output()
        .expect("plan reusable verification");
    assert!(
        planned.status.success(),
        "{}",
        String::from_utf8_lossy(&planned.stderr)
    );
    let plan: serde_json::Value = serde_json::from_slice(&planned.stdout).expect("plan JSON");
    let second = run();
    assert_eq!(
        plan["plannedNodes"][0]["nodeId"],
        first["results"][0]["nodeId"]
    );
    assert_eq!(
        plan["plannedNodes"][0]["action"], second["results"][0]["action"],
        "plan: {plan:#}; execution: {second:#}"
    );
    assert_eq!(
        plan["plannedNodes"][0]["state"],
        second["results"][0]["state"]
    );
    assert_eq!(
        plan["plannedNodes"][0]["reason"], second["results"][0]["reason"],
        "plan: {plan:#}; execution: {second:#}"
    );
    assert!(
        plan["plannedNodes"][0]["identityBinding"]["commandDigest"]
            .as_str()
            .is_some_and(|value| value.starts_with("sha256:"))
    );
    assert_eq!(plan["processesSpawned"], 0);
    assert_eq!(second["nodesExecuted"], 0);
    assert_eq!(second["processesSpawned"], 0);
    assert_eq!(second["nodesReused"], 1);
    assert_eq!(first["gitCalls"], second["gitCalls"]);
    assert_eq!(first["filesHashed"], second["filesHashed"]);
    assert_eq!(
        second["filesRead"].as_u64(),
        first["filesRead"].as_u64().map(|count| count + 2)
    );
    assert_eq!(
        fs::read_to_string(directory.join(".verify-count")).expect("counter"),
        "1"
    );
    assert_eq!(
        first["results"][0]["receiptId"],
        second["results"][0]["receiptId"]
    );
    assert!(
        Command::new(binary)
            .env("PATH", &fixture_path)
            .args(["profile", "confirm", "--repo"])
            .arg(&directory)
            .args(["--program", "npm", "--args", "test"])
            .status()
            .expect("reconfirm profile")
            .success()
    );
    let third = run();
    let fourth = run();
    assert_eq!(third["processesSpawned"], 1);
    assert_eq!(third["nodesReused"], 0);
    assert_eq!(fourth["processesSpawned"], 0);
    assert_eq!(fourth["nodesReused"], 1);
    assert_ne!(
        second["results"][0]["receiptId"],
        third["results"][0]["receiptId"]
    );
    assert_eq!(
        fs::read_to_string(directory.join(".verify-count")).expect("counter"),
        "2"
    );
    let changed_environment = Command::new(binary)
        .env("PATH", &fixture_path)
        .args(["verify", "--repo"])
        .arg(&directory)
        .env("AI_COCKPIT_WI33_ENV_MUTATION", "changed")
        .output()
        .expect("verify changed environment");
    assert!(changed_environment.status.success());
    let changed_environment: serde_json::Value =
        serde_json::from_slice(&changed_environment.stdout).expect("JSON");
    assert_eq!(changed_environment["processesSpawned"], 1);
    assert_eq!(changed_environment["nodesReused"], 0);
    assert_eq!(
        fs::read_to_string(directory.join(".verify-count")).expect("counter"),
        "3"
    );
    let fresh = Command::new(binary)
        .env("PATH", &fixture_path)
        .args(["verify", "--repo"])
        .arg(&directory)
        .arg("--fresh")
        .env("AI_COCKPIT_DEBUG_SPAWN", "1")
        .output()
        .unwrap();
    assert!(
        fresh.status.success(),
        "{}",
        String::from_utf8_lossy(&fresh.stderr)
    );
    let fresh: serde_json::Value = serde_json::from_slice(&fresh.stdout).unwrap();
    assert_eq!(fresh["nodesReused"], 0);
    assert_eq!(fresh["processesSpawned"], 1);
    assert_eq!(
        fs::read_to_string(directory.join(".verify-count")).unwrap(),
        "4"
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn work_item_detected_command_uses_dynamic_profile_authorized_reuse() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-work-item-reuse-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    fs::write(
        directory.join("package.json"),
        r#"{"scripts":{"test":"fixture-verify"}}"#,
    )
    .expect("package");
    fs::write(directory.join(".gitignore"), ".verify-count\n").expect("ignore counter");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    Command::new("git")
        .args(["add", "."])
        .current_dir(&directory)
        .status()
        .expect("git add");
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ])
            .current_dir(&directory)
            .status()
            .expect("git commit")
            .success()
    );
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    let (_fixture, fixture_path) = fixture_npm();
    for args in [
        vec!["attach", "--repo"],
        vec!["profile", "confirm", "--repo"],
    ] {
        let mut command = Command::new(binary);
        command
            .env("PATH", &fixture_path)
            .args(&args)
            .arg(&directory);
        if args[0] == "profile" {
            command.args(["--program", "npm", "--args", "test"]);
        }
        assert!(
            command
                .current_dir(&directory)
                .output()
                .expect("setup")
                .status
                .success()
        );
    }
    let start = Command::new(binary)
        .env("PATH", &fixture_path)
        .args([
            "start",
            "--deliverable",
            "repository_work",
            "--repo",
            directory.to_str().expect("repo path"),
            "--id",
            "WI-VERIFY-REUSE",
            "--intent",
            "verify reuse",
            "--goal",
            "reuse exact evidence",
            "--scope",
            "package.json",
            "--authority",
            "authorized",
            "--verification",
            "npm test",
            "--acceptance",
            "unchanged verification reuses exact evidence",
        ])
        .current_dir(&directory)
        .output()
        .expect("start");
    assert!(
        start.status.success(),
        "start stderr: {}",
        String::from_utf8_lossy(&start.stderr)
    );
    let contract_path = directory.join(".ai/work-items/active/WI-VERIFY-REUSE.contract.json");
    assert!(
        Command::new(binary)
            .env("PATH", &fixture_path)
            .args(["preflight", "--repo"])
            .arg(&directory)
            .args(["--contract"])
            .arg(&contract_path)
            .current_dir(&directory)
            .output()
            .expect("preflight")
            .status
            .success()
    );
    assert!(
        Command::new(binary)
            .env("PATH", &fixture_path)
            .args(["checkpoint", "--repo"])
            .arg(&directory)
            .args(["--id", "WI-VERIFY-REUSE"])
            .current_dir(&directory)
            .output()
            .expect("checkpoint")
            .status
            .success()
    );
    let run = || {
        let output = Command::new(binary)
            .env("PATH", &fixture_path)
            .args([
                "verify",
                "--repo",
                directory.to_str().expect("repo path"),
                "--work-item",
                "WI-VERIFY-REUSE",
            ])
            .current_dir(&directory)
            .output()
            .expect("verify");
        assert!(
            output.status.success(),
            "verify stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        eprintln!(
            "ordinary reuse stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).expect("JSON")
    };
    let first = run();
    let second = run();
    assert_eq!(first["nodesExecuted"], 1);
    assert_eq!(first["nodesReused"], 0);
    assert_eq!(second["nodesExecuted"], 0);
    assert_eq!(second["nodesReused"], 1);
    assert_eq!(
        fs::read_to_string(directory.join(".verify-count")).expect("counter"),
        "1"
    );
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verification_evidence_uses_snapshot_after_command_side_effects() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-side-effect-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(directory.join("src")).expect("directory");
    fs::write(directory.join(".gitignore"), "target/\n").expect("gitignore");
    fs::write(
        directory.join("Cargo.toml"),
        "[package]\nname = \"side-effect-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("manifest");
    fs::write(
        directory.join("build.rs"),
        r#"use std::{env, process::Command};

fn main() {
    let root = env::var("CARGO_MANIFEST_DIR").expect("manifest dir");
    let status = Command::new("git")
        .args(["status", "--porcelain", "--", "Cargo.lock"])
        .current_dir(&root)
        .output()
        .expect("git status");
    assert!(status.status.success(), "git status failed");
    if !status.stdout.is_empty() {
        assert!(
            Command::new("git")
                .args(["add", "--", "Cargo.lock"])
                .current_dir(&root)
                .status()
                .expect("git add Cargo.lock")
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=AI Cockpit Test",
                    "-c",
                    "user.email=ai-cockpit@example.invalid",
                    "commit",
                    "-qm",
                    "record generated lockfile",
                ])
                .current_dir(&root)
                .status()
                .expect("git commit Cargo.lock")
                .success()
        );
    }
}
"#,
    )
    .expect("build script");
    fs::write(directory.join("src/main.rs"), "fn main() {}\n").expect("source");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(&directory)
                .status()
                .expect("git config")
                .success()
        );
    }
    assert!(
        Command::new("git")
            .args(["add", "."])
            .current_dir(&directory)
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "baseline"])
            .current_dir(&directory)
            .status()
            .expect("git commit")
            .success()
    );
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    assert!(
        Command::new(binary)
            .args(["attach", "--repo"])
            .arg(&directory)
            .status()
            .expect("attach")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["start", "--deliverable", "repository_work", "--repo"])
            .arg(&directory)
            .args([
                "--id",
                "WI-SIDE-EFFECT",
                "--intent",
                "verify",
                "--goal",
                "bind after command",
                "--scope",
                "Cargo.lock",
                "--authority",
                "authorized",
                "--verification",
                "cargo check",
                "--required-evidence",
                "verification",
            ])
            .status()
            .expect("start")
            .success()
    );
    common::plan(binary, &directory, "WI-SIDE-EFFECT");
    assert!(
        Command::new(binary)
            .args(["preflight", "--repo"])
            .arg(&directory)
            .args([
                "--contract",
                ".ai/work-items/active/WI-SIDE-EFFECT.contract.json"
            ])
            .status()
            .expect("preflight")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["checkpoint", "--repo"])
            .arg(&directory)
            .args(["--id", "WI-SIDE-EFFECT"])
            .status()
            .expect("checkpoint")
            .success()
    );
    let head_before_verify = git_head(&directory);
    let snapshot_before_verify = repository_snapshot_digest(binary, &directory, "WI-SIDE-EFFECT");
    assert!(
        Command::new(binary)
            .args(["verify", "--repo"])
            .arg(&directory)
            .args([
                "--work-item",
                "WI-SIDE-EFFECT",
                "--command",
                "cargo",
                "--args",
                "check",
            ])
            .status()
            .expect("verify")
            .success()
    );
    let head_after_verify = git_head(&directory);
    let committed_paths =
        committed_paths_between(&directory, &head_before_verify, &head_after_verify);
    let snapshot_after_verify = repository_snapshot_digest(binary, &directory, "WI-SIDE-EFFECT");
    let evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(".ai/evidence/WI-SIDE-EFFECT.verification.json"))
            .expect("verification evidence"),
    )
    .expect("verification evidence JSON");
    let expected_runtime_digest = cockpit_core::Digest::sha256_bytes(
        &fs::read(binary).expect("read exact executable under test"),
    )
    .to_string();
    assert_eq!(evidence["runtimeVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(evidence["runtimeDigest"], expected_runtime_digest);
    assert_ne!(head_before_verify, head_after_verify);
    assert_eq!(committed_paths, vec!["Cargo.lock"]);
    assert_ne!(snapshot_before_verify, snapshot_after_verify);
    assert_eq!(
        evidence["repositorySnapshotDigest"], snapshot_after_verify,
        "verification evidence must bind the final post-command repository snapshot"
    );
    let finish = Command::new(binary)
        .args(["finish", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-SIDE-EFFECT"])
        .output()
        .expect("finish");
    assert!(
        finish.status.success(),
        "finish should accept post-command snapshot: {}",
        String::from_utf8_lossy(&finish.stderr)
    );
    assert!(directory.join("Cargo.lock").is_file());
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn verification_rejects_uncommitted_command_side_effects_at_finish() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-uncommitted-side-effect-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(directory.join("src")).expect("directory");
    fs::write(directory.join(".gitignore"), "target/\n").expect("gitignore");
    fs::write(
        directory.join("Cargo.toml"),
        "[package]\nname = \"uncommitted-side-effect-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("manifest");
    fs::write(directory.join("build.rs"), "fn main() {}\n").expect("build script");
    fs::write(directory.join("src/main.rs"), "fn main() {}\n").expect("source");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&directory)
            .status()
            .expect("git init")
            .success()
    );
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(&directory)
                .status()
                .expect("git config")
                .success()
        );
    }
    assert!(
        Command::new("git")
            .args(["add", "."])
            .current_dir(&directory)
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "baseline"])
            .current_dir(&directory)
            .status()
            .expect("git commit")
            .success()
    );
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    assert!(
        Command::new(binary)
            .args(["attach", "--repo"])
            .arg(&directory)
            .status()
            .expect("attach")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["start", "--deliverable", "repository_work", "--repo"])
            .arg(&directory)
            .args([
                "--id",
                "WI-UNCOMMITTED-SIDE-EFFECT",
                "--intent",
                "verify",
                "--goal",
                "reject uncommitted command output",
                "--scope",
                "Cargo.lock",
                "--authority",
                "authorized",
                "--verification",
                "cargo check",
                "--required-evidence",
                "verification",
            ])
            .status()
            .expect("start")
            .success()
    );
    common::plan(binary, &directory, "WI-UNCOMMITTED-SIDE-EFFECT");
    assert!(
        Command::new(binary)
            .args(["preflight", "--repo"])
            .arg(&directory)
            .args([
                "--contract",
                ".ai/work-items/active/WI-UNCOMMITTED-SIDE-EFFECT.contract.json"
            ])
            .status()
            .expect("preflight")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["checkpoint", "--repo"])
            .arg(&directory)
            .args(["--id", "WI-UNCOMMITTED-SIDE-EFFECT"])
            .status()
            .expect("checkpoint")
            .success()
    );
    let head_before_verify = git_head(&directory);
    let verify = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args([
            "--work-item",
            "WI-UNCOMMITTED-SIDE-EFFECT",
            "--command",
            "cargo",
            "--args",
            "check",
        ])
        .output()
        .expect("verify");
    assert!(
        verify.status.success(),
        "verification command should complete before finish review: {}",
        String::from_utf8_lossy(&verify.stderr)
    );

    let head_after_verify = git_head(&directory);
    let status = Command::new("git")
        .args(["status", "--porcelain", "--", "Cargo.lock"])
        .current_dir(&directory)
        .output()
        .expect("git status Cargo.lock");
    assert!(status.status.success());
    assert_eq!(
        String::from_utf8_lossy(&status.stdout).trim(),
        "?? Cargo.lock",
        "fixture must leave the generated lockfile uncommitted"
    );
    assert_eq!(
        head_before_verify, head_after_verify,
        "the negative side-effect case must not commit the generated lockfile"
    );

    let evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(".ai/evidence/WI-UNCOMMITTED-SIDE-EFFECT.verification.json"))
            .expect("verification evidence"),
    )
    .expect("verification evidence JSON");
    assert_eq!(evidence["passed"], true);
    let finish = Command::new(binary)
        .args(["finish", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-UNCOMMITTED-SIDE-EFFECT"])
        .output()
        .expect("finish");
    let finish_report = format!(
        "{}{}",
        String::from_utf8_lossy(&finish.stdout),
        String::from_utf8_lossy(&finish.stderr)
    );
    assert!(
        !finish.status.success(),
        "finish must reject uncommitted command side effects"
    );
    assert!(
        finish_report.contains("material_candidate_not_committed")
            && !finish_report.contains("requires its exact before-edit checkpoint"),
        "finish must identify the material-review blocker, not a missing checkpoint: {finish_report}"
    );
    assert!(
        String::from_utf8_lossy(&finish.stderr)
            .lines()
            .next()
            .unwrap_or_default()
            .contains("🔴"),
        "the failed finish itself must be presented as blocked, not as a green Outcome: {finish_report}"
    );
    let summary: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(".ai/work-items/active/WI-UNCOMMITTED-SIDE-EFFECT.summary.json"))
            .expect("work-item summary after rejected finish"),
    )
    .expect("work-item summary JSON");
    assert_eq!(summary["state"], "checkpointed");
    assert!(
        summary["lifecycleFacts"].get("finish").is_none(),
        "rejected finish must not record a finish lifecycle fact"
    );
    let work_item_status = Command::new(binary)
        .args(["work-item", "status", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-UNCOMMITTED-SIDE-EFFECT", "--json"])
        .output()
        .expect("status after rejected finish");
    assert!(
        work_item_status.status.success(),
        "status after rejected finish: {}",
        String::from_utf8_lossy(&work_item_status.stderr)
    );
    let work_item_status: serde_json::Value = serde_json::from_slice(&work_item_status.stdout)
        .expect("status JSON after rejected finish");
    assert_eq!(work_item_status["lifecyclePhase"], "checkpointed");
    fs::remove_dir_all(directory).expect("cleanup");
}

#[cfg(unix)]
#[test]
fn work_item_parallel_verification_fails_closed_and_serial_execution_remains_available() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "cockpit-verify-final-snapshot-{}-{suffix}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    fs::write(directory.join("tracked.txt"), "before\n").expect("tracked");
    let program_dir = tempfile::tempdir().expect("serial fixture directory");
    let slow = native_fixture::compile(
        program_dir.path(),
        "slow",
        r#"fn main() {
            std::thread::sleep(std::time::Duration::from_secs(1));
            std::fs::write("tracked.txt", b"after\n").unwrap();
        }"#,
    );
    let fast = native_fixture::compile(
        program_dir.path(),
        "fast",
        r#"fn main() {
            use std::process::{Command, exit};
            for args in [
                &["add", "--", "tracked.txt"][..],
                &["-c", "user.name=AI_Cockpit_Test", "-c", "user.email=ai-cockpit@example.invalid", "commit", "-qm", "serial-output"],
            ] {
                let outcome = Command::new("git").args(args).status().unwrap();
                if !outcome.success() {
                    exit(outcome.code().unwrap_or(1));
                }
            }
        }"#,
    );
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    Command::new("git")
        .args(["add", "."])
        .current_dir(&directory)
        .status()
        .expect("git add");
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=AI Cockpit Test",
                "-c",
                "user.email=ai-cockpit@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ])
            .current_dir(&directory)
            .status()
            .expect("git commit")
            .success()
    );
    let runtime_fixture = tempfile::tempdir().expect("fixture CLI directory");
    let runtime = pin_fixture_cli(runtime_fixture.path());
    let binary = runtime.as_str();
    assert!(
        Command::new(binary)
            .args(["attach", "--repo"])
            .arg(&directory)
            .status()
            .expect("attach")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["start", "--deliverable", "repository_work", "--repo"])
            .arg(&directory)
            .args([
                "--id",
                "WI-FINAL-SNAPSHOT",
                "--intent",
                "verify",
                "--goal",
                "bind final snapshot",
                "--scope",
                "tracked.txt",
                "--authority",
                "authorized",
                "--required-evidence",
                "verification",
            ])
            .status()
            .expect("start")
            .success()
    );
    common::plan(binary, &directory, "WI-FINAL-SNAPSHOT");
    assert!(
        Command::new(binary)
            .args(["preflight", "--repo"])
            .arg(&directory)
            .args([
                "--contract",
                ".ai/work-items/active/WI-FINAL-SNAPSHOT.contract.json"
            ])
            .status()
            .expect("preflight")
            .success()
    );
    assert!(
        Command::new(binary)
            .args(["checkpoint", "--repo"])
            .arg(&directory)
            .args(["--id", "WI-FINAL-SNAPSHOT"])
            .status()
            .expect("checkpoint")
            .success()
    );
    let head_before_parallel = git_head(&directory);
    let parallel_verify = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-FINAL-SNAPSHOT", "--command"])
        .arg(&slow)
        .arg("--command")
        .arg(&fast)
        .args(["--workers", "2"])
        .output()
        .expect("parallel verify");
    let parallel_was_admitted = parallel_verify.status.success();
    let parallel_result = serde_json::from_slice::<serde_json::Value>(&parallel_verify.stdout)
        .unwrap_or(serde_json::Value::Null);
    let source_after_parallel =
        fs::read(directory.join("tracked.txt")).expect("tracked after parallel attempt");
    assert_eq!(git_head(&directory), head_before_parallel);

    let head_before_serial = git_head(&directory);
    let snapshot_before_serial =
        repository_snapshot_digest(binary, &directory, "WI-FINAL-SNAPSHOT");
    let serial_verify = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-FINAL-SNAPSHOT", "--command"])
        .arg(&slow)
        .arg("--command")
        .arg(&fast)
        .output()
        .expect("serial verify");
    let serial_succeeded = serial_verify.status.success();
    let serial_error = String::from_utf8_lossy(&serial_verify.stderr).into_owned();
    let serial_result = serde_json::from_slice::<serde_json::Value>(&serial_verify.stdout)
        .unwrap_or(serde_json::Value::Null);
    let head_after_serial = git_head(&directory);
    let committed_paths =
        committed_paths_between(&directory, &head_before_serial, &head_after_serial);
    let snapshot_after_serial = repository_snapshot_digest(binary, &directory, "WI-FINAL-SNAPSHOT");
    let evidence: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(".ai/evidence/WI-FINAL-SNAPSHOT.verification.json"))
            .expect("serial verification evidence"),
    )
    .expect("serial verification evidence JSON");

    let finish = Command::new(binary)
        .args(["finish", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-FINAL-SNAPSHOT"])
        .output()
        .expect("finish");
    let finish_succeeded = finish.status.success();
    let finish_error = String::from_utf8_lossy(&finish.stderr).into_owned();
    fs::remove_dir_all(&directory).expect("cleanup");

    assert!(
        !parallel_was_admitted,
        "Work Item parallel verification without per-node dependency/output isolation must be rejected"
    );
    assert_eq!(parallel_result["state"], "blocked");
    assert_eq!(parallel_result["gate"], "verification_parallelism");
    assert_eq!(parallel_result["processesSpawned"], 0);
    assert_eq!(source_after_parallel, b"before\n");
    assert!(
        serial_succeeded,
        "serial verification remains available: {serial_error}"
    );
    assert_eq!(serial_result["passed"], true);
    assert_eq!(serial_result["processesSpawned"], 2);
    assert_ne!(head_before_serial, head_after_serial);
    assert_eq!(committed_paths, vec!["tracked.txt"]);
    assert_ne!(snapshot_before_serial, snapshot_after_serial);
    assert_eq!(
        evidence["repositorySnapshotDigest"], snapshot_after_serial,
        "serial verification evidence must bind the final post-command snapshot"
    );
    assert!(
        finish_succeeded,
        "serial evidence must bind the final snapshot: {finish_error}"
    );
}

#[path = "support/parallel_finish_timeout.rs"]
mod parallel_finish_timeout;
